//! `AsusHeadset` 的连接状态和 `AsusHeadsetSettings` 的窗口内容。

use super::{Context, Device, Kind, Page, Port, Row, Tile, hex, log};
use crate::audio;
use asus_planner::audio::AudioLevels;
use asus_planner::headset::{
    AudioResponse, Headset, HeadsetExchangeMode, HeadsetLighting, HeadsetLightingMode,
    HeadsetLightingRead, HeadsetModel, HeadsetStep, Rgb, delta_s_enter_music_packets,
    delta_s_exit_music_packets, delta_s_lighting_off_plan, delta_s_lighting_plan,
    delta_s_music_packet,
};
use std::thread::sleep;
use std::time::Duration;

const VOICE_PROMPTS: [u8; 3] = [1, 2, 0];
const CUSTOM_PRESETS: usize = 3;
const BANDS: [&str; 10] = [
    "32", "64", "125", "250", "500", "1K", "2K", "4K", "8K", "16K",
];

pub struct HeadsetDevice {
    headset: Headset,
    port: Box<dyn Port>,
    ready: bool,
    gone: bool,
    battery: i32,
    battery_text: String,
    charging: bool,
    sleep_timer: u8,
    low_warning: u8,
    low_prompt: bool,
    light: HeadsetLightingRead,
    equalizer: bool,
    gains: [u8; 10],
    /// 下拉框选中的预设；拖动频段时，自定义的那三个会跟着保存。
    preset: Option<usize>,
    sidetone: (bool, u8),
    noise: (bool, u8),
    microphone: i32,
    voice_prompt: u8,
    anc: i32,
    anc_level: i32,
    adaptive: bool,
    dirac: bool,
    /// `musicHandler`、`audioLevels`：灯效随音乐变化时才有。
    music: Option<AudioLevels>,
}

fn rgb(value: i32) -> Rgb {
    Rgb {
        r: (value >> 16) as u8,
        g: (value >> 8) as u8,
        b: value as u8,
    }
}

fn number(color: Rgb) -> i32 {
    i32::from(color.r) << 16 | i32::from(color.g) << 8 | i32::from(color.b)
}

fn mode_name(mode: HeadsetLightingMode) -> &'static str {
    match mode {
        HeadsetLightingMode::Off => "{Off}",
        HeadsetLightingMode::Static => "{Static}",
        HeadsetLightingMode::Breathing => "{Breathe}",
        HeadsetLightingMode::Strobing => "{Strobe}",
        HeadsetLightingMode::ColorCycle => "{Color Cycle}",
        HeadsetLightingMode::Rainbow => "{Rainbow}",
        HeadsetLightingMode::MqaIndicator => "MQA Indicator",
        HeadsetLightingMode::Music => "{Music}",
    }
}

impl HeadsetDevice {
    pub fn new(headset: Headset, port: Box<dyn Port>) -> Self {
        let effect = HeadsetLighting {
            mode: HeadsetLightingMode::Static,
            brightness: 100,
            color: rgb(0xff0000),
        };
        Self {
            headset,
            port,
            ready: false,
            gone: false,
            battery: -1,
            battery_text: String::new(),
            charging: false,
            sleep_timer: 0,
            low_warning: 0,
            low_prompt: true,
            light: HeadsetLightingRead {
                mode: effect.mode,
                effect,
            },
            equalizer: false,
            gains: [0; 10],
            preset: None,
            sidetone: (false, 0),
            noise: (false, 0),
            microphone: 0,
            voice_prompt: 0,
            anc: -1,
            anc_level: -1,
            adaptive: false,
            dirac: false,
            music: None,
        }
    }

    fn exchange(&mut self, packet: &[u8]) -> Option<Vec<u8>> {
        if self.gone {
            return None;
        }
        let packet = self.headset.padded_packet(packet);
        let answer = self.transfer(&packet);
        if answer.is_err() {
            self.log(&[], ": Failed to communicate");
            // 超时或写入失败不一定是断开，系统里找不到了才移除。
            self.gone = !self.port.present();
        }
        answer.ok().flatten()
    }

    /// 假设备由 `Canned` 自己记。
    fn log(&self, packet: &[u8], what: &str) {
        if !self.port.test() {
            let name = self.headset.display_name();
            log(&format!("{name}{what}{}", hex(packet, 16)));
        }
    }

    /// 超时和读写失败一样算 `Gone`。
    fn transfer(&mut self, packet: &[u8]) -> Result<Option<Vec<u8>>, super::Gone> {
        if let HeadsetExchangeMode::DrainWriteRead { .. } = self.headset.exchange_mode() {
            self.port.drain(packet.len());
        }
        self.log(packet, " OUT: ");
        match self.headset.exchange_mode() {
            HeadsetExchangeMode::WriteOnly => {
                self.port.write(packet)?;
                Ok(None)
            }
            HeadsetExchangeMode::SetGetFeature { delay_ms } => {
                self.port.set_feature(packet)?;
                sleep(Duration::from_millis(u64::from(delay_ms)));
                let mut seed = vec![0; packet.len()];
                seed[0] = packet[0];
                let response = self.port.get_feature(&seed)?;
                self.log(&response, " IN:  ");
                Ok(Some(response))
            }
            HeadsetExchangeMode::DrainWriteRead { max_reads } => {
                self.port.write(packet)?;
                for turn in 1..=max_reads {
                    let mut response = vec![0; packet.len()];
                    if self.port.read(&mut response, packet[0])? == 0 {
                        return Err(super::Gone);
                    }
                    if response[1..3] == packet[1..3] || response[1..3] == [0xff, 0xaa] {
                        self.log(&response, " IN:  ");
                        return Ok(self.headset.exchange_response(packet, &[&response]));
                    }
                    let last = turn == max_reads;
                    self.log(&response, if last { " IN:  " } else { " EVT: " });
                }
                Ok(None)
            }
        }
    }

    fn send(&mut self, packets: Option<Vec<Vec<u8>>>) {
        for packet in packets.unwrap_or_default() {
            self.exchange(&packet);
        }
    }

    fn run(&mut self, steps: Vec<HeadsetStep>) {
        for step in steps {
            match step {
                HeadsetStep::Packet(packet) => {
                    self.exchange(&packet);
                }
                HeadsetStep::DelayMs(delay) => sleep(Duration::from_millis(u64::from(delay))),
            }
        }
    }

    fn read_lighting(&mut self, context: &Context) {
        let headset = self.headset;
        if let Some((mode_key, color_key)) = headset.lighting_config_keys() {
            let mode = context.store.int(mode_key).unwrap_or(1);
            let color = context.store.int(color_key).unwrap_or(0xff0000);
            if let Some(light) = headset.lighting_from_config(self.light, mode, rgb(color)) {
                self.light = light;
            }
            return;
        }
        let status = headset
            .lighting_status_request()
            .and_then(|packet| self.exchange(&packet));
        let config = headset
            .lighting_config_request()
            .and_then(|packet| self.exchange(&packet));
        if let Some(light) =
            headset.read_lighting(self.light.effect, status.as_deref(), config.as_deref())
        {
            self.light = light;
        }
    }

    fn read_audio(&mut self, context: &Context) {
        let headset = self.headset;
        for request in headset.audio_read_requests() {
            let Some(response) = self.exchange(&request) else {
                continue;
            };
            if request[1..3] == [0x41, 0x20] {
                if let Some(noise) = headset.parse_noise_reduction(&response) {
                    self.noise = (noise.enabled, noise.level);
                }
                continue;
            }
            match headset.parse_audio_response(&request, &response) {
                Some(AudioResponse::Equalizer { enabled, gains }) => {
                    (self.equalizer, self.gains) = (enabled, gains);
                }
                Some(AudioResponse::SidetoneEnabled(enabled)) => self.sidetone.0 = enabled,
                Some(AudioResponse::SidetoneLevel(level)) => self.sidetone.1 = level,
                Some(AudioResponse::VoicePrompt(value)) => self.voice_prompt = value,
                None => {}
            }
        }
        if let Some(key) = headset.noise_reduction_config_key() {
            let stored = context.store.int(key).unwrap_or(-1);
            if let Some(noise) = headset.noise_reduction_from_config(stored, self.noise.1) {
                self.noise = (noise.enabled, noise.level);
            }
        }
        if let Some(key) = headset.microphone_type_config_key() {
            let stored = context.store.int(key).unwrap_or(-1);
            self.microphone = headset.microphone_type_from_config(stored).unwrap_or(0);
        }
    }

    fn modes(&self) -> Vec<HeadsetLightingMode> {
        let supported = self.headset.supported_lighting_modes().iter().copied();
        std::iter::once(HeadsetLightingMode::Off)
            .chain(supported)
            .collect()
    }

    /// `MusicKey`。
    fn music_key(&self) -> String {
        format!("headset_music_{}", self.type_name())
    }

    /// `StartMusic`。
    fn start_music(&mut self, context: &Context) {
        if self.music.is_some() {
            return;
        }
        let decay = f64::from(context.store.int("audio_decay").unwrap_or(70)) / 100.;
        if self.headset.model == HeadsetModel::DeltaS {
            self.send(Some(delta_s_enter_music_packets(self.headset.report_id)));
        }
        context.store.set_int(&self.music_key(), 1);
        self.music = Some(AudioLevels::new(decay, 1.3));
    }

    /// `StopMusic`。
    fn stop_music(&mut self, context: &Context) {
        if self.music.take().is_none() {
            return;
        }
        context.store.set_int(&self.music_key(), 0);
        if self.headset.model == HeadsetModel::DeltaS {
            self.send(Some(delta_s_exit_music_packets(self.headset.report_id)));
        }
    }

    /// `SetLighting`。
    fn set_light(
        &mut self,
        mode: HeadsetLightingMode,
        brightness: u8,
        color: Rgb,
        context: &Context,
    ) {
        let headset = self.headset;
        if !headset.capabilities().rgb {
            return;
        }
        let delta = headset.model == HeadsetModel::DeltaS;
        let music = mode == HeadsetLightingMode::Music;
        if !music {
            self.stop_music(context);
        }
        // 随音乐变化时不保存灯效，只记 `MusicKey`。
        let keys = headset.lighting_config_keys().filter(|_| !music);
        if mode == HeadsetLightingMode::Off {
            if delta {
                self.run(delta_s_lighting_off_plan(headset.report_id));
            } else {
                self.send(headset.lighting_off_plan());
            }
        } else {
            if self.light.mode == HeadsetLightingMode::Off
                && let Some(packet) = headset.lighting_toggle_packet(true)
            {
                self.exchange(&packet);
            }
            if music {
                self.start_music(context);
            } else if delta {
                self.run(delta_s_lighting_plan(headset.report_id, mode, color));
            } else {
                self.send(headset.lighting_apply_plan(mode, brightness, color));
            }
            if let Some((_, key)) = keys {
                let argb = super::argb(number(color)) as i32;
                context.store.set_int(key, argb);
            }
            self.light.effect = HeadsetLighting {
                mode: if music { self.light.effect.mode } else { mode },
                brightness,
                color,
            };
        }
        if let Some((key, _)) = keys {
            context.store.set_int(key, mode as i32);
        }
        self.light.mode = mode;
    }

    /// 源码的类名，用在设置的键里。
    fn type_name(&self) -> &'static str {
        match self.headset.model {
            HeadsetModel::CetraRgb => "CetraRgb",
            HeadsetModel::CetraSpeedNova => "CetraSpeedNova",
            HeadsetModel::Clavis => "Clavis",
            HeadsetModel::DeltaS => "DeltaS",
            HeadsetModel::DeltaIi => "DeltaII",
            HeadsetModel::DeltaIiKjp => "DeltaIIKjp",
            HeadsetModel::Pelta => "Pelta",
            HeadsetModel::StrixGo24 => "StrixGo24",
        }
    }

    fn preset_key(&self, slot: usize) -> String {
        format!("headset_eq{slot}_{}", self.type_name())
    }

    /// 内置预设在前，后面三个是自定义的。
    fn presets(&self, context: &Context) -> Vec<(String, Vec<u8>)> {
        let mut presets: Vec<_> = self
            .headset
            .equalizer_presets()
            .iter()
            .map(|preset| (preset.name.to_owned(), preset.gains.to_vec()))
            .collect();
        for slot in 1..=CUSTOM_PRESETS {
            let gains = match context.store.text(&self.preset_key(slot)) {
                Some(text) => self.headset.parse_custom_preset(&text),
                None => self.headset.custom_preset_default().to_vec(),
            };
            presets.push((format!("{{Custom}} {slot}"), gains));
        }
        presets
    }

    fn find_preset(&self, context: &Context) -> Option<usize> {
        self.presets(context)
            .iter()
            .position(|(_, gains)| *gains == self.gains)
    }

    fn change_band(&mut self, band: usize, value: u8, context: &Context) {
        if band >= self.gains.len() {
            return;
        }
        if !self.equalizer {
            self.send(self.headset.equalizer_packets(true, None));
            self.equalizer = true;
        }
        // `equalizer_packets` 总会先发一次开关，这里只写这个频段。
        let packet = [self.headset.report_id, 0x41, 0x06, 0, 0, band as u8, value];
        self.exchange(&packet);
        self.gains[band] = value;
        let built_in = self.headset.equalizer_presets().len();
        match self.preset {
            Some(index) if index >= built_in => {
                let text = self.gains.map(|gain| gain.to_string()).join(",");
                let key = self.preset_key(index - built_in + 1);
                context.store.set_text(&key, &text);
            }
            _ => self.preset = self.find_preset(context),
        }
    }

    fn set_noise(&mut self, enabled: bool, level: u8, context: &Context) {
        self.send(self.headset.noise_reduction_packets(enabled, level));
        let value = self
            .headset
            .noise_reduction_config_value(enabled, i32::from(level));
        if let (Some(key), Some(value)) = (self.headset.noise_reduction_config_key(), value) {
            context.store.set_int(key, value);
        }
        self.noise = (enabled, level);
    }

    fn set_anc_level(&mut self, adaptive: bool, level: u8) {
        // 与模式一起规划，这里只要后面的两个报文。
        let packets = self.headset.anc_packets(1, adaptive, Some(level));
        self.send(packets.map(|packets| packets[1..].to_vec()));
        (self.adaptive, self.anc_level) = (adaptive, i32::from(level));
    }

    fn set_energy(&mut self, low: u8, timer: u8) {
        let packet = self
            .headset
            .energy_settings_packet_with_prompt(low, timer, self.low_prompt);
        self.send(packet.map(|packet| vec![packet]));
        (self.low_warning, self.sleep_timer) = (low, timer);
    }

    fn audio_rows(&self, rows: &mut Vec<Row>, context: &Context) {
        let has = self.headset.capabilities();
        if !(has.equalizer
            || has.sidetone
            || has.noise_reduction
            || has.voice_prompt
            || has.microphone_type)
        {
            return;
        }
        rows.push(Row::section("{Audio}"));
        if has.equalizer {
            rows.push(Row::check("equalizer", "{Equalizer}", self.equalizer));
            let names = self.presets(context).into_iter().map(|(name, _)| name);
            rows.push(Row::combo("preset", "", self.preset, names.collect()));
            let range = (0, i32::from(self.headset.max_equalizer_gain()), 1);
            for (index, name) in BANDS.iter().enumerate() {
                let gain = i32::from(self.gains[index]);
                rows.push(Row::slider(&format!("band-{index}"), name, gain, range, ""));
            }
        }
        if has.sidetone {
            rows.push(Row::check("sidetone", "{Sidetone}", self.sidetone.0));
            let range = (0, i32::from(self.headset.max_sidetone()), 1);
            let level = i32::from(self.sidetone.1);
            rows.push(Row::slider("sidetone-level", "", level, range, ""));
        }
        let levels = ["{Low}", "{Medium}", "{High}"].map(str::to_owned).to_vec();
        if has.noise_reduction {
            rows.push(Row::check("noise", "{Noise Reduction}", self.noise.0));
            if has.noise_reduction_level {
                let level = Some(usize::from(self.noise.1));
                rows.push(Row::combo("noise-level", "", level, levels));
            }
        }
        if has.microphone_type {
            let names = ["{Boom}", "{Inline}", "{External}"].map(str::to_owned);
            let index = usize::try_from(self.microphone).ok();
            rows.push(Row::combo(
                "microphone",
                "{Microphone}",
                index,
                names.to_vec(),
            ));
        }
        if has.voice_prompt {
            let names = ["English", "Chinese", "{Prompt Sound}"].map(str::to_owned);
            let index = VOICE_PROMPTS.iter().position(|v| *v == self.voice_prompt);
            rows.push(Row::combo(
                "voice-prompt",
                "{Voice Prompt Language}",
                index,
                names.to_vec(),
            ));
        }
    }
}

impl Device for HeadsetDevice {
    fn tile(&self) -> Tile {
        Tile {
            name: self.headset.display_name().to_owned(),
            kind: Kind::Headset,
            ready: self.ready,
            battery: self
                .headset
                .capabilities()
                .battery
                .then_some((self.battery, self.charging)),
        }
    }

    fn page(&self, context: &Context) -> Page {
        let headset = self.headset;
        let has = headset.capabilities();
        let mut rows = Vec::new();
        if has.rgb {
            let modes = self.modes();
            let names = modes.iter().map(|mode| mode_name(*mode).to_owned());
            let index = modes.iter().position(|mode| *mode == self.light.mode);
            rows.push(Row::section("{Lighting}"));
            let sync = context.store.is("headset_aura_sync");
            rows.push(Row::check("aura-sync", "{Sync with laptop}", sync));
            rows.push(Row::combo(
                "light-mode",
                "{Lighting Mode}",
                Some(index.unwrap_or(0)),
                names.collect(),
            ));
            if has.brightness {
                let brightness = i32::from(self.light.effect.brightness);
                rows.push(Row::slider(
                    "light-brightness",
                    "{Brightness}",
                    brightness,
                    (0, 100, 1),
                    "",
                ));
            }
            if matches!(
                self.light.mode,
                HeadsetLightingMode::Static
                    | HeadsetLightingMode::Breathing
                    | HeadsetLightingMode::Strobing
            ) {
                let color = number(self.light.effect.color);
                rows.push(Row::color("light-color", "{Color}", color));
            }
        }
        self.audio_rows(&mut rows, context);
        if has.anc {
            let index = |value: i32| usize::try_from(value).ok();
            let modes = ["{Off}", "{On}", "{Ambient}"].map(str::to_owned).to_vec();
            let levels = ["{Auto}", "{Low}", "{Medium}", "{High}"].map(str::to_owned);
            let on = self.anc == 1;
            rows.push(Row::section("ANC"));
            rows.push(Row::combo("anc", "ANC", index(self.anc), modes));
            rows.push(Row::check("anc-adaptive", "{Adaptive ANC}", self.adaptive).enabled(on));
            rows.push(
                Row::combo("anc-level", "", index(self.anc_level), levels.to_vec()).enabled(on),
            );
        }
        if has.dirac {
            rows.push(Row::check("dirac", "Dirac", self.dirac));
        }
        if headset.has_power_settings() {
            rows.push(Row::section("{Power}"));
            let timers = headset.sleep_timers();
            let names = timers.iter().map(|minutes| match minutes {
                0 => String::from("{Never}"),
                _ => format!("{minutes} {{Minutes}}"),
            });
            let index = timers.iter().position(|timer| *timer == self.sleep_timer);
            rows.push(Row::combo(
                "power-off",
                "{Auto Power Off After}",
                Some(index.unwrap_or(0)),
                names.collect(),
            ));
            if headset.has_low_battery_warning() {
                rows.push(Row::slider(
                    "low-battery",
                    "{Low Battery Warning at}",
                    i32::from(self.low_warning).min(50),
                    (0, 50, 10),
                    "%",
                ));
            }
        }
        if headset.has_reset() {
            rows.push(Row::action("reset", &["{Reset}"]));
        }
        Page {
            title: headset.display_name().to_owned(),
            battery: self.tile().battery,
            battery_text: self.battery_text.clone(),
            rows,
            ..Page::default()
        }
    }

    fn synchronize(&mut self, context: &Context) {
        if self.headset.capabilities().battery {
            self.read_battery(context);
        } else {
            self.ready = !self.gone;
        }
        if !self.ready {
            return;
        }
        self.read_lighting(context);
        if context.store.is(&self.music_key()) {
            self.light.mode = HeadsetLightingMode::Music;
            self.start_music(context);
        }
        self.read_audio(context);
        self.preset = self.find_preset(context);
    }

    fn read_battery(&mut self, _: &Context) {
        let headset = self.headset;
        if !headset.capabilities().battery {
            return;
        }
        (self.battery, self.charging, self.ready) = (-1, false, false);
        if let Some(request) = headset.strix_battery_request() {
            let state = self
                .exchange(&request)
                .and_then(|response| headset.parse_strix_battery(&response));
            if let Some(state) = state {
                (self.battery, self.charging, self.ready) = (state.battery, state.charging, true);
                self.sleep_timer = state.sleep_timer_minutes as u8;
            }
            return;
        }
        let response = headset
            .battery_request()
            .and_then(|packet| self.exchange(&packet))
            .filter(|response| response[6] <= 100);
        let Some(response) = response else {
            return;
        };
        self.ready = true;
        // 充电状态没有回应时当作没有充电。
        let charging = headset
            .charging_request()
            .and_then(|packet| self.exchange(&packet))
            .unwrap_or_else(|| vec![0; response.len()]);
        if let Some(state) = headset.parse_cetra_speed_nova_battery(&response) {
            self.battery = i32::from(state.left.min(state.right));
            self.charging = charging[5] & 3 != 0;
            self.battery_text = format!(
                "L {}%  R {}%  Case {}%",
                state.left, state.right, state.case
            );
        } else if let Some(state) = headset.parse_battery(&response, &charging) {
            (self.battery, self.charging) = (i32::from(state.battery), state.charging);
            self.sleep_timer = state.sleep_timer;
            self.low_warning = state.low_battery_warning;
            self.low_prompt = state.low_battery_prompt;
        }
    }

    fn opened(&mut self, context: &Context) {
        self.synchronize(context);
    }

    fn set(&mut self, id: &str, value: i32, context: &Context) {
        let on = value == 1;
        let index = usize::try_from(value).unwrap_or(0);
        let level = value.clamp(0, 255) as u8;
        let light = self.light.effect;
        if let Some(band) = id.strip_prefix("band-").and_then(|band| band.parse().ok()) {
            return self.change_band(band, level, context);
        }
        match id {
            "aura-sync" => {
                context.store.set_int("headset_aura_sync", value);
                if on {
                    self.sync_aura(context);
                }
            }
            "light-mode" => {
                if let Some(mode) = self.modes().get(index).copied()
                    && mode != self.light.mode
                {
                    self.set_light(mode, light.brightness, light.color, context);
                }
            }
            "light-brightness" if self.light.mode != HeadsetLightingMode::Off => {
                self.set_light(self.light.mode, level, light.color, context);
            }
            "light-color" => {
                self.set_light(self.light.mode, light.brightness, rgb(value), context);
            }
            "equalizer" => {
                let packet = vec![self.headset.report_id, 0x41, 0x03, 0, 0, u8::from(on)];
                self.exchange(&packet);
                self.equalizer = on;
            }
            "preset" => {
                let gains = self.presets(context).into_iter().nth(index);
                if let Some(gains) = gains.and_then(|(_, gains)| <[u8; 10]>::try_from(gains).ok()) {
                    let steps = self.headset.equalizer_gain_plan(&gains);
                    self.run(steps.unwrap_or_default());
                    (self.equalizer, self.gains) = (true, gains);
                    self.preset = Some(index);
                }
            }
            "sidetone" | "sidetone-level" => {
                self.sidetone = if id == "sidetone" {
                    (on, self.sidetone.1)
                } else {
                    (self.sidetone.0, level)
                };
                let (enabled, level) = self.sidetone;
                self.send(self.headset.sidetone_packets(enabled, level));
            }
            "noise" => self.set_noise(on, self.noise.1, context),
            "noise-level" => self.set_noise(self.noise.0, level, context),
            "microphone" => {
                self.send(self.headset.microphone_type_packets(level));
                if let Some(key) = self.headset.microphone_type_config_key() {
                    context.store.set_int(key, value);
                }
                self.microphone = value;
            }
            "voice-prompt" => {
                let Some(prompt) = VOICE_PROMPTS.get(index).copied() else {
                    return;
                };
                let packet = self.headset.voice_prompt_packet(prompt);
                self.send(packet.map(|packet| vec![packet]));
                self.voice_prompt = prompt;
            }
            "anc" => {
                let saved = u8::try_from(self.anc_level).ok();
                self.send(self.headset.anc_packets(level, self.adaptive, saved));
                self.anc = value;
            }
            "anc-adaptive" => self.set_anc_level(on, self.anc_level.max(0) as u8),
            "anc-level" => self.set_anc_level(self.adaptive, level),
            "dirac" => {
                let packet = self.headset.dirac_packet(on);
                self.send(packet.map(|packet| vec![packet]));
                self.dirac = on;
            }
            "power-off" => {
                if let Some(timer) = self.headset.sleep_timers().get(index).copied() {
                    self.set_energy(self.low_warning, timer);
                }
            }
            "low-battery" => self.set_energy(level, self.sleep_timer),
            "reset" => {
                let packet = self.headset.reset_packet();
                self.exchange(&packet);
                self.synchronize(context);
            }
            _ => {}
        }
    }

    fn sync_aura(&mut self, context: &Context) {
        if !self.ready {
            return;
        }
        let mode = match context.aura.mode {
            1 => HeadsetLightingMode::Breathing,
            2 => HeadsetLightingMode::ColorCycle,
            3 => HeadsetLightingMode::Rainbow,
            10 => HeadsetLightingMode::Strobing,
            _ => HeadsetLightingMode::Static,
        };
        let mode = if self.headset.supported_lighting_modes().contains(&mode) {
            mode
        } else {
            HeadsetLightingMode::Static
        };
        let brightness = self.light.effect.brightness;
        self.set_light(mode, brightness, rgb(context.aura.color), context);
    }

    fn listens(&self) -> bool {
        self.music.is_some()
    }

    /// `OnAudioSpectrum`、`WriteMusicColor`：不等回应，写不进去也不当作断开。
    fn hear(&mut self, magnitudes: &[f64]) {
        let (true, Some(levels)) = (self.ready, &mut self.music) else {
            return;
        };
        if !levels.update(audio::now_ms(), magnitudes) {
            return;
        }
        let base = self.light.effect.color;
        let color = levels.dominant_color(asus_planner::color::Rgb::new(base.r, base.g, base.b));
        let color = Rgb {
            r: color.r,
            g: color.g,
            b: color.b,
        };
        let headset = self.headset;
        let packet = if headset.model == HeadsetModel::DeltaS {
            delta_s_music_packet(headset.report_id, color)
        } else {
            let brightness = self.light.effect.brightness;
            headset.lighting_packet(HeadsetLightingMode::Static, brightness, color)
        };
        let _ = self.port.write(&headset.padded_packet(&packet));
    }

    fn gone(&self) -> bool {
        self.gone
    }
}

#[cfg(test)]
mod tests {
    use super::super::fake::{FakePort, context, heads};
    use super::*;
    use std::sync::{Arc, Mutex};

    fn reply(packet: &[u8]) -> Option<Vec<u8>> {
        let mut answer = vec![0; packet.len()];
        answer[..5].copy_from_slice(&packet[..5]);
        match packet[1..3] {
            [0x12, 0x07] => answer[5..9].copy_from_slice(&[5, 77, 20, 1]),
            [0x12, 0x08] | [0x12, 0x13] | [0x12, 0x24] => answer[5] = 1,
            [0x12, 0x03] => answer[5..10].copy_from_slice(&[1, 100, 255, 0, 0]),
            [0x12, 0x21] => {
                answer[5] = 1;
                answer[6..16].fill(50);
            }
            [0x12, 0x19] => answer[5] = 10,
            _ => {}
        }
        Some(answer)
    }

    fn device(model: HeadsetModel) -> (HeadsetDevice, Arc<Mutex<Vec<Vec<u8>>>>) {
        let port = FakePort::new(reply);
        let written = port.written.clone();
        (
            HeadsetDevice::new(Headset::new(model), Box::new(port)),
            written,
        )
    }

    fn value(page: &Page, id: &str) -> Option<i32> {
        page.rows
            .iter()
            .find(|row| row.id == id)
            .map(|row| row.value)
    }

    #[test]
    fn everything_is_read_when_the_headset_connects() {
        let context = context();
        let (mut headset, written) = device(HeadsetModel::DeltaIi);
        headset.synchronize(&context);
        let sent: Vec<_> = heads(&written, 3).iter().map(|p| [p[1], p[2]]).collect();
        let order = [
            [0x12, 7],
            [0x12, 8],
            [0x12, 0x13],
            [0x12, 3],
            [0x12, 0x21],
            [0x12, 0x24],
            [0x12, 0x19],
            [0x41, 0x20],
            [0x12, 0x28],
        ];
        assert_eq!(sent, order);
        assert_eq!(headset.tile().battery, Some((77, true)));
        let page = headset.page(&context);
        assert_eq!(value(&page, "sidetone-level"), Some(10));
        assert_eq!(value(&page, "low-battery"), Some(20));
        assert_eq!(value(&page, "band-3"), Some(50));
    }

    #[test]
    fn a_band_turns_the_equalizer_on_and_is_kept_in_the_custom_preset() {
        let context = context();
        let (mut headset, written) = device(HeadsetModel::DeltaIi);
        let first_custom = headset.headset.equalizer_presets().len() as i32;
        headset.set("band-2", 60, &context);
        let sent = heads(&written, 7);
        assert_eq!(sent[0][1..6], [0x41, 3, 0, 0, 1]);
        assert_eq!(sent[1][1..], [0x41, 6, 0, 0, 2, 60]);
        headset.set("preset", first_custom, &context);
        headset.set("band-0", 90, &context);
        let saved = context.store.text("headset_eq1_DeltaII").unwrap();
        assert!(saved.starts_with("90,50,50"));
    }

    #[test]
    fn lighting_is_switched_on_before_an_effect() {
        let context = context();
        let (mut headset, written) = device(HeadsetModel::DeltaIi);
        headset.set("light-mode", 0, &context);
        assert_eq!(heads(&written, 6)[0][1..], [0x51, 0x10, 0, 0, 0]);
        headset.set("light-mode", 2, &context);
        let sent = heads(&written, 6);
        assert_eq!(sent[0][1..], [0x51, 0x10, 0, 0, 1]);
        assert_eq!(sent[1][1..], [0x51, 0x28, 0, 0, 2]);
    }

    #[test]
    fn models_that_cannot_be_read_remember_their_effect() {
        let context = context();
        let (mut headset, _) = device(HeadsetModel::CetraRgb);
        headset.set("light-color", 0x00ff00, &context);
        headset.set("light-mode", 2, &context);
        let (mut again, _) = device(HeadsetModel::CetraRgb);
        again.synchronize(&context);
        let page = again.page(&context);
        assert_eq!(value(&page, "light-mode"), Some(2));
        assert_eq!(value(&page, "light-color"), Some(0x00ff00));
    }

    #[test]
    fn music_streams_colours_until_another_effect_is_chosen() {
        let context = context();
        let (mut headset, written) = device(HeadsetModel::DeltaS);
        headset.synchronize(&context);
        let modes = headset.modes();
        let at = |mode| modes.iter().position(|item| *item == mode).unwrap() as i32;
        written.lock().unwrap().clear();
        headset.set("light-mode", at(HeadsetLightingMode::Music), &context);
        assert!(headset.listens() && context.store.is("headset_music_DeltaS"));
        // 灯效本身的设置不变。
        assert_eq!(context.store.int("headset_mode_DeltaS"), None);
        assert!(!heads(&written, 5).is_empty());
        headset.hear(&[0.01; 8]);
        assert_eq!(heads(&written, 5), [[0xcc, 0x60, 0x20, 0, 0]]);
        headset.set("light-mode", at(HeadsetLightingMode::Static), &context);
        assert!(!headset.listens() && !context.store.is("headset_music_DeltaS"));
        headset.hear(&[0.01; 8]);
        assert_eq!(context.store.int("headset_mode_DeltaS"), Some(1));
    }

    #[test]
    fn every_model_builds_a_window() {
        let context = context();
        for model in [
            HeadsetModel::CetraRgb,
            HeadsetModel::CetraSpeedNova,
            HeadsetModel::Clavis,
            HeadsetModel::DeltaS,
            HeadsetModel::DeltaIi,
            HeadsetModel::DeltaIiKjp,
            HeadsetModel::Pelta,
            HeadsetModel::StrixGo24,
        ] {
            let (mut headset, _) = device(model);
            headset.synchronize(&context);
            assert!(!headset.page(&context).title.is_empty());
        }
    }
}
