//! `AsusMouse` 的连接状态和 `AsusMouseSettings` 的窗口内容。

use super::store::Store;
use super::{Aura, Context, Device, Kind, Page, Port, Row, Tile, argb, log, rgb};
use asus_planner::mouse::{
    AuraAnimationSpeed, AuraLighting, BindingLayer, COMBO_BINDINGS, DpiSetting, ExchangeStep,
    KEYBOARD_ACTIONS, LIGHTING_OFF, Lighting, LightingPlan, LightingZone, MULTIMEDIA_ACTIONS,
    Mouse, MouseModel, MouseProfile, POLLING_HZ, ProfileAction, RESPONSE_ATTEMPTS, RapidFire,
    ReadRequest, ReadSetting, SPEED_SHIFT_CODE, SensorSetting, ZoneMode, arion_restore_lighting,
    event_requests_profile_read, response_exchange_step, write_only_binding_key,
};
use std::sync::Arc;
use std::time::Instant;

/// `Enum.GetValues(LightingMode)` 的次序。
const LIGHTING_MODES: [(u8, &str); 8] = [
    (0, "{Static}"),
    (1, "{Breathe}"),
    (2, "{Color Cycle}"),
    (3, "{Rainbow}"),
    (4, "{React}"),
    (5, "{Comet}"),
    (6, "{Battery State}"),
    (LIGHTING_OFF, "{Off}"),
];
/// `POLLING_HZ` 中 8000 Hz 的序号，这时不能开 Motion Sync。
const RATE_8000: u8 = 6;
/// 区域模式可选的回报率。
const ZONE_RATES: [u8; 4] = [3, 4, 5, 6];
const NEVER: u8 = 0xff;
const MAX_DPI_SLOTS: usize = 4;
/// 没有 DPI 颜色的型号，按钮固定用这四种颜色。
const DPI_COLORS: [i32; 4] = [0xff0000, 0x800080, 0x0000ff, 0x008000];

/// `ByteArrayToString`。
fn bytes(packet: &[u8]) -> String {
    packet.iter().map(|byte| format!("{byte:02x} ")).collect()
}

pub struct MouseDevice {
    mouse: Mouse,
    port: Box<dyn Port>,
    product_id: u16,
    ready: bool,
    gone: bool,
    /// 读 `usb_packet_logger` 用；接口打开后才有。
    store: Option<Store>,
    /// 最近一次往返结束的时间；直接变色要等 200 ms。
    last_exchange: Option<Instant>,
    battery: i32,
    charging: bool,
    low_warning: i32,
    power_off: u8,
    profile: i32,
    dpi_profile: i32,
    dpi_count: u8,
    dpi: Vec<Option<DpiSetting>>,
    polling: u8,
    angle_snapping: bool,
    angle_degrees: i16,
    lift_off: u8,
    debounce: u8,
    acceleration: i32,
    deceleration: i32,
    motion_sync: bool,
    zone_mode: ZoneMode,
    lighting: Vec<Option<Lighting>>,
    bindings: [u16; 16],
    bindings_ready: bool,
    /// 窗口里正在看的灯区和绑定层。
    zone: LightingZone,
    shift_layer: bool,
    /// 绑定下拉框的内容；分组标题没有动作码。
    actions: Vec<Option<u16>>,
    action_names: Arc<[String]>,
}

/// `Slider.Value`：取最接近的一格。
fn nearest(value: i32, step: i32) -> i32 {
    (value as f32 / step as f32).round_ties_even() as i32 * step
}

/// `sliderZoneModeDPI`：上限和刻度照型号，下限是界面上固定的 400。
fn zone_range(model: MouseModel) -> (i32, i32, i32) {
    (400, model.max_dpi(), model.dpi_increment())
}

impl MouseDevice {
    pub fn new(mouse: Mouse, port: Box<dyn Port>) -> Self {
        let model = mouse.model;
        let docked = matches!(model, MouseModel::StrixArion | MouseModel::BulwarkDock);
        let mut actions = Vec::new();
        let mut names = Vec::new();
        let combos: Vec<(u16, &str)> = COMBO_BINDINGS.iter().map(|c| (c.code, c.label)).collect();
        for (title, items) in [
            ("{Mouse}", mouse.mouse_actions()),
            ("{Combos}", combos.as_slice()),
            ("{Multimedia}", MULTIMEDIA_ACTIONS),
            ("{Keyboard}", KEYBOARD_ACTIONS),
        ] {
            actions.push(None);
            names.push(format!("— {title} —"));
            for (code, name) in items {
                actions.push(Some(*code));
                names.push((*name).to_owned());
            }
        }
        Self {
            mouse,
            port,
            product_id: model.product_id().unwrap_or(0),
            ready: false,
            gone: false,
            store: None,
            last_exchange: None,
            battery: 0,
            charging: false,
            low_warning: 0,
            power_off: 0,
            profile: 0,
            dpi_profile: 0,
            dpi_count: model.dpi_profile_count() as u8,
            dpi: vec![None; model.dpi_profile_count()],
            polling: 0,
            angle_snapping: false,
            angle_degrees: 0,
            lift_off: 0,
            debounce: 0,
            acceleration: 0,
            deceleration: 0,
            motion_sync: false,
            zone_mode: ZoneMode::default(),
            lighting: vec![docked.then(Lighting::default); model.lighting_zones().len().max(1)],
            bindings: [0; 16],
            bindings_ready: false,
            zone: LightingZone::All,
            shift_layer: false,
            actions,
            action_names: names.into(),
        }
    }

    /// `WriteForResponse`：清空缓冲，写入后读回应；只有超时才重新写入，最多三次。
    fn exchange(&mut self, packet: &[u8], match_length: usize) -> Option<Vec<u8>> {
        if self.gone {
            return None;
        }
        let packet = self.mouse.padded_packet(packet.to_vec());
        let response = self.attempts(&packet, match_length);
        self.last_exchange = Some(Instant::now());
        response
    }

    fn attempts(&mut self, packet: &[u8], match_length: usize) -> Option<Vec<u8>> {
        let name = self.mouse.model.display_name();
        // `IsPacketLoggerEnabled`。
        let verbose = self
            .store
            .as_ref()
            .is_some_and(|store| store.is("usb_packet_logger"));
        let trace = |text: &dyn Fn() -> String| {
            if verbose {
                log(&format!("{name}: {}", text()));
            }
        };
        let took =
            |what: &str, since: Instant| format!("{what} took {}ms", since.elapsed().as_millis());
        self.port.drain(packet.len());
        for attempt in 0..RESPONSE_ATTEMPTS {
            // 源码写的是剩余次数减二，所以依次是 1、0、-1。
            let shown = 1 - attempt as i32;
            trace(&|| format!("Sending packet: {} Try {shown} of 3", bytes(packet)));
            let started = Instant::now();
            if self.port.write(packet).is_err() {
                log(&format!("{name}: Failed to write packet"));
                self.gone = true;
                return None;
            }
            trace(&|| took("Write", started));
            let mut first = true;
            loop {
                let mut response = vec![0; packet.len()];
                let started = Instant::now();
                match self.port.read(&mut response, packet[0]) {
                    Ok(0) => {
                        log(&format!("{name}: Timeout reading packet. Trying again."));
                        break;
                    }
                    Ok(_) => trace(&|| took("Read", started)),
                    Err(_) => {
                        log(&format!("{name}: Failed to read packet"));
                        self.gone = true;
                        return None;
                    }
                }
                match response_exchange_step(packet, &response, first, match_length) {
                    ExchangeStep::Accept => {
                        trace(&|| format!("Read packet: {}", bytes(&response)));
                        // 读电量时鼠标没醒也会这样回答，不必记。
                        let failed = first && response[1..3] == [0xff, 0xaa];
                        if failed && packet[1..3] != [0x12, 0x07] {
                            log(&format!("{name}: Mouse returned error (FF AA)"));
                        }
                        return Some(response);
                    }
                    ExchangeStep::Discard => {
                        trace(&|| format!("Read packet: {}", bytes(&response)));
                        log(&format!("{name}: Received empty packet. Stopping here."));
                        return None;
                    }
                    ExchangeStep::ReadAgain => trace(&|| {
                        let read = bytes(&response);
                        format!("Read wrong packet left in buffer: {read}. Retrying...")
                    }),
                }
                first = false;
            }
        }
        None
    }

    fn ask(&mut self, request: ReadRequest) -> Option<Vec<u8>> {
        self.exchange(&request.bytes, request.match_length)
    }

    fn read(&mut self, setting: ReadSetting) -> Option<Vec<u8>> {
        let request = self.mouse.read_request(setting)?;
        self.ask(request)
    }

    /// 依次写入；源码不检查写入的回应。
    fn send(&mut self, packets: Option<Vec<Vec<u8>>>) -> bool {
        let Some(packets) = packets else {
            return false;
        };
        for packet in packets {
            self.exchange(&packet, 3);
        }
        !self.gone
    }

    fn sensor(&mut self, setting: SensorSetting) -> bool {
        let packets = self.mouse.plan_sensor(setting);
        self.send(packets)
    }

    fn read_profile(&mut self) {
        let Some(response) = self.read(ReadSetting::Profile) else {
            return;
        };
        if let Some(state) = self.mouse.parse_profile(&response) {
            self.profile = state.profile;
            self.dpi_profile = state.dpi_profile.unwrap_or(self.dpi_profile);
            self.dpi_count = state.dpi_count.unwrap_or(self.dpi_count);
        }
    }

    fn read_dpi(&mut self) {
        let values = self.read(ReadSetting::Dpi);
        let colors = values
            .is_some()
            .then(|| self.read(ReadSetting::DpiColors))
            .flatten();
        self.mouse
            .apply_dpi_responses(&mut self.dpi, values.as_deref(), colors.as_deref());
    }

    fn read_bindings(&mut self, context: &Context) {
        let first = self.read(ReadSetting::Bindings(0));
        let second = self
            .mouse
            .next_binding_read(first.as_deref())
            .and_then(|request| self.ask(request));
        let cached: [Option<i32>; 16] = std::array::from_fn(|slot| {
            self.mouse
                .write_only_slots()
                .contains(&slot)
                .then(|| {
                    context
                        .store
                        .int(&write_only_binding_key(self.product_id, slot))
                })
                .flatten()
        });
        let read =
            self.mouse
                .parse_bindings(self.bindings, first.as_deref(), second.as_deref(), &cached);
        self.bindings_ready = read.ready;
        self.bindings = read.slots;
    }

    fn read_setting(&mut self, setting: ReadSetting, context: &Context) {
        match setting {
            ReadSetting::Profile => return self.read_profile(),
            ReadSetting::Dpi => return self.read_dpi(),
            ReadSetting::DpiColors => return,
            ReadSetting::Bindings(_) => return self.read_bindings(context),
            _ => {}
        }
        let Some(response) = self.read(setting) else {
            return;
        };
        let mouse = self.mouse;
        match setting {
            ReadSetting::Polling => {
                if let Some(state) = mouse.parse_polling(&response) {
                    self.polling = state.rate;
                    self.angle_snapping = state.angle_snapping.unwrap_or(self.angle_snapping);
                    self.angle_degrees = state.angle_degrees.unwrap_or(self.angle_degrees);
                }
            }
            ReadSetting::LiftOff => {
                self.lift_off = mouse.parse_lift_off(&response).unwrap_or(self.lift_off);
            }
            ReadSetting::Debounce => {
                self.debounce = mouse.parse_debounce(&response).unwrap_or(self.debounce);
            }
            ReadSetting::Acceleration => {
                if let Some((up, down)) = mouse.parse_acceleration(&response) {
                    self.acceleration = up.map_or(self.acceleration, i32::from);
                    self.deceleration = down.map_or(self.deceleration, i32::from);
                }
            }
            ReadSetting::MotionSync => {
                self.motion_sync = mouse
                    .parse_motion_sync(&response)
                    .unwrap_or(self.motion_sync);
            }
            ReadSetting::ZoneMode => {
                self.zone_mode = mouse.parse_zone_mode(&response).unwrap_or(self.zone_mode);
            }
            _ => {}
        }
    }

    /// `ReadLightingSetting`：任何一次没有回应就停下。
    fn read_lighting(&mut self) {
        let zones = self.mouse.model.lighting_zones();
        if self.mouse.packed_lighting() {
            let Some(response) = self.read(ReadSetting::Lighting(LightingZone::All)) else {
                return;
            };
            for (index, zone) in zones.iter().enumerate() {
                if let Some(light) = self.mouse.parse_lighting(&response, *zone) {
                    self.lighting[index] = Some(light);
                }
            }
            return;
        }
        for (index, zone) in zones.iter().enumerate() {
            let Some(response) = self.read(ReadSetting::Lighting(*zone)) else {
                return;
            };
            if let Some(light) = self.mouse.parse_lighting(&response, *zone) {
                self.lighting[index] = Some(light);
            }
        }
    }

    fn light(&self) -> Option<Lighting> {
        self.mouse.cached_lighting(&self.lighting, self.zone)
    }

    fn apply_light(&mut self, plan: Option<LightingPlan>, zone: LightingZone, context: &Context) {
        let setting = match plan {
            Some(LightingPlan::Hid { setting, packets }) => {
                self.send(Some(packets));
                setting
            }
            Some(LightingPlan::Arion {
                writes,
                config_blob_on_success,
            }) => {
                let packets: Vec<_> = writes.iter().map(|write| write.scsi_packet()).collect();
                if self.port.scsi(&packets) {
                    let blob: String = config_blob_on_success
                        .iter()
                        .map(|byte| format!("{byte:02X}"))
                        .collect();
                    context.store.set_text("arion_lighting", &blob);
                }
                let Some(setting) = Lighting::import(&config_blob_on_success) else {
                    return;
                };
                setting
            }
            None => return,
        };
        if zone == LightingZone::All {
            self.lighting.fill(Some(setting));
        } else {
            let index = self.mouse.lighting_zone_index(zone);
            self.lighting[index] = Some(setting);
        }
    }

    fn change_light(&mut self, context: &Context, change: impl FnOnce(&mut Lighting)) {
        let Some(mut setting) = self.light() else {
            return;
        };
        change(&mut setting);
        let plan = self.mouse.plan_lighting(Some(setting), self.zone);
        self.apply_light(plan, self.zone, context);
    }

    fn light_modes(&self) -> Vec<(u8, &'static str)> {
        LIGHTING_MODES
            .into_iter()
            .filter(|(mode, _)| {
                self.mouse.model.supports_lighting_mode(*mode)
                    && self.mouse.lighting_supported_in_zone(*mode, self.zone)
            })
            .collect()
    }

    fn current_dpi(&self) -> Option<(usize, DpiSetting)> {
        let index = usize::try_from(self.dpi_profile - 1).ok()?;
        Some((index, (*self.dpi.get(index)?)?))
    }

    /// 改第 `index` 档。编号写在那一行的 id 里：滑杆和文字框的值可能在换了一档以后才到。
    fn change_dpi(&mut self, index: usize, change: impl FnOnce(&mut DpiSetting)) {
        let Some(mut setting) = self.dpi.get(index).copied().flatten() else {
            return;
        };
        change(&mut setting);
        let packets = self.mouse.plan_dpi_value(Some(setting), index as u8 + 1);
        if self.send(packets) {
            self.dpi[index] = Some(setting);
        }
    }

    fn pick_dpi(&mut self, index: usize) {
        if index < usize::from(self.dpi_count) {
            if let Some(change) = self.mouse.plan_active_dpi(index as i32 + 1, self.dpi_count) {
                self.send(Some(change.packets));
                self.dpi_profile = change.active;
            }
        } else if self.mouse.model.can_change_dpi_count() {
            let change = self
                .mouse
                .add_dpi_slot(self.dpi_count, self.dpi_profile, &self.dpi);
            self.apply_dpi_count(change);
        }
    }

    fn apply_dpi_count(&mut self, change: Option<asus_planner::mouse::DpiCountChange>) {
        if let Some(change) = change {
            self.send(Some(change.packets));
            self.dpi = change.slots;
            self.dpi_count = change.count;
            self.dpi_profile = change.active;
        }
    }

    fn bind(&mut self, slot: usize, index: i32, context: &Context) {
        // 选中分组标题时改选它下面的第一项。
        let picked = usize::try_from(index).ok().and_then(|index| {
            let rest = self.actions.get(index..)?;
            rest.iter().take(2).find_map(|action| *action)
        });
        let Some(action) = picked else {
            return;
        };
        let layer = if self.shift_layer {
            if action == SPEED_SHIFT_CODE {
                return;
            }
            BindingLayer::SpeedShift
        } else {
            BindingLayer::Normal
        };
        let delay = |key, default| context.store.int(key).map_or(default, |value| value as u16);
        let rapid = RapidFire {
            left: delay("mouse_rapidfire_left", 50),
            right: delay("mouse_rapidfire_right", 0),
            scroll: delay("mouse_rapidfire_scroll", 0),
        };
        let Some(plan) = self
            .mouse
            .plan_binding(self.product_id, slot, action, layer, rapid)
        else {
            return;
        };
        self.send(Some(plan.packets));
        if let Some(action) = plan.cached_normal_action {
            self.bindings[slot] = action;
        }
        if let Some((key, action)) = plan.config_update {
            context.store.set_int(&key, i32::from(action));
        }
    }

    fn action_index(&self, code: u16) -> Option<usize> {
        self.actions.iter().position(|action| *action == Some(code))
    }

    fn performance_rows(&self, rows: &mut Vec<Row>) {
        let model = self.mouse.model;
        let normal = !(model.has_zone_mode() && self.zone_mode.enabled);
        if model.dpi_profile_count() == 0 {
            return;
        }
        rows.push(Row::section("{Performance}"));
        let mut names = Vec::new();
        let mut colors = Vec::new();
        for index in 0..usize::from(self.dpi_count).min(self.dpi.len()) {
            let setting = self.dpi[index].unwrap_or_default();
            names.push(format!("DPI {}\n{}", index + 1, setting.dpi));
            colors.push(if model.has_dpi_colors() {
                rgb(setting.argb)
            } else {
                DPI_COLORS[index % MAX_DPI_SLOTS]
            });
        }
        if model.can_change_dpi_count() && names.len() < self.dpi.len().min(MAX_DPI_SLOTS) {
            names.push(String::from("+"));
        }
        let active = usize::try_from(self.dpi_profile - 1).ok();
        let mut slots = Row::choice("dpi", "DPI", active, names).enabled(normal);
        slots.colors = colors;
        slots.removable = model.can_change_dpi_count() && self.dpi_count > 2;
        rows.push(slots);
        let dpi_range = (model.min_dpi(), model.max_dpi(), model.dpi_increment());
        if let Some((slot, setting)) = self.current_dpi() {
            let (value, color) = (format!("dpi-value-{slot}"), format!("dpi-color-{slot}"));
            let mut slider =
                Row::slider(&value, "DPI", setting.dpi as i32, dpi_range, "").enabled(normal);
            slider.exponential = true;
            rows.push(slider);
            if model.has_dpi_colors() {
                rows.push(Row::color(&color, "{Color}", rgb(setting.argb)).enabled(normal));
            }
        }
        if model.can_set_polling_rate() {
            let rates = model.polling_rates(self.mouse.booster);
            rows.push(
                Row::combo(
                    "polling",
                    "{Polling Rate}",
                    rates.iter().position(|rate| *rate == self.polling),
                    rates.iter().map(|rate| rate_name(*rate)).collect(),
                )
                .enabled(normal),
            );
        }
        if model.has_angle_snapping() {
            rows.push(Row::check(
                "angle-snapping",
                "{Angle Snapping / Tuning}",
                self.angle_snapping,
            ));
        }
        if model.has_angle_tuning() {
            // 源码只在型号不支持微调、滑块隐藏时才套用型号的范围，看得到的滑块固定是这样。
            let degrees = i32::from(self.angle_degrees);
            rows.push(Row::slider("angle", "", degrees, (-20, 20, 5), "°"));
        }
        if model.has_acceleration() {
            let range = (0, model.max_acceleration(), 1);
            rows.push(Row::slider(
                "acceleration",
                "{Acceleration}",
                self.acceleration,
                range,
                "",
            ));
        }
        if model.has_deceleration() {
            let range = (0, model.max_deceleration(), 1);
            rows.push(Row::slider(
                "deceleration",
                "{Deceleration}",
                self.deceleration,
                range,
                "",
            ));
        }
        if model.has_debounce_setting() {
            let mut row = Row::slider(
                "debounce",
                "{Button Response}",
                i32::from(self.debounce),
                (2, 7, 1),
                "ms",
            );
            (row.scale, row.base) = (4, 4);
            rows.push(row);
        }
        if model.has_lift_off_setting() {
            rows.push(Row::combo(
                "lift-off",
                "{Lift Off Distance}",
                Some(usize::from(self.lift_off)),
                vec![String::from("{Low}"), String::from("{High}")],
            ));
        }
        if model.has_motion_sync() {
            let fast = self.polling == RATE_8000;
            rows.push(
                Row::check("motion-sync", "{Motion Sync}", self.motion_sync && !fast)
                    .enabled(!fast),
            );
        }
        if model.has_zone_mode() {
            rows.push(Row::check(
                "zone-mode",
                "{Zone Mode}",
                self.zone_mode.enabled,
            ));
            let mut slider =
                Row::slider("zone-dpi", "DPI", self.zone_mode.dpi, zone_range(model), "")
                    .enabled(self.zone_mode.enabled);
            slider.exponential = true;
            rows.push(slider);
            rows.push(
                Row::combo(
                    "zone-polling",
                    "{Polling Rate}",
                    ZONE_RATES
                        .iter()
                        .position(|rate| *rate == self.zone_mode.polling),
                    ZONE_RATES.iter().map(|rate| rate_name(*rate)).collect(),
                )
                .enabled(self.zone_mode.enabled),
            );
        }
    }

    fn lighting_rows(&self, rows: &mut Vec<Row>, context: &Context) {
        let model = self.mouse.model;
        if !model.has_rgb() {
            return;
        }
        rows.push(Row::section("{Lighting}"));
        let zones = self.shown_zones();
        if zones.len() > 1 {
            rows.push(Row::choice(
                "light-zone",
                "",
                zones.iter().position(|zone| *zone == self.zone),
                zones
                    .iter()
                    .map(|zone| zone_name(*zone).to_owned())
                    .collect(),
            ));
        }
        let sync = context.store.is("mouse_aura_sync");
        rows.push(Row::check("aura-sync", "{Sync with laptop}", sync));
        let Some(light) = self.light() else {
            return;
        };
        let modes = self.light_modes();
        rows.push(
            Row::combo(
                "light-mode",
                "{Lighting Mode}",
                modes.iter().position(|(mode, _)| *mode == light.mode),
                modes.iter().map(|(_, name)| (*name).to_owned()).collect(),
            )
            .enabled(!sync),
        );
        rows.push(Row::slider(
            "light-brightness",
            "{Brightness}",
            light.brightness,
            (0, model.max_brightness(), 1),
            "",
        ));
        let random = self.mouse.lighting_supports_random(light.mode);
        if random {
            rows.push(Row::check("light-random", "{Random}", light.random).enabled(!sync));
        }
        // `SupportsColorSetting`；可以随机的灯效，选了随机就不显示颜色。
        if (random && !light.random) || (!random && matches!(light.mode, 0 | 1 | 4 | 5)) {
            rows.push(Row::color("light-color", "{Color}", rgb(light.argb)).enabled(!sync));
        }
        if self.mouse.lighting_supports_speed(light.mode) {
            let names = ["{Slow}", "{Normal}", "{Fast}"];
            rows.push(
                Row::combo(
                    "light-speed",
                    "{Animation Speed}",
                    Some(usize::from(9u8.saturating_sub(light.speed) / 2)),
                    names.map(str::to_owned).to_vec(),
                )
                .enabled(!sync),
            );
        }
        if self.mouse.lighting_supports_direction(light.mode) {
            let names = ["{Clockwise}", "{Counterclockwise}"];
            let index = usize::from(light.direction);
            rows.push(
                Row::combo(
                    "light-direction",
                    "{Animation Direction}",
                    Some(if index < names.len() { index } else { 0 }),
                    names.map(str::to_owned).to_vec(),
                )
                .enabled(!sync),
            );
        }
    }

    fn energy_rows(&self, rows: &mut Vec<Row>) {
        let model = self.mouse.model;
        if !model.has_auto_power_off() && !model.has_low_battery_warning() {
            return;
        }
        rows.push(Row::section("{Energy Settings}"));
        if model.has_auto_power_off() {
            let mut names = vec![String::from("1 {Minute}")];
            names.extend([2, 3, 5, 10].map(|minutes| format!("{minutes} {{Minutes}}")));
            names.push(String::from("{Never}"));
            let index = if self.power_off == NEVER {
                names.len() - 1
            } else {
                usize::from(self.power_off)
            };
            rows.push(Row::combo(
                "power-off",
                "{Auto Power Off After}",
                (index < names.len()).then_some(index),
                names,
            ));
        }
        if model.has_low_battery_warning() {
            rows.push(Row::slider(
                "low-battery",
                "{Low Battery Warning at}",
                self.low_warning,
                (
                    0,
                    model.low_battery_warning_max(),
                    model.low_battery_warning_step(),
                ),
                "%",
            ));
        }
    }

    /// 只有一个灯区时源码只显示 All 按钮，这里整排省略。
    fn shown_zones(&self) -> Vec<LightingZone> {
        let supported = self.mouse.model.lighting_zones();
        let mut zones = vec![LightingZone::All];
        if supported.len() > 1 {
            zones.extend(
                [
                    LightingZone::Logo,
                    LightingZone::Scrollwheel,
                    LightingZone::Underglow,
                    LightingZone::Dock,
                ]
                .into_iter()
                .filter(|zone| supported.contains(zone)),
            );
        }
        zones
    }

    fn binding_rows(&self, context: &Context) -> Vec<Row> {
        if !self.mouse.model.has_button_bindings() || !self.bindings_ready {
            return Vec::new();
        }
        let mut rows = vec![Row::section("{Key Bindings}")];
        if self.mouse.has_speed_shift() {
            rows.push(Row::choice(
                "layer",
                "",
                Some(usize::from(self.shift_layer)),
                vec![String::from("Buttons"), String::from("SpeedShift")],
            ));
        }
        for slot in self.mouse.button_slots() {
            let normal = self.bindings[slot.slot];
            // 按住会切换层的那个键，在第二层不能改。
            let locked = self.shift_layer && normal == SPEED_SHIFT_CODE;
            let code = if self.shift_layer && !locked {
                let key = asus_planner::mouse::speed_shift_binding_key(self.product_id, slot.slot);
                self.mouse
                    .speed_shift_binding(slot.slot, context.store.int(&key))
            } else {
                normal
            };
            let mut row = Row::combo(
                &format!("bind-{}", slot.slot),
                slot.name,
                self.action_index(code),
                Vec::new(),
            )
            .enabled(!locked);
            row.options = self.action_names.clone();
            rows.push(row);
        }
        rows.push(Row::action("bind-reset", &["{Reset}"]));
        rows
    }

    /// `VisualizeMouseSettings`：各灯区不同时先看第一个灯区。
    fn settle_zone(&mut self) {
        if self.mouse.model.has_rgb()
            && Mouse::lighting_zoned(&self.lighting)
            && let Some(zone) = self.mouse.model.lighting_zones().first()
        {
            self.zone = *zone;
        }
    }
}

impl Device for MouseDevice {
    fn attach(&mut self, context: &Context) {
        self.store = Some(context.store.clone());
    }

    fn tile(&self) -> Tile {
        let model = self.mouse.model;
        Tile {
            name: model.display_name().to_owned(),
            kind: if matches!(model, MouseModel::StrixArion | MouseModel::BulwarkDock) {
                Kind::Dock
            } else {
                Kind::Mouse
            },
            ready: self.ready,
            battery: model.has_battery().then_some((self.battery, self.charging)),
        }
    }

    fn page(&self, context: &Context) -> Page {
        let model = self.mouse.model;
        let mut rows = Vec::new();
        if model.has_profiles() {
            let names = (1..=model.profile_count())
                .map(|index| format!("{{Profile}} {index}"))
                .collect();
            rows.push(Row::combo(
                "profile",
                "{Profile}",
                usize::try_from(self.profile).ok(),
                names,
            ));
        }
        self.performance_rows(&mut rows);
        self.lighting_rows(&mut rows, context);
        self.energy_rows(&mut rows);
        if model.has_profiles() {
            rows.push(Row::action(
                "import-export",
                &["{Import Profile}", "{Export Profile}"],
            ));
            rows.push(Row::action("synchronize", &["{Synchronize with mouse}"]));
        }
        Page {
            title: model.display_name().to_owned(),
            battery: self.tile().battery,
            rows,
            side: self.binding_rows(context),
            ..Page::default()
        }
    }

    fn synchronize(&mut self, context: &Context) {
        let model = self.mouse.model;
        self.dpi = vec![None; model.dpi_profile_count()];
        let docked = matches!(model, MouseModel::StrixArion | MouseModel::BulwarkDock);
        if !docked {
            self.read_battery(context);
        }
        let plan = self
            .mouse
            .synchronize_after_battery(self.battery, self.charging);
        self.ready = plan.ready && !self.gone;
        if model == MouseModel::StrixArion {
            let saved = context.store.text("arion_lighting");
            self.apply_light(
                arion_restore_lighting(saved.as_deref()),
                LightingZone::All,
                context,
            );
        }
        if !self.ready {
            return;
        }
        let mut lit = false;
        for read in plan.reads_after_battery {
            if matches!(read, ReadSetting::Lighting(_)) {
                if !lit {
                    self.read_lighting();
                    lit = true;
                }
            } else {
                self.read_setting(read, context);
            }
        }
        self.settle_zone();
    }

    fn read_battery(&mut self, _: &Context) {
        let response = self.read(ReadSetting::Battery);
        if let Some(state) = self.mouse.parse_battery(response.as_deref()) {
            self.battery = state.percent.unwrap_or(self.battery);
            self.charging = state.charging.unwrap_or(self.charging);
            self.ready = state.ready.unwrap_or(self.ready);
            self.power_off = state.power_off.unwrap_or(self.power_off);
            self.low_warning = state.low_warning.unwrap_or(self.low_warning);
        }
    }

    fn set(&mut self, id: &str, value: i32, context: &Context) {
        let index = usize::try_from(value).unwrap_or(0);
        let mouse = self.mouse;
        let model = mouse.model;
        if let Some((id, slot)) = id.rsplit_once('-')
            && let Ok(slot) = slot.parse()
        {
            return match id {
                "bind" => self.bind(slot, value, context),
                "dpi-value" => {
                    let value = nearest(value, model.dpi_increment());
                    let value = value.clamp(model.min_dpi(), model.max_dpi());
                    self.change_dpi(slot, |setting| setting.dpi = value as u32);
                }
                "dpi-color" => self.change_dpi(slot, |setting| setting.argb = argb(value)),
                _ => {}
            };
        }
        match id {
            "profile" if value != self.profile => {
                if self.send(mouse.plan_profile(value)) {
                    self.profile = value;
                }
                self.synchronize(context);
            }
            "synchronize" => self.synchronize(context),
            "dpi" => self.pick_dpi(index),
            "dpi-delete" => {
                let change =
                    mouse.delete_dpi_slot(index, self.dpi_count, self.dpi_profile, &self.dpi);
                self.apply_dpi_count(change);
            }
            "polling" => {
                let Some(rate) = model.polling_rates(mouse.booster).get(index).copied() else {
                    return;
                };
                if self.sensor(SensorSetting::Polling(rate)) {
                    self.polling = rate;
                }
                // 8000 Hz 时源码把 Motion Sync 的勾去掉，也就关掉了它。
                if rate == RATE_8000 && self.motion_sync {
                    self.set("motion-sync", 0, context);
                }
            }
            "angle-snapping" => {
                if self.sensor(SensorSetting::AngleSnapping(value == 1)) {
                    self.angle_snapping = value == 1;
                }
                self.sensor(SensorSetting::AngleDegrees(self.angle_degrees));
            }
            "angle" => {
                if self.sensor(SensorSetting::AngleDegrees(value as i16)) {
                    self.angle_degrees = value as i16;
                }
            }
            "acceleration" => {
                if self.sensor(SensorSetting::Acceleration(value)) {
                    self.acceleration = value;
                }
            }
            "deceleration" => {
                if self.sensor(SensorSetting::Deceleration(value)) {
                    self.deceleration = value;
                }
            }
            "debounce" => {
                if self.sensor(SensorSetting::Debounce(value as u8)) {
                    self.debounce = value as u8;
                }
            }
            "lift-off" => {
                if self.sensor(SensorSetting::LiftOff(value as u8)) {
                    self.lift_off = value as u8;
                }
            }
            "motion-sync" => {
                let setting = SensorSetting::MotionSync {
                    enabled: value == 1,
                    polling: self.polling,
                };
                if self.sensor(setting) {
                    self.motion_sync = value == 1;
                }
            }
            "zone-mode" | "zone-dpi" | "zone-polling" => {
                let mut state = self.zone_mode;
                match id {
                    "zone-mode" => state.enabled = value == 1,
                    "zone-dpi" => {
                        let (low, high, step) = zone_range(model);
                        state.dpi = nearest(value, step).clamp(low, high);
                    }
                    _ => state.polling = ZONE_RATES.get(index).copied().unwrap_or(state.polling),
                }
                let packets = if id == "zone-mode" {
                    mouse.plan_zone_mode(state)
                } else {
                    mouse.update_active_zone_mode(state)
                };
                self.send(packets);
                self.zone_mode = state;
            }
            "light-zone" => {
                self.zone = self.shown_zones().get(index).copied().unwrap_or(self.zone);
            }
            "light-mode" => {
                let picked = self.light_modes().get(index).map(|(mode, _)| *mode);
                if let Some(mode) = picked
                    && self.light().is_some_and(|light| light.mode != mode)
                {
                    self.change_light(context, |light| light.mode = mode);
                }
            }
            "light-color" => self.change_light(context, |light| light.argb = argb(value)),
            "light-brightness" => self.change_light(context, |light| light.brightness = value),
            "light-random" => self.change_light(context, |light| light.random = value == 1),
            "light-speed" => self.change_light(context, |light| {
                light.speed = 9 - value.clamp(0, 2) as u8 * 2;
            }),
            "light-direction" => {
                self.change_light(context, |light| light.direction = value as u8);
            }
            "aura-sync" => {
                context.store.set_int("mouse_aura_sync", value);
                if value == 1 {
                    self.sync_aura(context);
                }
            }
            "power-off" => {
                let power_off = if value >= 5 { NEVER } else { value as u8 };
                if self.send(mouse.plan_energy(self.low_warning, power_off)) {
                    self.power_off = power_off;
                }
            }
            "low-battery" => {
                if self.send(mouse.plan_energy(value, self.power_off)) {
                    self.low_warning = value;
                }
            }
            "layer" => self.shift_layer = value == 1,
            "bind-reset" => {
                self.send(mouse.plan_binding_reset());
                for slot in mouse.button_slots() {
                    self.bindings[slot.slot] = slot.source;
                }
            }
            _ => {}
        }
    }

    /// `RefreshMouseData`：鼠标上的按钮也能改设置，每次打开窗口都重读。
    fn opened(&mut self, context: &Context) {
        self.zone = LightingZone::All;
        self.shift_layer = false;
        self.synchronize(context);
    }

    fn sync_aura(&mut self, context: &Context) {
        let Aura {
            mode, speed, color, ..
        } = context.aura;
        let aura = match mode {
            1 => AuraLighting::Breathing,
            2 => AuraLighting::ColorCycle,
            3 => AuraLighting::Rainbow,
            11 => AuraLighting::Comet,
            _ => AuraLighting::Other,
        };
        let speed = match speed {
            0 => AuraAnimationSpeed::Slow,
            2 => AuraAnimationSpeed::Fast,
            _ => AuraAnimationSpeed::Other,
        };
        let cached = self
            .mouse
            .cached_lighting(&self.lighting, LightingZone::All);
        let plan = self
            .mouse
            .sync_aura_lighting(self.ready, cached, aura, argb(color), speed);
        self.apply_light(plan, LightingZone::All, context);
    }

    fn stream(&mut self, color: i32, _: &Context) {
        // 硬盘盒没有 HID 接口，源码在这里的写入会失败并被忽略。
        if self.gone || self.mouse.model == MouseModel::StrixArion {
            return;
        }
        let elapsed = self
            .last_exchange
            .map_or(i64::MAX, |last| last.elapsed().as_millis() as i64);
        let cached = self
            .mouse
            .cached_lighting(&self.lighting, LightingZone::All);
        let packet =
            self.mouse
                .direct_color_packet(self.ready, false, elapsed, false, cached, argb(color));
        if let Some(packet) = packet {
            let _ = self.port.write(&packet);
        }
    }

    fn event(&mut self, report: &[u8], _: &Context) -> bool {
        if !event_requests_profile_read(report, report.len()) {
            return false;
        }
        let before = (self.profile, self.dpi_profile);
        self.read_profile();
        before != (self.profile, self.dpi_profile)
    }

    fn export(&self) -> Option<Vec<u8>> {
        let profile = MouseProfile {
            lighting: self
                .lighting
                .iter()
                .map(|light| light.unwrap_or_default())
                .collect(),
            low_warning: self.low_warning,
            power_off: self.power_off,
            lift_off: self.lift_off,
            dpi: self
                .dpi
                .iter()
                .map(|setting| setting.unwrap_or_default())
                .collect(),
            polling: self.polling,
            angle_snapping: self.angle_snapping,
            angle_degrees: self.angle_degrees,
            debounce: self.debounce,
            acceleration: self.acceleration,
            deceleration: self.deceleration,
        };
        Some(profile.export())
    }

    fn import(&mut self, data: &[u8], context: &Context) -> bool {
        let Some(profile) = self.mouse.import_profile(data, self.debounce) else {
            return false;
        };
        for action in self.mouse.plan_apply_profile(&profile) {
            match action {
                ProfileAction::Hid(packets) => {
                    self.send(Some(packets));
                }
                ProfileAction::Lighting(LightingPlan::Hid { packets, .. }) => {
                    self.send(Some(packets));
                }
                ProfileAction::Lighting(plan) => {
                    self.apply_light(Some(plan), LightingZone::All, context);
                }
            }
        }
        self.zone = LightingZone::All;
        self.synchronize(context);
        true
    }

    fn bindings(&self) -> Vec<u16> {
        if self.bindings_ready {
            self.bindings.to_vec()
        } else {
            Vec::new()
        }
    }

    fn gone(&self) -> bool {
        self.gone
    }
}

fn rate_name(rate: u8) -> String {
    POLLING_HZ
        .get(usize::from(rate))
        .map_or_else(String::new, |hz| format!("{hz} Hz"))
}

fn zone_name(zone: LightingZone) -> &'static str {
    match zone {
        LightingZone::All => "{All}",
        LightingZone::Logo => "{Logo}",
        LightingZone::Scrollwheel => "{Scrollwheel}",
        LightingZone::Underglow => "{Underglow}",
        LightingZone::Dock => "{Dock}",
    }
}

#[cfg(test)]
mod tests {
    use super::super::fake::{FakePort, context, heads};
    use super::*;

    /// 回显报头的鼠标：电量 80%，档位 2，DPI 槽 2。
    fn reply(packet: &[u8]) -> Option<Vec<u8>> {
        let mut answer = vec![0; packet.len()];
        answer[..4].copy_from_slice(&packet[..4]);
        match packet[1..4] {
            [0x12, 7, _] => {
                answer[5] = 80;
                answer[6] = 2;
                answer[7] = 20;
            }
            [0x12, 0, 0] => {
                answer[11] = 1;
                answer[12] = 2;
            }
            [0x12, 4, 0] => {
                answer[5] = 7;
                answer[7] = 15;
                answer[13] = 3;
            }
            _ => {}
        }
        Some(answer)
    }

    fn device(model: MouseModel) -> (MouseDevice, Arc<std::sync::Mutex<Vec<Vec<u8>>>>) {
        let port = FakePort::new(reply);
        let written = port.written.clone();
        let mouse = MouseDevice::new(Mouse::new(model, false), Box::new(port));
        (mouse, written)
    }

    fn row<'a>(page: &'a Page, id: &str) -> Option<&'a Row> {
        page.rows.iter().chain(&page.side).find(|row| row.id == id)
    }

    #[test]
    fn synchronizing_reads_in_the_source_order_and_fills_the_window() {
        let context = context();
        let (mut mouse, written) = device(MouseModel::GladiusIIIWireless);
        mouse.synchronize(&context);
        let sent = heads(&written, 4);
        assert_eq!(sent[0][1..3], [0x12, 7]);
        assert_eq!(sent[1][1..3], [0x12, 0]);
        assert!(mouse.tile().ready);
        assert_eq!(mouse.tile().battery, Some((80, false)));
        let page = mouse.page(&context);
        assert_eq!(row(&page, "profile").unwrap().value, 1);
        assert_eq!(row(&page, "dpi").unwrap().value, 1);
        assert_eq!(row(&page, "power-off").unwrap().value, 2);
        assert!(row(&page, "light-mode").is_some());
    }

    #[test]
    fn typed_zone_dpi_stays_between_400_and_the_top_of_the_model() {
        let context = context();
        let model = MouseModel::HarpeIIAceWireless;
        let (mut mouse, _) = device(model);
        // `Math.Round`：每格 50，正中间时取偶数格。
        for (typed, kept) in [
            (1, 400),
            (1_000_000, 42_000),
            (830, 850),
            (825, 800),
            (875, 900),
        ] {
            mouse.set("zone-dpi", typed, &context);
            assert_eq!(mouse.zone_mode.dpi, kept);
        }
    }

    #[test]
    fn a_sleeping_mouse_is_not_ready_and_nothing_more_is_read() {
        let context = context();
        let port = FakePort::new(|packet: &[u8]| {
            let mut answer = packet.to_vec();
            answer[1..3].copy_from_slice(&[0xff, 0xaa]);
            Some(answer)
        });
        let written = port.written.clone();
        let mouse = Mouse::new(MouseModel::GladiusIIIWireless, false);
        let mut mouse = MouseDevice::new(mouse, Box::new(port));
        mouse.synchronize(&context);
        assert!(!mouse.tile().ready);
        assert_eq!(heads(&written, 3).len(), 1);
    }

    #[test]
    fn a_silent_mouse_is_asked_three_times() {
        let port = FakePort::new(|_| None);
        let written = port.written.clone();
        let mouse = Mouse::new(MouseModel::GladiusIIIWireless, false);
        let mut mouse = MouseDevice::new(mouse, Box::new(port));
        mouse.synchronize(&context());
        assert_eq!(heads(&written, 3).len(), 3);
        assert!(!mouse.tile().ready && !mouse.gone());
    }

    #[test]
    fn changes_are_written_and_then_saved() {
        let context = context();
        let (mut mouse, written) = device(MouseModel::GladiusIII);
        mouse.synchronize(&context);
        heads(&written, 1);
        mouse.set("polling", 1, &context);
        let sent = heads(&written, 6);
        assert_eq!(sent[0][1..], [0x51, 0x31, 4, 0, 1]);
        assert_eq!(sent[1][1..3], [0x50, 3]);
        assert_eq!(row(&mouse.page(&context), "polling").unwrap().value, 1);

        mouse.set("dpi-value-1", 1649, &context);
        // 每格 50，1650 编码为 (1650 - 50) / 50。
        assert_eq!(heads(&written, 7)[0][1..7], [0x51, 0x31, 1, 0, 32, 0]);
        // 换到第一档以后才到的值，仍然是第二档的。
        mouse.set("dpi", 0, &context);
        let first = mouse.dpi[0];
        heads(&written, 3);
        mouse.set("dpi-value-1", 1700, &context);
        assert_eq!(heads(&written, 7)[0][1..7], [0x51, 0x31, 1, 0, 33, 0]);
        assert_eq!((mouse.dpi[0], mouse.dpi_profile), (first, 1));
    }

    #[test]
    fn picking_a_group_title_binds_the_first_action_below_it() {
        let context = context();
        let (mut mouse, written) = device(MouseModel::GladiusIII);
        mouse.synchronize(&context);
        heads(&written, 1);
        mouse.set("bind-3", 0, &context);
        let sent = heads(&written, 9);
        assert_eq!(sent[0][1..], [0x51, 0x21, 0, 0, 0xe4, 1, 0xf0, 1]);
        assert_eq!(mouse.bindings[3], 0x01f0);
    }

    #[test]
    fn laptop_lighting_is_copied_and_locks_the_controls() {
        let mut context = context();
        context.aura = Aura {
            mode: 1,
            speed: 0,
            color: 0x112233,
            color2: 0,
        };
        let (mut mouse, written) = device(MouseModel::GladiusIII);
        mouse.synchronize(&context);
        heads(&written, 1);
        mouse.set("aura-sync", 1, &context);
        assert!(context.store.is("mouse_aura_sync"));
        let sent = heads(&written, 10);
        assert_eq!(sent[0][1..4], [0x51, 0x28, 3]);
        assert_eq!(sent[0][7..], [0x11, 0x22, 0x33]);
        assert!(!row(&mouse.page(&context), "light-mode").unwrap().enabled);
    }

    #[test]
    fn opening_the_window_reads_the_mouse_again() {
        let context = context();
        let (mut mouse, written) = device(MouseModel::GladiusIII);
        mouse.synchronize(&context);
        let first = heads(&written, 4);
        mouse.set("layer", 1, &context);
        mouse.opened(&context);
        assert!(!mouse.shift_layer);
        assert_eq!(heads(&written, 4), first);
    }

    #[test]
    fn exported_settings_can_be_imported_again() {
        let context = context();
        let (mut mouse, _) = device(MouseModel::GladiusIII);
        mouse.synchronize(&context);
        let data = mouse.export().unwrap();
        assert!(data.starts_with(b"GMP1"));
        assert!(mouse.import(&data, &context));
        assert!(!mouse.import(&data[1..], &context));
    }

    #[test]
    fn every_model_builds_a_window() {
        let context = context();
        for model in asus_planner::mouse::ALL_MOUSE_MODELS {
            let (mut mouse, _) = device(model);
            mouse.synchronize(&context);
            let page = mouse.page(&context);
            assert!(!page.rows.is_empty(), "{model:?}");
            for row in page.rows.iter().chain(&page.side) {
                assert!(
                    row.range.0 < row.range.1 && row.range.2 > 0,
                    "{model:?} {row:?}"
                );
            }
        }
    }
}
