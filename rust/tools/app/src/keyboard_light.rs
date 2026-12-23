//! 键盘灯亮度、颜色、灯效和亮灯时机：`Aura.cs` 的 Init、DirectBrightness、ApplyAura、
//! ApplyDirect、ApplyPower 和 CustomRGB，以及 `AsusLampArray.cs`。
//!
//! 与源码一样，报文发给每个带有相应 Feature 报告的 ASUS 键盘；TUF、Vivobook 和
//! Zenbook 另外经 ACPI 写入。灯光状态读不回来，只知道设备收下了报文。

mod custom;

use crate::control::{Control, ghelper_int, ghelper_value};
use crate::peripherals::bus;
use crate::peripherals::manager::{Command, Devices};
use crate::windows_settings::on_ac_power;
use crate::{audio, dynamic_lighting, journal, screen_colors, windows_sensors};
use asus_acpi::{AcpiKeyboard, DeviceId, gpu_eco_device};
use asus_hid::WindowsHidProvider;
use asus_model::ModelIdentity;
use asus_planner::audio::AudioLevels;
use asus_planner::color::{Rgb, SmoothColor};
use asus_planner::input::aura::{
    BacklightType, BrightnessStep, CUSTOM, Color, Detection, DirectColors, DirectLayout,
    DirectStep, HEAT_STOPS, InitStep, Power, PowerStep, SolidContext, ZONE_TEST, ZonePower,
    ambient_zones, apply_power, battery_color, color_dim, detect, direct_brightness, direct_legacy,
    direct_lightbar, direct_solid, gpu_mode_color, gradient, has_custom, heatmap_color, html_color,
    init, mode_reports, modes, sleep_turns_light_off, speed_byte, wheel_report,
};
use asus_planner::input::hid::{
    ASUS_ID, AURA_ID, INPUT_ID, MAIN_AURA_PIDS, REAR_LIGHT_PIDS, padded_feature, probe_response,
};
use asus_planner::input::lamp::{
    ControlStep, Lamp, ModeChange, ReportBase, lamp_count, lamps, mode_change, multi_reports,
    zone_colors,
};
use asus_planner::input::mkey;
use asus_planner::telemetry::select_cpu_temperature;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak};
use std::time::Duration;

const TIMEOUT_MS: u32 = 500;

const HEATMAP: i32 = 20;
const GPU_MODE: i32 = 21;
const AMBIENT: i32 = 22;
const BATTERY: i32 = 23;
const GRADIENT: i32 = 24;
const ZONES: i32 = 25;
const AUDIO: i32 = 26;
const AUDIO_PULSE: i32 = 27;
/// 订阅声音时用的名字。
const LISTENER: &str = "keyboard";
/// Z13 背面的灯可用的模式。
pub const REAR_MODES: [i32; 5] = [0, 1, 2, 3, 10];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum KeyboardLight {
    /// 0 关，1 至 3 为低、中、高。
    Level(i32),
    /// `AuraMode` 的序号。
    Mode(i32),
    /// 动画速度：0 慢、1 正常、2 快。
    Speed(i32),
    /// 哪个颜色（0 主色、1 第二色、2 背面的灯）和 0xRRGGBB。
    Color(usize, i32),
    /// 背面的灯的模式。
    Rear(i32),
    /// 哪些状态下亮灯：低三位是键盘的 `POWER_AWAKE`、`POWER_SLEEP`、`POWER_BOOT`，
    /// 往上每三位依次是标志、灯带、背板；`POWER_BATTERY` 起四位是用电池时是否亮。
    Power(i32),
}

pub const POWER_AWAKE: i32 = 1;
pub const POWER_SLEEP: i32 = 2;
/// 开机和关机，界面上是同一个选项。
pub const POWER_BOOT: i32 = 4;
pub const POWER_BATTERY: i32 = 1 << 12;
pub const POWER_ALL: i32 = (1 << 16) - 1;

/// 除亮度和亮灯时机以外的灯光设置。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Look {
    pub mode: i32,
    pub speed: i32,
    pub colors: [i32; 3],
    pub rear: i32,
}

impl Look {
    pub fn with(mut self, light: KeyboardLight) -> Self {
        match light {
            KeyboardLight::Mode(mode) => self.mode = mode,
            KeyboardLight::Speed(speed) => self.speed = speed,
            KeyboardLight::Color(slot, color) => self.colors[slot.min(2)] = color,
            KeyboardLight::Rear(mode) => self.rear = mode,
            KeyboardLight::Level(_) | KeyboardLight::Power(_) => {}
        }
        self
    }

    fn color(&self, slot: usize) -> Color {
        rgb(self.colors[slot])
    }
}

fn rgb(value: i32) -> Color {
    let [_, r, g, b] = value.to_be_bytes();
    [r, g, b]
}

/// 键盘灯的运行状态。
#[derive(Default)]
pub struct Aura {
    /// 后台重复的灯效要用。
    control: OnceLock<Weak<Control>>,
    detection: OnceLock<Detection>,
    live: Mutex<Live>,
    /// 每套用一次灯效加一；重复的灯效看到编号变了就结束。
    run: AtomicU64,
    /// 随音乐变化的灯效用的电平。
    levels: Mutex<Option<AudioLevels>>,
    /// 灯效同步给外设。
    devices: OnceLock<Arc<Devices>>,
    /// `sessionLock`：锁屏时不取屏幕颜色。
    pub locked: AtomicBool,
    /// `backlightActivity` 的反面：闲置后关了键盘灯。
    pub idle: AtomicBool,
}

#[derive(Default)]
struct Live {
    /// `backlight`、`initDirect`。
    on: bool,
    init: bool,
    /// `auraStream`。
    stream: Option<WindowsHidProvider>,
    lamps: Lamps,
    smooth: [SmoothColor; 8],
    ambient: [Color; 8],
}

/// `AsusLampArray`：较新的 ROG 键盘用标准的 Lamp Array 报告接受逐灯颜色。
#[derive(Default)]
struct Lamps {
    probed: bool,
    device: Option<(ReportBase, WindowsHidProvider)>,
    lamps: Vec<Lamp>,
    controlled: bool,
}

impl Live {
    /// `SetFeatureAura`：连接留着重用，失败时重开一次。
    fn feature(&mut self, model: &ModelIdentity, data: &[u8]) -> Result<(), String> {
        let mut last = String::from("no ASUS keyboard has report 5D");
        for _ in 0..2 {
            if self.stream.is_none() {
                self.stream = open_stream(model, AURA_ID, TIMEOUT_MS);
            }
            let Some(stream) = &self.stream else { break };
            let _bus = bus();
            match stream.set(data) {
                Ok(()) => return Ok(()),
                Err(error) => last = error.to_string(),
            }
            self.stream = None;
        }
        Err(last)
    }
}

impl Lamps {
    /// `Probe`。
    fn probe(&mut self, model: &ModelIdentity) {
        if std::mem::replace(&mut self.probed, true) || !model.is_lamp_array() {
            return;
        }
        for (base, offset) in [(ReportBase::Standard, 0), (ReportBase::Alternate, 0x40)] {
            let controls = open(MAIN_AURA_PIDS, offset + 6).unwrap_or_default();
            let device = open(MAIN_AURA_PIDS, offset + 4)
                .unwrap_or_default()
                .into_iter()
                .find(|(id, _)| controls.iter().any(|(other, _)| other == id));
            if let Some((_, device)) = device {
                self.lamps = read_lamps(base, &device).unwrap_or_default();
                if !self.lamps.is_empty() {
                    self.device = Some((base, device));
                }
                return;
            }
        }
    }

    fn send(&self, data: &[u8]) -> Result<(), String> {
        let (_, device) = self.device.as_ref().ok_or("no lamp array")?;
        let length = device.feature_length().min(data.len());
        let _bus = bus();
        device
            .set(&data[..length])
            .map_err(|error| error.to_string())
    }
}

fn read_lamps(base: ReportBase, device: &WindowsHidProvider) -> Option<Vec<Lamp>> {
    let length = device.feature_length();
    let _bus = bus();
    let count = lamp_count(&device.get(&base.attributes(length)?).ok()?)?;
    let reports: Vec<Option<Vec<u8>>> = (0..count)
        .map(|id| {
            let (request, response) = base.lamp_query(id, length)?;
            device.set(&request).ok()?;
            device.get(&response).ok()
        })
        .collect();
    let reports: Vec<Option<&[u8]>> = reports.iter().map(Option::as_deref).collect();
    Some(lamps(&reports))
}

impl Aura {
    fn live(&self) -> MutexGuard<'_, Live> {
        self.live.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn detection(&self) -> Option<Detection> {
        self.detection.get().copied()
    }

    fn strix(&self) -> bool {
        let kind = self.detection().map(|found| found.kind);
        matches!(kind, Some(BacklightType::MultiZone | BacklightType::PerKey))
    }
}

impl Control {
    pub fn attach_lights(self: &Arc<Self>) {
        let _ = self.aura.control.set(Arc::downgrade(self));
    }

    /// 后台线程要用时取得自己的引用。
    pub fn shared(&self) -> Option<Arc<Self>> {
        self.aura.control.get()?.upgrade()
    }

    /// `isACPI`。
    fn acpi_light(&self) -> bool {
        self.model.is_tuf() || self.model.is_vivo_zen_pro()
    }

    pub fn white_light(&self) -> bool {
        self.is_white() || self.aura.detection().is_some_and(|found| found.white)
    }

    /// `IsWhite`。
    fn is_white(&self) -> bool {
        self.model.is_white() || self.is("no_rgb")
    }

    /// `SleepBrightness`：关屏时留着键盘灯。
    pub fn keeps_sleep_light(&self) -> bool {
        let saved = self.memory().key_power;
        let saved = saved.map(|states| states & POWER_SLEEP != 0);
        let saved = saved.or_else(|| ghelper_int("keyboard_sleep").map(|value| value == 1));
        !sleep_turns_light_off(self.model.is_sleep_backlight(), saved)
    }

    /// `labelBacklight`：屏幕取色会多用一些资源。
    pub fn ambient_light(&self) -> bool {
        self.has_light_modes() && self.look().mode == AMBIENT
    }

    /// 有没有可选的灯效。
    pub fn has_light_modes(&self) -> bool {
        !self.model.no_aura()
    }

    pub fn light_modes(&self) -> Vec<i32> {
        let kind = self.aura.detection().map(|found| found.kind);
        let layout = self.key_layout_name().is_some();
        modes(
            kind,
            self.white_light(),
            self.model.is_ally(),
            self.model.dynamic_lighting_only(),
            has_custom(kind, self.model.no_direct_rgb(), layout),
        )
    }

    /// 灯效显示成哪一个的名称：只有 Windows 动态光效的机型，Breathe 实际是色彩循环。
    pub fn shown_light_mode(&self, mode: i32) -> i32 {
        if mode == 1 && self.model.dynamic_lighting_only() && !self.white_light() {
            2
        } else {
            mode
        }
    }

    /// 可单独开关的灯区：1 键盘、2 标志、4 灯带、8 背板。只有键盘时为 0。
    pub fn light_zones(&self) -> i32 {
        let found = self.aura.detection();
        let has = |part: fn(&Detection) -> bool| found.as_ref().is_some_and(part);
        if !self.model.has_backlight_zones() || self.model.contains_model("GZ301VIC") {
            return 0;
        }
        1 | i32::from(has(|found| found.logo)) << 1
            | i32::from(has(|found| found.lightbar)) << 2
            | i32::from(has(|found| found.rearglow)) << 3
    }

    /// `Aura.Init`。
    pub fn init_light(&self) {
        let known = self.aura.detection();
        let steps = init(
            self.acpi_light(),
            known.is_some(),
            0,
            self.model.is_z13(),
            self.is("skip_aura"),
            self.model.is_proart(),
        );
        for step in steps {
            let result = match step {
                InitStep::Probe(probe) => match probe_keyboard(&probe.output, known.is_none()) {
                    Ok(Some(response)) => {
                        let model = &self.model;
                        let found = detect(
                            Some(&response),
                            model.is_strix(),
                            model.is_z13(),
                            self.is_white(),
                        );
                        if let Some(found) = found {
                            journal::write(&format!("keyboard light: {found:?}"));
                            self.set_option("backlight_type", found.raw_type.into());
                            let _ = self.aura.detection.set(found);
                        }
                        Ok(())
                    }
                    Ok(None) => Ok(()),
                    Err(error) => Err(error),
                },
                InitStep::Output(message) => accepted([write(&keyboards(), &[message])]),
                InitStep::Input(message) => accepted([set_feature(INPUT_ID, message)]),
                // FN-Lock 由 `hotkeys` 处理。
                InitStep::InitFnLock => Ok(()),
            };
            if let Err(error) = result {
                journal::write(&format!("keyboard light start: {error}"));
            }
        }
    }

    /// `ApplyWheel`。
    pub fn send_wheel(&self) {
        let wheel = self.aura.detection().is_some_and(|found| found.wheel);
        if let Some(message) = wheel_report(wheel) {
            let _ = write(&keyboards(), &[&message]);
        }
    }

    /// `Charge`：登录之前先叫醒 Z13 的键盘。
    pub fn wake_keyboard(&self) {
        let messages: [&[u8]; 2] = [b"]ASUS Tech.Inc.", &[AURA_ID, 0xc0, 0x03, 0x01]];
        if let Some(Err(error)) = write(&keyboards(), &messages) {
            journal::write(&format!("keyboard before sign-in: {error}"));
        }
    }

    /// `StartupBacklight`：登录之前只写亮度，不管灯效。
    pub fn startup_backlight(&self) -> Result<(), String> {
        self.direct_level(self.keyboard().0)
    }

    /// `DirectBrightness`：依次写 ACPI 和 HID；机型往往只有其中一种，有一种收下就算成功。
    fn direct_level(&self, level: i32) -> Result<(), String> {
        let ally = self.model.is_ally();
        let steps = direct_brightness(level, self.acpi_light(), ally);
        accepted(steps.into_iter().map(|step| match step {
            BrightnessStep::Acpi(level) => {
                Some(self.write_acpi_light(AcpiKeyboard::Brightness(level)))
            }
            BrightnessStep::Input(message) => set_feature(INPUT_ID, &message),
            BrightnessStep::Aura(message) => set_feature(AURA_ID, &message),
        }))
    }

    /// `ApplyBrightness`。
    pub fn send_level(&self, level: i32) -> Result<(), String> {
        let ally = self.model.is_ally();
        if level == 0 {
            self.aura.live().on = false;
        }
        self.direct_level(level)?;
        if level > 0 {
            let mut live = self.aura.live();
            live.init |= !live.on;
            live.on = true;
        }
        let look = self.look();
        if ally || (level > 0 && matches!(look.mode, GRADIENT | CUSTOM)) {
            self.send_look(look)?;
        }
        Ok(())
    }

    /// `ApplyPower`。
    pub fn send_power(&self, states: i32) -> Result<(), String> {
        let model = &self.model;
        let acpi = self.acpi_light();
        let battery = model.has_backlight_zones() && on_ac_power() == Some(false);
        let flags = lit_when(states, battery);
        let mut results: Vec<_> = apply_power(flags, model.is_z13(), model.is_ally(), acpi)
            .into_iter()
            .map(|step| match step {
                PowerStep::Input(message) => set_feature(INPUT_ID, &message),
                PowerStep::Output(message) => write(&keyboards(), &[&message]),
                PowerStep::Acpi(zone) => Some(self.write_acpi_light(AcpiKeyboard::Power {
                    awake: zone.awake,
                    boot: zone.boot,
                    sleep: zone.sleep,
                    shutdown: zone.shutdown,
                    save: !model.no_backlight_save(),
                })),
            })
            .collect();
        if model.is_vivo_zen_pro()
            && self
                .read_scalar(DeviceId::KBD_BACKLIGHT_OOBE)
                .is_some_and(|value| value >= 0)
        {
            results.push(Some(self.write_acpi_light(AcpiKeyboard::FirstUse)));
        }
        accepted(results)
    }

    /// `ApplyAura`。
    pub fn send_look(&self, look: Look) -> Result<(), String> {
        let run = self.aura.run.fetch_add(1, Ordering::AcqRel) + 1;
        if !matches!(look.mode, AUDIO | AUDIO_PULSE) {
            audio::unsubscribe(LISTENER);
        }
        self.lamp_mode(look.mode);
        self.share_look(look, false);
        if matches!(look.mode, AUDIO | AUDIO_PULSE) {
            self.start_audio();
            return Ok(());
        }
        let every = match look.mode {
            HEATMAP => 2_000,
            BATTERY => 30_000,
            AMBIENT => ghelper_int("aura_refresh")
                .filter(|interval| *interval > 0)
                .unwrap_or(if self.model.is_strix() { 100 } else { 300 })
                as u64,
            GRADIENT => return self.gradient(look),
            ZONES => {
                self.zones(&ZONE_TEST, true)?;
                let mut live = self.aura.live();
                let lamps = live.lamps.device.is_some();
                let flipped = self.model.is_strix_flipped();
                return match direct_lightbar(&ZONE_TEST, flipped, lamps) {
                    Some(message) => live.feature(&self.model, &message),
                    None => Ok(()),
                };
            }
            GPU_MODE => return self.one_color(self.gpu_color(), look.mode),
            CUSTOM => return self.custom_look(),
            _ if self.model.dynamic_lighting_only() => return dynamic_lighting::apply(look),
            _ => return self.hardware_look(look),
        };
        self.software_look(look.mode, true)?;
        self.repeat(run, look.mode, Duration::from_millis(every));
        Ok(())
    }

    /// 源码每次同步都从设置里读灯效。外设线程只有一份副本，灯效还没写过时先给它，不触发同步。
    pub fn share_saved_look(&self) {
        self.share_look(self.look(), false);
    }

    /// `SyncMice`、`SyncKeyboards`、`SyncHeadsets`；键盘自己执行的灯效才同步。
    fn share_look(&self, look: Look, sync: bool) {
        if let Some(devices) = self.aura.devices.get() {
            let aura = crate::peripherals::Aura {
                mode: look.mode,
                speed: look.speed,
                color: look.colors[0],
                color2: look.colors[1],
            };
            devices.send(Command::Aura(aura, sync));
        }
    }

    /// 直接指定的颜色也送给同步的鼠标和键盘。
    fn stream(&self, color: Color) {
        if let Some(devices) = self.aura.devices.get() {
            devices.stream(i32::from_be_bytes([0, color[0], color[1], color[2]]));
        }
    }

    pub fn devices(&self) -> Option<&Arc<Devices>> {
        self.aura.devices.get()
    }

    pub fn attach_devices(&self, devices: Arc<Devices>) {
        let _ = self.aura.devices.set(devices);
    }

    /// 键盘自己执行的灯效。
    fn hardware_look(&self, look: Look) -> Result<(), String> {
        let mut colors = [look.color(0), look.color(1)];
        if self.model.is_ally() {
            colors = colors.map(|color| color_dim(color, self.keyboard().0, 1.));
        }
        self.share_look(look, true);
        // 鼠标的呼吸和循环只有一种速度，同步时笔记本也用慢速。
        let slow = matches!(look.mode, 1 | 2)
            && self
                .aura
                .devices
                .get()
                .is_some_and(|devices| devices.store.is("mouse_aura_sync"));
        let speed = speed_byte(if slow { 0 } else { look.speed }, false, look.mode);
        let reports = mode_reports(look.mode, colors, speed, self.white_light());
        let mut results = vec![write(MAIN_AURA_PIDS, &reports.ordered(false))];
        if let Err(error) = self.share_xgm_look(reports.primary) {
            journal::write(&format!("XG Mobile: {error}"));
        }
        if self.acpi_light() {
            results.push(Some(self.write_acpi_light(AcpiKeyboard::Color {
                mode: look.mode as u8,
                color: look.color(0),
                speed,
            })));
        }
        // `ApplyRearLight`：背面的灯在主机上，拆下键盘后仍然能写。
        if self.model.is_z13() {
            let color = look.color(2);
            let speed = speed_byte(look.speed, false, 0);
            let reports = mode_reports(look.rear, [color; 2], speed, self.white_light());
            results.push(write(REAR_LIGHT_PIDS, &reports.ordered(false)));
        }
        accepted(results)
    }

    /// 用户在设置里指定的颜色。
    fn custom_color(&self, key: &str) -> Option<Color> {
        html_color(&self.text(key)?)
    }

    fn gpu_color(&self) -> Color {
        let mode = self.gpu_mode();
        let key = match mode {
            2 => "color_ultimate",
            1 => "color_eco",
            _ => "color_standard",
        };
        self.custom_color(key)
            .unwrap_or_else(|| gpu_mode_color(mode))
    }

    fn heat_color(&self, celsius: f32) -> Color {
        let mut stops = HEAT_STOPS;
        for ((heat, color), name) in stops.iter_mut().zip(["freeze", "cold", "warm", "hot"]) {
            if let Some(value) = self.option(&format!("temp_{name}")) {
                *heat = value as f32;
            }
            if let Some(value) = self.custom_color(&format!("color_{name}")) {
                *color = value;
            }
        }
        heatmap_color(celsius, &stops)
    }

    fn software_look(&self, mode: i32, first: bool) -> Result<(), String> {
        match mode {
            HEATMAP => {
                let pz13 = self.model.contains_model("PZ13");
                let acpi = (!pz13)
                    .then(|| self.read_scalar(DeviceId::TEMP_CPU))
                    .flatten()
                    .map(|celsius| celsius as f32);
                let wmi = pz13.then(windows_sensors::read_pz13_temperature).flatten();
                let counter = (!pz13 && acpi.is_none_or(|celsius| celsius < 0.))
                    .then(windows_sensors::read_thermal_zone)
                    .flatten();
                // 与源码一样，读不到时按 -1 度取最冷的颜色。
                let found = select_cpu_temperature(pz13, wmi, acpi, counter);
                self.solid(self.heat_color(found.celsius), first)
            }
            BATTERY => match crate::windows_settings::battery_percent() {
                Some(percent) => self.one_color(battery_color(percent as f32), mode),
                None => Ok(()),
            },
            AMBIENT => self.ambient(first),
            _ => Ok(()),
        }
    }

    /// `StartAudio`：键盘灯关着时不开始。
    fn start_audio(&self) {
        {
            let mut live = self.aura.live();
            if !live.on {
                return;
            }
            live.init = true;
        }
        let decay = f64::from(ghelper_int("audio_decay").unwrap_or(70)) / 100.;
        *self.levels() = Some(AudioLevels::new(decay, 1.));
        let Some(weak) = self.aura.control.get().cloned() else {
            return;
        };
        let reported = AtomicBool::new(false);
        audio::subscribe(LISTENER, move |magnitudes| {
            let Some(control) = weak.upgrade() else {
                return;
            };
            if let Err(error) = control.audio_look(magnitudes)
                && !reported.swap(true, Ordering::AcqRel)
            {
                journal::write(&format!("keyboard light: {error}"));
            }
        });
    }

    fn levels(&self) -> MutexGuard<'_, Option<AudioLevels>> {
        self.aura
            .levels
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// `OnAudioSpectrum`。
    fn audio_look(&self, magnitudes: &[f64]) -> Result<(), String> {
        if !self.aura.live().on || self.aura.locked.load(Ordering::Acquire) || self.locked() {
            return Ok(());
        }
        let look = self.look();
        if !matches!(look.mode, AUDIO | AUDIO_PULSE) {
            return Ok(());
        }
        let [r, g, b] = look.color(0);
        let base = Rgb::new(r, g, b);
        let strix = self.aura.strix();
        let zones = {
            let mut levels = self.levels();
            let Some(levels) = levels.as_mut() else {
                return Ok(());
            };
            if !levels.update(audio::now_ms(), magnitudes) {
                return Ok(());
            }
            match (look.mode, strix) {
                (AUDIO_PULSE, _) => [levels.pulse(base); 8],
                (_, true) => levels.zone_colors(base),
                (_, false) => [levels.dominant_color(base); 8],
            }
        };
        if strix {
            self.zones(&zones.map(color), false)
        } else {
            self.solid(color(zones[0]), false)
        }
    }

    /// `timer`：重复执行，直到换了灯效或程序结束。闲置关灯时跳过；键盘灯关着时
    /// 外设的颜色仍要更新。
    fn repeat(&self, run: u64, mode: i32, every: Duration) {
        let Some(weak) = self.aura.control.get().cloned() else {
            return;
        };
        std::thread::spawn(move || {
            let mut reported = false;
            loop {
                std::thread::sleep(every);
                let Some(control) = weak.upgrade() else {
                    return;
                };
                if control.aura.run.load(Ordering::Acquire) != run || control.locked() {
                    return;
                }
                if control.aura.idle.load(Ordering::Acquire) {
                    continue;
                }
                if let Err(error) = control.software_look(mode, false)
                    && !std::mem::replace(&mut reported, true)
                {
                    journal::write(&format!("keyboard light: {error}"));
                }
            }
        });
    }

    /// `ApplyGPUColor` 和 `ApplyBattery`：Static 加一个颜色，先 APPLY 后 SET。
    fn one_color(&self, color: Color, mode: i32) -> Result<(), String> {
        const SPEED: u8 = 0xeb;
        let color = if self.model.is_ally() && mode == BATTERY {
            color_dim(color, self.keyboard().0, 1.)
        } else {
            color
        };
        self.stream(color);
        let reports = mode_reports(0, [color; 2], SPEED, self.white_light());
        let mut results = vec![write(&keyboards(), &reports.ordered(true))];
        if self.acpi_light() {
            results.push(Some(self.write_acpi_light(AcpiKeyboard::Color {
                mode: 0,
                color,
                speed: SPEED,
            })));
        }
        accepted(results)
    }

    /// 0 Standard、1 Eco、2 Ultimate。
    fn gpu_mode(&self) -> i32 {
        if self.gpu_direct() {
            return 2;
        }
        let eco = gpu_eco_device(self.model.is_vivo_zen_pro());
        i32::from(self.read_scalar(eco) == Some(1))
    }

    /// 换了显卡模式后更新 GPU Mode 灯效的颜色。
    pub fn refresh_gpu_color(&self) -> Result<(), String> {
        let look = self.look();
        if look.mode != GPU_MODE {
            return Ok(());
        }
        self.gate()?;
        self.send_look(look)
    }

    fn gradient(&self, look: Look) -> Result<(), String> {
        if !self.aura.strix() {
            return self.solid(look.color(0), true);
        }
        let lamps = self.aura.live().lamps.device.is_some();
        let colors = gradient(look.color(0), look.color(1), lamps);
        self.zones(&colors, true)?;
        self.zones(&colors, false)
    }

    fn ambient(&self, first: bool) -> Result<(), String> {
        if !self.aura.live().on || self.aura.locked.load(Ordering::Acquire) {
            return Ok(());
        }
        // 移动或缩放窗口时跳过，取屏幕会让拖动变卡。
        if screen_colors::moving_window() {
            return Ok(());
        }
        let strix = self.aura.strix();
        let Some(pixels) = screen_colors::lower_screen() else {
            return Ok(());
        };
        let targets = ambient_zones(&pixels, strix, self.keyboard().0);
        let used = if strix { 8 } else { 1 };
        let mut changed = first;
        let colors = {
            let mut live = self.aura.live();
            for (zone, target) in targets.into_iter().enumerate().take(used) {
                live.smooth[zone].set(target);
                // 源码比较时和保存时各取一次值，每取一次就向目标靠近一步。
                changed |= color(live.smooth[zone].sample()) != live.ambient[zone];
                live.ambient[zone] = color(live.smooth[zone].sample());
            }
            live.ambient
        };
        if !changed {
            return Ok(());
        }
        if strix {
            self.zones(&colors, first)
        } else {
            self.solid(colors[0], first)
        }
    }

    fn layout(&self) -> DirectLayout {
        let found = self.aura.detection();
        DirectLayout {
            four_zone: found.is_some_and(|found| found.kind == BacklightType::MultiZone),
            flipped: self.model.is_strix_flipped(),
            old_strix: found.is_some_and(|found| found.old_strix),
            numpad: self.model.is_strix_numpad(),
            rear_strip: found.is_some_and(|found| found.rear_strip),
            g835: self.model.contains_model("G835"),
        }
    }

    /// `ApplyDirect(Color)`。
    fn solid(&self, color: Color, first: bool) -> Result<(), String> {
        self.stream(color);
        let context = {
            let live = self.aura.live();
            SolidContext {
                on: live.on,
                acpi: self.acpi_light(),
                lamp_available: live.lamps.device.is_some(),
                no_direct_rgb: self.model.no_direct_rgb(),
                strix: self.aura.strix(),
                white: self.white_light(),
                init: first || live.init,
                layout: self.layout(),
            }
        };
        self.play(direct_solid(color, context))
    }

    /// `ApplyDirect(Color[])`。
    fn zones(&self, colors: &[Color; 8], first: bool) -> Result<(), String> {
        self.stream(colors[3]);
        let (on, lamps, start) = {
            let live = self.aura.live();
            (live.on, live.lamps.device.is_some(), first || live.init)
        };
        if !on {
            return Ok(());
        }
        if lamps {
            return self.lamp_zones(colors);
        }
        let steps = direct_legacy(self.layout(), DirectColors::Zones(colors), start);
        self.play(steps.unwrap_or_default())
    }

    fn play(&self, steps: Vec<DirectStep>) -> Result<(), String> {
        for step in steps {
            match step {
                DirectStep::Feature(message) => {
                    let mut live = self.aura.live();
                    live.feature(&self.model, &message)?;
                    live.init = false;
                }
                DirectStep::DelayMs(delay) => {
                    std::thread::sleep(Duration::from_millis(delay.into()));
                }
                DirectStep::AcpiRgb(color, speed) => {
                    self.write_acpi_light(AcpiKeyboard::Color {
                        mode: 0,
                        color,
                        speed,
                    })?;
                }
                DirectStep::LampColor(color) => self.lamp_zones(&[color; 8])?,
            }
        }
        Ok(())
    }

    /// `AsusLampArray.SetMode`。
    fn lamp_mode(&self, mode: i32) {
        let change = {
            let mut live = self.aura.live();
            live.lamps.probe(&self.model);
            let change = mode_change(live.lamps.device.is_some(), mode);
            if change == ModeChange::ClearControlled {
                live.lamps.controlled = false;
            }
            change
        };
        if change == ModeChange::Reset {
            self.reset_lamps();
        }
    }

    fn reset_lamps(&self) {
        let mut live = self.aura.live();
        let Some((base, _)) = live.lamps.device else {
            return;
        };
        for step in asus_planner::input::lamp::reset(base, true) {
            let result = match step {
                ControlStep::Lamp(message) => live.lamps.send(&message),
                _ => live.feature(&self.model, &asus_planner::input::lamp::AURA_RESET),
            };
            if let Err(error) = result {
                journal::write(&format!("keyboard lamps: {error}"));
            }
        }
        live.lamps.controlled = false;
    }

    /// `Release`：退出前把灯交还给键盘。
    pub fn release_lights(&self) {
        self.aura.run.fetch_add(1, Ordering::AcqRel);
        audio::unsubscribe(LISTENER);
        if self.aura.live().lamps.controlled {
            self.reset_lamps();
        }
    }

    /// `SetColors`。
    fn lamp_zones(&self, zones: &[Color; 8]) -> Result<(), String> {
        self.send_lamps(|lamps| zone_colors(lamps, zones))
    }

    /// `SetLamps`。
    fn send_lamps(&self, colors: impl FnOnce(&[Lamp]) -> Vec<Color>) -> Result<(), String> {
        let (base, controlled) = {
            let live = self.aura.live();
            let Some((base, _)) = live.lamps.device else {
                return Ok(());
            };
            (base, live.lamps.controlled)
        };
        if !controlled {
            for step in asus_planner::input::lamp::control(base) {
                match step {
                    ControlStep::Lamp(message) => self.aura.live().lamps.send(&message)?,
                    ControlStep::ApplyPower => self.send_power(self.light_power())?,
                    ControlStep::AuraEnable | ControlStep::AuraReset => {
                        let message = asus_planner::input::lamp::AURA_ENABLE;
                        self.aura.live().feature(&self.model, &message)?;
                    }
                }
            }
            self.aura.live().lamps.controlled = true;
        }
        let mut live = self.aura.live();
        let result = multi_reports(base, &colors(&live.lamps.lamps))
            .iter()
            .try_for_each(|report| live.lamps.send(report));
        if result.is_err() {
            // 键盘断开过：下次重新找。
            live.lamps = Lamps::default();
        }
        result
    }

    fn write_acpi_light(&self, light: AcpiKeyboard) -> Result<(), String> {
        Self::coordinator(self.accepted_authority()?)?
            .write_keyboard(light)
            .map_err(|error| self.write_error(&error))
    }
}

fn color(Rgb { r, g, b }: Rgb) -> Color {
    [r, g, b]
}

/// 写了几处，有一处成功就算成功，否则返回第一个错误。None 是没有这种设备：
/// 源码这时什么也不写，也不报错，例如拆下了键盘。
pub fn accepted(sent: impl IntoIterator<Item = Option<Result<(), String>>>) -> Result<(), String> {
    first_success(sent.into_iter().flatten()).unwrap_or(Ok(()))
}

fn first_success(
    results: impl IntoIterator<Item = Result<(), String>>,
) -> Option<Result<(), String>> {
    let better = |first: Result<(), String>, next| {
        if first.is_err() && next == Ok(()) {
            next
        } else {
            first
        }
    };
    results.into_iter().reduce(better)
}

/// `AsusHid.AuraProbe`：只问第一个键盘。
fn probe_keyboard(messages: &[&[u8]], query: bool) -> Result<Option<Vec<u8>>, String> {
    let found = open(&keyboards(), AURA_ID)?;
    let _bus = bus();
    let (_, device) = &found[0];
    for message in messages {
        device.write(message).map_err(|error| error.to_string())?;
    }
    if !query {
        return Ok(None);
    }
    let Some(seed) = padded_feature(&[AURA_ID], device.feature_length()) else {
        return Ok(None);
    };
    let response = device.get(&seed).map_err(|error| error.to_string())?;
    Ok(probe_response(&response).map(<[u8]>::to_vec))
}

/// `Power` 的位对应的亮灯时机；`battery` 表示使用中改看“用电池时”那几位。
fn lit_when(states: i32, battery: bool) -> Power {
    let zone = |index: i32| {
        let bits = states >> (index * 3);
        let awake = if battery {
            states & (POWER_BATTERY << index) != 0
        } else {
            bits & POWER_AWAKE != 0
        };
        ZonePower {
            boot: bits & POWER_BOOT != 0,
            awake,
            sleep: bits & POWER_SLEEP != 0,
            shutdown: bits & POWER_BOOT != 0,
        }
    };
    Power {
        keyboard: zone(0),
        logo: zone(1),
        bar: zone(2),
        lid: zone(3),
        // 源码让后灯条跟随背板。
        rear: zone(3),
    }
}

/// 没有设过时每个灯区都亮；沿用 G-Helper 配置里关掉的。
pub fn imported_power() -> i32 {
    let mut states = 0;
    for (index, zone) in ["", "_logo", "_bar", "_lid"].into_iter().enumerate() {
        let value = |state: &str, suffix: &str| {
            ghelper_int(&format!("keyboard_{state}{zone}{suffix}")).map(|value| value != 0)
        };
        for (bit, state) in [
            (POWER_AWAKE, "awake"),
            (POWER_SLEEP, "sleep"),
            (POWER_BOOT, "boot"),
        ] {
            if value(state, "").unwrap_or(true) {
                states |= bit << (index * 3);
            }
        }
        let awake = value("awake", "").unwrap_or(true);
        if value("awake", "_bat").unwrap_or(awake) {
            states |= POWER_BATTERY << index;
        }
    }
    states
}

/// G-Helper 配置里的颜色是 ARGB 整数；没有设过为白色。
pub fn imported_color(key: &str) -> i32 {
    let argb = ghelper_value(key).and_then(|value| value.as_i64());
    argb.map_or(0xff_ffff, |argb| (argb & 0xff_ffff) as i32)
}

fn keyboards() -> Vec<u16> {
    [MAIN_AURA_PIDS, REAR_LIGHT_PIDS].concat()
}

/// `AsusHid.FindDevices`。
fn find(products: &[u16], report: u8) -> Result<Vec<(u16, WindowsHidProvider)>, String> {
    WindowsHidProvider::open_by_feature_report(ASUS_ID, products, report, TIMEOUT_MS)
        .map_err(|error| error.to_string())
}

/// 至少要有一个。
fn open(products: &[u16], report: u8) -> Result<Vec<(u16, WindowsHidProvider)>, String> {
    let found = find(products, report)?;
    if found.is_empty() {
        return Err(format!("no ASUS keyboard has report {report:02X}"));
    }
    Ok(found)
}

/// 有没有接受这种报告的键盘或手柄。
pub fn input_found(report: u8) -> bool {
    open(&keyboards(), report).is_ok()
}

/// `AsusHid.WriteInput`：长度不足时由 hidapi 补零。
pub fn set_feature(report: u8, message: &[u8]) -> Option<Result<(), String>> {
    each(&keyboards(), report, |device| device.set(message))
}

/// 能改写 M 键的键盘（`MKeyControl.FindDevice`）。
pub struct MKeyDevice(WindowsHidProvider);

impl MKeyDevice {
    pub fn open() -> Result<Self, String> {
        let mut found = open(&keyboards(), AURA_ID)?;
        let usages: Vec<Vec<u32>> = found
            .iter()
            .map(|(_, device)| device.usage().into_iter().collect())
            .collect();
        let usages: Vec<&[u32]> = usages.iter().map(Vec::as_slice).collect();
        let index = mkey::select_device(&usages).unwrap_or(0);
        Ok(Self(found.swap_remove(index).1))
    }

    /// 各键的出厂动作；键盘不支持时为空。
    pub fn defaults(&self) -> Vec<u8> {
        let _bus = bus();
        if self.0.set(&mkey::PROBE_REQUEST).is_err() {
            return Vec::new();
        }
        let mut seed = vec![0; self.0.feature_length().max(2)];
        seed[0] = AURA_ID;
        for _ in 0..mkey::PROBE_TRIES {
            std::thread::sleep(Duration::from_millis(mkey::PROBE_DELAY_MS.into()));
            let Ok(response) = self.0.get(&seed) else {
                return Vec::new();
            };
            if let Some(defaults) = mkey::probe_defaults(&response) {
                return defaults.to_vec();
            }
        }
        Vec::new()
    }

    pub fn send(&self, report: &[u8]) -> Result<(), String> {
        let _bus = bus();
        self.0.set(report).map_err(|error| error.to_string())
    }
}

/// `AsusHid.Write`：一条写不进去也继续写后面的。
fn write(products: &[u16], messages: &[&[u8]]) -> Option<Result<(), String>> {
    each(products, AURA_ID, |device| {
        let mut result = Ok(());
        for message in messages {
            result = result.and(device.write(message).map(drop));
        }
        result
    })
}

/// 发给每个设备；有一个收下就算成功，否则是第一个错误。没有设备时是 None。
fn each<E: std::fmt::Display>(
    products: &[u16],
    report: u8,
    send: impl Fn(&WindowsHidProvider) -> Result<(), E>,
) -> Option<Result<(), String>> {
    let devices = match find(products, report) {
        Ok(devices) => devices,
        Err(error) => return Some(Err(error)),
    };
    let _bus = bus();
    first_success(devices.iter().map(|(product, device)| {
        send(device).map_err(|error| format!("keyboard {product:04X}: {error}"))
    }))
}

/// `FindHidStream`：个别机型有指定的产品编号。
pub fn open_stream(
    model: &ModelIdentity,
    report: u8,
    timeout_ms: u32,
) -> Option<WindowsHidProvider> {
    let mut found =
        WindowsHidProvider::open_by_feature_report(ASUS_ID, &keyboards(), report, timeout_ms)
            .ok()?;
    let preferred: [(bool, &[u16]); 3] = [
        (model.is_z13(), &[0x1a30]),
        (model.is_s17() && report == INPUT_ID, REAR_LIGHT_PIDS),
        (model.is_duo(), &[0x1cd7, 0x1cd8]),
    ];
    let index = preferred
        .iter()
        .filter(|(applies, _)| *applies)
        .find_map(|(_, products)| found.iter().position(|(id, _)| products.contains(id)))
        .unwrap_or(0);
    (index < found.len()).then(|| found.swap_remove(index).1)
}

/// 读取按键的设备。
pub fn open_keys(model: &ModelIdentity, timeout_ms: u32) -> Option<WindowsHidProvider> {
    open_stream(model, INPUT_ID, timeout_ms)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn power_bits_reach_their_own_zone() {
        let logo_sleep = POWER_SLEEP << 3;
        let power = lit_when(logo_sleep | POWER_BATTERY << 2, false);
        assert!(power.logo.sleep && !power.logo.awake && !power.keyboard.sleep);
        assert!(!power.bar.awake);
        let power = lit_when(POWER_ALL & !(POWER_BATTERY << 3), true);
        assert!(power.keyboard.awake && power.bar.awake && !power.lid.awake && !power.rear.awake);
    }

    #[test]
    fn a_missing_keyboard_is_not_an_error_and_hides_none() {
        let failed = |text: &str| Some(Err(text.to_owned()));
        assert_eq!(accepted([None, None]), Ok(()));
        assert_eq!(accepted([None, failed("ACPI")]), Err("ACPI".to_owned()));
        assert_eq!(accepted([failed("HID"), Some(Ok(()))]), Ok(()));
        assert_eq!(
            accepted([failed("HID"), failed("ACPI")]),
            Err("HID".to_owned())
        );
    }

    #[test]
    fn colours_are_split_into_bytes() {
        assert_eq!(rgb(0x12_3456), [0x12, 0x34, 0x56]);
    }
}
