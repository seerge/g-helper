//! `app/USB/Aura.cs` 的 AuraMessage、DetectBacklightType、Init 和亮度协议。
//! 报文仅供规划，设备访问、动态灯光和 XGM 由本模块范围外处理。

use super::hid::{AURA_ID, AuraProbe, INPUT_ID, aura_probe};

use crate::color::{Rgb, dominant_color, mid_color, up_saturation};

pub type Color = [u8; 3];

pub const MESSAGE_SET: [u8; 5] = [AURA_ID, 0xb5, 0, 0, 0];
pub const MESSAGE_APPLY: [u8; 2] = [AURA_ID, 0xb4];
pub const DYNAMIC_INIT: [u8; 4] = [AURA_ID, 0xc0, 3, 1];
pub const PROART_INIT: &[&[u8]] = &[
    &[INPUT_ID, 5, 0x20, 0x31, 0, 8],
    &[INPUT_ID, 0xba, 0xc5, 0xc4],
    &[INPUT_ID, 0xd0, 0x8f, 1],
    &[INPUT_ID, 0xd0, 0x85, 0xff],
];

pub fn aura_message(mode: i32, color: Color, color2: Color, speed: i32, white: bool) -> [u8; 17] {
    let [r, g, b] = color;
    let [r2, g2, b2] = color2;
    let flag = if color == [0; 3] {
        0xff
    } else {
        u8::from(mode == 1)
    };
    [
        AURA_ID,
        0xb3,
        0,
        mode as u8,
        r,
        if white { 0 } else { g },
        if white { 0 } else { b },
        speed as u8,
        0,
        flag,
        r2,
        if white { 0 } else { g2 },
        if white { 0 } else { b2 },
        0,
        0,
        0,
        0,
    ]
}

pub fn weighted_color(left: Color, right: Color, weight: f32) -> Color {
    std::array::from_fn(|i| {
        (f32::from(left[i]) * (1.0 - weight) + f32::from(right[i]) * weight)
            .round_ties_even()
            .clamp(0., 255.) as u8
    })
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BacklightType {
    MultiZone,
    PerKey,
    SingleZone,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Detection {
    pub kind: BacklightType,
    pub raw_type: u8,
    pub old_strix: bool,
    pub logo: bool,
    pub lightbar: bool,
    pub rearglow: bool,
    pub rear_strip: bool,
    pub wheel: bool,
    pub iso: bool,
    pub white: bool,
}

pub fn detect(
    response: Option<&[u8]>,
    strix: bool,
    z13: bool,
    configured_white: bool,
) -> Option<Detection> {
    let response = response?.get(..18)?;
    let raw_type = response[9];
    let kind = match raw_type {
        2 => BacklightType::MultiZone,
        3 => BacklightType::PerKey,
        0 | 4 => BacklightType::SingleZone,
        _ => return None,
    };
    let old_strix = response[13] == 0 && strix;
    let feat1 = if old_strix { 3 } else { response[13] };
    let feat2 = response[14];
    Some(Detection {
        kind,
        raw_type,
        old_strix,
        logo: feat1 & 1 != 0 || z13,
        lightbar: feat1 & 3 != 0,
        rearglow: feat1 & 0x90 != 0,
        rear_strip: feat1 & 0x80 != 0,
        wheel: feat2 & 8 != 0,
        iso: response[12] == 2,
        white: configured_white || (raw_type != 0 && feat2 & 0x10 != 0),
    })
}

/// `SleepBrightness`：关屏时是否把键盘灯关掉。`keyboard_sleep` 没有存过为 None，
/// 源码的 `Is` 只认存过的 1。
pub fn sleep_turns_light_off(sleep_backlight: bool, keyboard_sleep: Option<bool>) -> bool {
    !sleep_backlight || keyboard_sleep != Some(true)
}

/// `GetModes`，按界面次序。`dynamic_only` 为 `IsDynamicLightingOnly`；`custom` 见 [`has_custom`]。
pub fn modes(
    kind: Option<BacklightType>,
    white: bool,
    ally: bool,
    dynamic_only: bool,
    custom: bool,
) -> Vec<i32> {
    if white {
        return vec![0, 1, 10];
    }
    if dynamic_only {
        return vec![0, 1, 3, 10];
    }
    let per_key = kind == Some(BacklightType::PerKey);
    let zones = per_key || kind == Some(BacklightType::MultiZone);
    let mut modes = vec![0, 1, 2];
    if zones {
        modes.push(3);
    }
    if per_key {
        modes.extend([4, 5, 6, 7, 8]);
    }
    modes.push(10);
    if per_key {
        modes.extend([11, 12]);
    }
    if ally {
        modes.push(23);
        return modes;
    }
    modes.extend([20, 21, 22, 23, 26, 27]);
    if zones {
        modes.extend([24, 25]);
    }
    if custom {
        modes.push(CUSTOM);
    }
    modes
}

/// `AuraMode.CUSTOM`：逐键颜色。
pub const CUSTOM: i32 = 28;

/// `GetModes` 列出 Custom 的条件：能直接写颜色的分区或逐键键盘，或者设了 `aura_layout`。
pub fn has_custom(kind: Option<BacklightType>, no_direct_rgb: bool, layout: bool) -> bool {
    let strix = matches!(kind, Some(BacklightType::MultiZone | BacklightType::PerKey));
    (strix && !no_direct_rgb) || layout
}

/// `KeyTargets`：`aura_keys` 里有多少个颜色。`lamps` 是 Lamp Array 的灯数，没有时为 None。
pub fn key_targets(lamps: Option<usize>, layout: bool, four_zone: bool) -> usize {
    match lamps {
        Some(count) if !layout => count,
        _ if four_zone => 8,
        _ => 178,
    }
}

/// `AppConfig.GetColors`：逗号分隔的十六进制 ARGB；缺的和写错的用 `fill`。
pub fn parse_colors(text: &str, count: usize, fill: Color) -> Vec<Color> {
    let mut colors = vec![fill; count];
    for (slot, value) in colors.iter_mut().zip(text.split(',')) {
        if let Ok(argb) = u32::from_str_radix(value.trim(), 16) {
            let [_, r, g, b] = argb.to_be_bytes();
            *slot = [r, g, b];
        }
    }
    colors
}

/// `AppConfig.Set(string, Color[])`。
pub fn format_colors(colors: &[Color]) -> String {
    let colors: Vec<String> = colors
        .iter()
        .map(|[r, g, b]| format!("ff{r:02x}{g:02x}{b:02x}"))
        .collect();
    colors.join(",")
}

/// `ApplyAura` 中只有 Windows 动态光效的机型：效果，带不带两种颜色，以及速度。
pub fn dynamic_effect(mode: i32, speed: i32) -> (DynamicEffect, [bool; 2], Option<i32>) {
    match mode {
        1 => (DynamicEffect::Wave, [true, true], Some(speed * 5)),
        2 | 3 => (DynamicEffect::Rainbow, [false, false], Some(speed * 5)),
        10 => (DynamicEffect::Breathing, [true, false], Some(10)),
        _ => (DynamicEffect::Solid, [true, false], None),
    }
}

/// `HasSecondColor`。
pub fn has_second_color(mode: i32, acpi: bool) -> bool {
    matches!(mode, 1 | 24) && !acpi
}

/// `HasRandomColor`：黑色表示随机。
pub fn has_random_color(mode: i32) -> bool {
    matches!(mode, 4 | 6 | 7 | 8)
}

const BLUE: Color = [0, 0, 0xff];
const GREEN: Color = [0, 0x80, 0];
const YELLOW: Color = [0xff, 0xff, 0];
const RED: Color = [0xff, 0, 0];
const LIME: Color = [0, 0xff, 0];

/// `ApplyZoneTest`。
pub const ZONE_TEST: [Color; 8] = [
    RED,
    [0xff, 0x80, 0],
    YELLOW,
    LIME,
    [0, 0xff, 0xff],
    BLUE,
    [0xff, 0, 0xff],
    [0xff; 3],
];

/// 在相邻两档之间按比例取色；低于第一档时用第一档。
fn scale(value: f32, stops: &[(f32, Color)]) -> Color {
    for pair in stops.windows(2) {
        let [(low, from), (high, to)] = [pair[0], pair[1]];
        if value < high {
            let weight = ((value - low) / (high - low)).max(0.);
            return weighted_color(from, to, weight);
        }
    }
    stops.last().map_or([0; 3], |stop| stop.1)
}

/// `ApplyHeatmap` 的默认温度和颜色。
pub const HEAT_STOPS: [(f32, Color); 4] = [(20., BLUE), (40., GREEN), (65., YELLOW), (90., RED)];

/// `ApplyHeatmap`：CPU 温度。
pub fn heatmap_color(celsius: f32, stops: &[(f32, Color); 4]) -> Color {
    scale(celsius, stops)
}

/// `ColorTranslator.FromHtml` 中 `#RRGGBB` 的写法。
pub fn html_color(text: &str) -> Option<Color> {
    let digits = text.trim().strip_prefix('#')?;
    if digits.len() != 6 {
        return None;
    }
    let [_, r, g, b] = u32::from_str_radix(digits, 16).ok()?.to_be_bytes();
    Some([r, g, b])
}

/// `ApplyBattery`：电量百分比。
pub fn battery_color(percent: f32) -> Color {
    scale(percent, &[(20., RED), (60., YELLOW), (100., LIME)])
}

/// `ApplyGPUColor`：0 Standard、1 Eco、2 Ultimate。
pub fn gpu_mode_color(gpu_mode: i32) -> Color {
    match gpu_mode {
        2 => RED,
        1 => GREEN,
        _ => YELLOW,
    }
}

/// `ApplyAmbient`：`pixels` 是缩成 4 × 2 的屏幕下部，第一行给键盘，第二行给灯带。
/// 没有分区的键盘只用第一个颜色。
pub fn ambient_zones(pixels: &[[Rgb; 4]; 2], strix: bool, level: i32) -> [Rgb; 8] {
    const INCREASE: f64 = 0.2;
    let mut zones = [Rgb::new(0, 0, 0); 8];
    if !strix {
        if let Some(color) = dominant_color(pixels.as_flattened()) {
            zones[0] = up_saturation(color, 0.3);
        }
        return zones;
    }
    let [top, bottom] = pixels;
    for (zone, pixel) in zones.iter_mut().zip(top) {
        let Rgb { r, g, b } = up_saturation(*pixel, INCREASE);
        let [r, g, b] = color_dim([r, g, b], level, 1.);
        *zone = Rgb::new(r, g, b);
    }
    zones[4] = up_saturation(bottom[1], INCREASE);
    zones[5] = up_saturation(mid_color(bottom[0], bottom[1]), INCREASE);
    zones[6] = up_saturation(mid_color(bottom[2], bottom[3]), INCREASE);
    zones[7] = up_saturation(bottom[3], INCREASE);
    zones
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum InitStep {
    Probe(AuraProbe),
    Output(&'static [u8]),
    Input(&'static [u8]),
    InitFnLock,
}

pub fn init(
    acpi: bool,
    detected: bool,
    feature_length: usize,
    z13: bool,
    skip_aura: bool,
    proart: bool,
) -> Vec<InitStep> {
    let mut steps = Vec::new();
    if !acpi {
        steps.push(InitStep::Probe(aura_probe(!detected, feature_length)));
    }
    if z13 && !skip_aura {
        steps.push(InitStep::Output(&DYNAMIC_INIT));
    }
    if proart {
        steps.extend(PROART_INIT.iter().map(|data| InitStep::Input(data)));
    }
    steps.push(InitStep::InitFnLock);
    steps
}

pub fn speed_byte(speed: i32, sync: bool, mode: i32) -> u8 {
    if sync && matches!(mode, 1 | 2) {
        return 0xe1;
    }
    match speed {
        1 => 0xeb,
        2 => 0xf5,
        _ => 0xe1,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BrightnessStep {
    Acpi(i32),
    Input([u8; 5]),
    Aura([u8; 5]),
    ApplyAura,
}

pub fn direct_brightness(brightness: i32, acpi: bool, ally: bool) -> Vec<BrightnessStep> {
    let mut steps = Vec::new();
    if acpi {
        steps.push(BrightnessStep::Acpi(brightness));
    }
    if ally {
        steps.push(BrightnessStep::Aura([
            AURA_ID,
            0xba,
            0xc5,
            0xc4,
            brightness as u8,
        ]));
    } else {
        steps.push(BrightnessStep::Input([
            INPUT_ID,
            0xba,
            0xc5,
            0xc4,
            brightness as u8,
        ]));
    }
    steps
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BrightnessState {
    pub on: bool,
    pub init_direct: bool,
}

impl BrightnessState {
    pub fn apply(
        &mut self,
        brightness: i32,
        acpi: bool,
        ally: bool,
        mode: i32,
    ) -> Vec<BrightnessStep> {
        if brightness == 0 {
            self.on = false;
        }
        let mut steps = direct_brightness(brightness, acpi, ally);
        if ally {
            steps.push(BrightnessStep::ApplyAura);
        }
        if brightness > 0 {
            self.init_direct |= !self.on;
            self.on = true;
            if matches!(mode, 24 | 28) {
                steps.push(BrightnessStep::ApplyAura);
            }
        }
        steps
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DynamicEffect {
    Solid,
    Wave,
    Rainbow,
    Breathing,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AuraApplyInput {
    pub mode: i32,
    pub lamp_probing: bool,
    pub dynamic_only: bool,
    pub backlight: bool,
    pub is_ally: bool,
    pub is_acpi: bool,
    pub aura_sync: bool,
    pub refresh_ms: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AuraApplyStep {
    StopTimer,
    StopAudio,
    SetLampMode(i32),
    ReturnWhileLampProbing,
    StartAudio,
    ApplyHeatmap,
    ApplyBattery,
    ApplyAmbient,
    ApplyGradient,
    ApplyZoneTest,
    ApplyCustomKeys,
    ApplyGpuColor,
    StartTimer(u32),
    SetDynamicEffect(DynamicEffect),
    SyncMice,
    SyncKeyboards,
    SyncHeadsets,
    WriteAura,
    XgmLight,
    AcpiRgb,
    ApplyRearLight,
}

/// Preserve `Aura.ApplyAura`'s mode dispatch and side-effect order. Packet
/// generation and device calls remain with their platform adapters.
pub fn aura_apply_plan(input: AuraApplyInput) -> Vec<AuraApplyStep> {
    let mut steps = vec![AuraApplyStep::StopTimer];
    if !matches!(input.mode, 26 | 27) {
        steps.push(AuraApplyStep::StopAudio);
    }
    steps.push(AuraApplyStep::SetLampMode(input.mode));
    if input.lamp_probing {
        steps.push(AuraApplyStep::ReturnWhileLampProbing);
        return steps;
    }
    match input.mode {
        26 | 27 => {
            steps.push(AuraApplyStep::StartAudio);
        }
        20 => {
            steps.extend([
                AuraApplyStep::ApplyHeatmap,
                AuraApplyStep::StartTimer(2_000),
            ]);
        }
        23 => {
            steps.extend([
                AuraApplyStep::ApplyBattery,
                AuraApplyStep::StartTimer(30_000),
            ]);
        }
        22 => {
            steps.extend([
                AuraApplyStep::ApplyAmbient,
                AuraApplyStep::StartTimer(input.refresh_ms),
            ]);
        }
        24 => steps.push(AuraApplyStep::ApplyGradient),
        25 => steps.push(AuraApplyStep::ApplyZoneTest),
        28 => steps.push(AuraApplyStep::ApplyCustomKeys),
        21 => steps.push(AuraApplyStep::ApplyGpuColor),
        _ if input.dynamic_only => {
            let (effect, ..) = dynamic_effect(input.mode, 0);
            steps.push(AuraApplyStep::SetDynamicEffect(effect));
        }
        _ => {
            steps.extend([
                AuraApplyStep::SyncMice,
                AuraApplyStep::SyncKeyboards,
                AuraApplyStep::SyncHeadsets,
                AuraApplyStep::WriteAura,
                AuraApplyStep::XgmLight,
            ]);
            if input.is_acpi {
                steps.push(AuraApplyStep::AcpiRgb);
            }
            steps.push(AuraApplyStep::ApplyRearLight);
        }
    }
    let _ = input.aura_sync;
    steps
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sleep_light_stays_only_on_known_models_with_a_saved_choice() {
        assert!(!sleep_turns_light_off(true, Some(true)));
        assert!(sleep_turns_light_off(true, Some(false)));
        assert!(sleep_turns_light_off(true, None));
        assert!(sleep_turns_light_off(false, Some(true)));
    }

    fn apply_input(mode: i32) -> AuraApplyInput {
        AuraApplyInput {
            mode,
            lamp_probing: false,
            dynamic_only: false,
            backlight: true,
            is_ally: false,
            is_acpi: true,
            aura_sync: false,
            refresh_ms: 300,
        }
    }

    #[test]
    fn aura_apply_plan_preserves_special_mode_dispatch_and_intervals() {
        assert_eq!(
            aura_apply_plan(apply_input(26)),
            [
                AuraApplyStep::StopTimer,
                AuraApplyStep::SetLampMode(26),
                AuraApplyStep::StartAudio,
            ]
        );
        // The source sets the lamp mode before the audio branch. Keep this
        // assertion explicit because it protects the early-return ordering.
        assert_eq!(
            aura_apply_plan(apply_input(23)),
            [
                AuraApplyStep::StopTimer,
                AuraApplyStep::StopAudio,
                AuraApplyStep::SetLampMode(23),
                AuraApplyStep::ApplyBattery,
                AuraApplyStep::StartTimer(30_000),
            ]
        );
        assert_eq!(
            aura_apply_plan(apply_input(22)),
            [
                AuraApplyStep::StopTimer,
                AuraApplyStep::StopAudio,
                AuraApplyStep::SetLampMode(22),
                AuraApplyStep::ApplyAmbient,
                AuraApplyStep::StartTimer(300),
            ]
        );
    }

    #[test]
    fn aura_apply_plan_handles_lamp_probe_and_dynamic_effects() {
        let mut input = apply_input(0);
        input.lamp_probing = true;
        assert_eq!(
            aura_apply_plan(input),
            [
                AuraApplyStep::StopTimer,
                AuraApplyStep::StopAudio,
                AuraApplyStep::SetLampMode(0),
                AuraApplyStep::ReturnWhileLampProbing,
            ]
        );
        input.lamp_probing = false;
        input.dynamic_only = true;
        input.mode = 2;
        assert_eq!(
            aura_apply_plan(input),
            [
                AuraApplyStep::StopTimer,
                AuraApplyStep::StopAudio,
                AuraApplyStep::SetLampMode(2),
                AuraApplyStep::SetDynamicEffect(DynamicEffect::Rainbow),
            ]
        );
    }

    #[test]
    fn aura_apply_plan_keeps_peripheral_sync_before_writes() {
        let plan = aura_apply_plan(apply_input(0));
        assert_eq!(
            &plan[3..],
            &[
                AuraApplyStep::SyncMice,
                AuraApplyStep::SyncKeyboards,
                AuraApplyStep::SyncHeadsets,
                AuraApplyStep::WriteAura,
                AuraApplyStep::XgmLight,
                AuraApplyStep::AcpiRgb,
                AuraApplyStep::ApplyRearLight,
            ]
        );
    }

    #[test]
    fn aura_message_bytes_and_color_flags() {
        assert_eq!(
            aura_message(1, [0; 3], [1, 2, 3], 0xeb, false),
            [0x5d, 0xb3, 0, 1, 0, 0, 0, 0xeb, 0, 255, 1, 2, 3, 0, 0, 0, 0]
        );
        assert_eq!(
            aura_message(1, [0, 2, 3], [4, 5, 6], 0x1f5, true),
            [0x5d, 0xb3, 0, 1, 0, 0, 0, 0xf5, 0, 1, 4, 0, 0, 0, 0, 0, 0]
        );
        assert_eq!(speed_byte(2, true, 2), 0xe1);
        assert_eq!(speed_byte(2, true, 3), 0xf5);
    }

    #[test]
    fn detect_legacy_zero_type_and_probe_order() {
        let mut data = [0; 18];
        data[12] = 2;
        data[14] = 0x18;
        assert_eq!(
            detect(Some(&data), true, false, false),
            Some(Detection {
                kind: BacklightType::SingleZone,
                raw_type: 0,
                old_strix: true,
                logo: true,
                lightbar: true,
                rearglow: false,
                rear_strip: false,
                wheel: true,
                iso: true,
                white: false,
            })
        );
        data[9] = 5;
        assert_eq!(detect(Some(&data), true, false, false), None);
        assert_eq!(
            init(true, false, 64, true, true, true),
            [
                InitStep::Input(&[0x5a, 5, 32, 49, 0, 8]),
                InitStep::Input(&[0x5a, 186, 197, 196]),
                InitStep::Input(&[0x5a, 208, 143, 1]),
                InitStep::Input(&[0x5a, 208, 133, 255]),
                InitStep::InitFnLock,
            ]
        );
        assert!(
            matches!(&init(false, true, 64, true, false, false)[0], InitStep::Probe(probe) if probe.read_feature.is_none())
        );
    }

    #[test]
    fn brightness_orders_acpi_and_dual_ally_reapply() {
        let mut state = BrightnessState {
            on: false,
            init_direct: false,
        };
        assert_eq!(
            state.apply(3, true, true, 24),
            [
                BrightnessStep::Acpi(3),
                BrightnessStep::Aura([0x5d, 0xba, 0xc5, 0xc4, 3]),
                BrightnessStep::ApplyAura,
                BrightnessStep::ApplyAura
            ]
        );
        assert_eq!(
            state,
            BrightnessState {
                on: true,
                init_direct: true
            }
        );
        assert_eq!(
            state.apply(0, false, false, 28),
            [BrightnessStep::Input([0x5a, 0xba, 0xc5, 0xc4, 0])]
        );
        assert!(!state.on);
    }
}

mod maps;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct DirectLayout {
    pub four_zone: bool,
    pub flipped: bool,
    pub old_strix: bool,
    pub numpad: bool,
    pub rear_strip: bool,
    pub g835: bool,
}

#[derive(Clone, Copy, Debug)]
pub enum DirectColors<'a> {
    Zones(&'a [Color; 8]),
    Keys(&'a [Color; 178]),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DirectStep {
    Feature(Vec<u8>),
    DelayMs(u32),
    AcpiRgb(Color, u8),
    LampColor(Color),
}

fn zone_map(flipped: bool) -> [usize; 12] {
    if flipped {
        maps::FLIPPED_ZONE_MAP
    } else {
        maps::FOUR_ZONE_MAP
    }
}

pub fn direct_lightbar(
    colors: &[Color; 8],
    flipped: bool,
    lamp_available: bool,
) -> Option<[u8; 64]> {
    if lamp_available {
        return None;
    }
    let mut buffer = [0; 64];
    buffer[..5].copy_from_slice(&[AURA_ID, 0xbc, 0, 1, 4]);
    for (index, zone) in zone_map(flipped).into_iter().enumerate() {
        buffer[9 + index * 3..12 + index * 3].copy_from_slice(&colors[zone]);
    }
    Some(buffer)
}

/// The legacy 0xBC path reuses its packet buffer, including the unsent LED tail.
pub fn direct_legacy(
    layout: DirectLayout,
    colors: DirectColors<'_>,
    init: bool,
) -> Option<Vec<DirectStep>> {
    use DirectStep::{DelayMs, Feature};
    let mut steps = Vec::new();
    if init {
        steps.push(Feature(vec![
            AURA_ID,
            0xbc,
            u8::from(layout.four_zone && !layout.old_strix),
        ]));
        steps.push(DelayMs(50));
    }
    if layout.four_zone {
        let DirectColors::Zones(zones) = colors else {
            return None;
        };
        steps.push(Feature(
            direct_lightbar(zones, layout.flipped, false)?.to_vec(),
        ));
        steps.push(DelayMs(1));
        return Some(steps);
    }
    let mut led = [[0; 3]; 178];
    match colors {
        DirectColors::Keys(keys) => {
            led = *keys;
            led[168] = [0; 3];
            led[175] = [0; 3];
        }
        DirectColors::Zones(zones) => {
            let map = if layout.numpad {
                maps::NUMPAD_ZONE_MAP
            } else {
                maps::ZONE_MAP
            };
            for (id, zone) in maps::LED_MAP.into_iter().zip(map) {
                led[id] = zones[zone];
            }
        }
    }
    let mut buffer = [0; 64];
    buffer[..9].copy_from_slice(&[AURA_ID, 0xbc, 0, 1, 1, 1, 0, 16, 0]);
    for (index, chunk) in led[..167].chunks(16).enumerate() {
        buffer[6] = (index * 16) as u8;
        buffer[7] = chunk.len() as u8;
        buffer[9..9 + chunk.len() * 3].copy_from_slice(chunk.as_flattened());
        steps.push(Feature(buffer.to_vec()));
        steps.push(DelayMs(1));
    }
    if layout.g835 && matches!(colors, DirectColors::Keys(_)) {
        let mut panel = vec![AURA_ID, 0xbc, 2, 1, 0, 0, 0, 0, 0];
        for id in [176, 176, 174, 173, 173, 172, 171, 171, 170, 169, 169, 177] {
            panel.extend(led[id]);
        }
        steps.push(Feature(panel));
    }
    buffer[4..8].copy_from_slice(&[4, 0, 0, 0]);
    buffer[9..42].copy_from_slice(led[167..].as_flattened());
    steps.push(Feature(buffer.to_vec()));
    if layout.rear_strip {
        let palette = match colors {
            DirectColors::Zones(zones) => &zones[..4],
            DirectColors::Keys(keys) => &keys[..4],
        };
        buffer[4] = 5;
        for (start, count) in [(0, 16), (16, 16), (32, 7)] {
            buffer[6] = (start + 1) as u8;
            buffer[7] = count as u8;
            buffer[9..].fill(0);
            for index in 0..count {
                let f = (start + index) as f32 / 38. * 3.;
                let zone = (f as usize).min(2);
                let color = weighted_color(palette[zone], palette[zone + 1], f - zone as f32);
                buffer[9 + index * 3..12 + index * 3].copy_from_slice(&color);
            }
            steps.push(Feature(buffer.to_vec()));
            steps.push(DelayMs(1));
        }
    }
    Some(steps)
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct SolidContext {
    pub on: bool,
    pub acpi: bool,
    pub lamp_available: bool,
    pub no_direct_rgb: bool,
    pub strix: bool,
    pub white: bool,
    pub init: bool,
    pub layout: DirectLayout,
}

pub fn direct_solid(color: Color, context: SolidContext) -> Vec<DirectStep> {
    use DirectStep::{AcpiRgb, DelayMs, Feature, LampColor};
    if !context.on {
        return Vec::new();
    }
    if context.acpi {
        return vec![AcpiRgb(color, 0)];
    }
    if context.lamp_available {
        return vec![LampColor(color)];
    }
    if context.no_direct_rgb {
        return vec![
            Feature(aura_message(0, color, color, 0xeb, context.white).to_vec()),
            Feature(MESSAGE_SET.to_vec()),
        ];
    }
    if context.strix {
        return direct_legacy(
            context.layout,
            DirectColors::Zones(&[color; 8]),
            context.init,
        )
        .unwrap_or_default();
    }
    let mut steps = Vec::new();
    if context.init {
        steps.push(Feature(vec![AURA_ID, 0xbc, 1]));
        steps.push(DelayMs(50));
    }
    let [r, g, b] = color;
    steps.push(Feature(vec![AURA_ID, 0xbc, 1, 1, 0, 0, 0, 0, 0, r, g, b]));
    steps
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ZonePower {
    pub boot: bool,
    pub awake: bool,
    pub sleep: bool,
    pub shutdown: bool,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Power {
    pub keyboard: ZonePower,
    pub logo: ZonePower,
    pub bar: ZonePower,
    pub lid: ZonePower,
    pub rear: ZonePower,
}

pub fn zone_power(
    saved: [Option<i32>; 4],
    battery_awake: Option<i32>,
    use_battery: bool,
) -> ZonePower {
    let [boot, awake, sleep, shutdown] = saved;
    ZonePower {
        boot: boot != Some(0),
        awake: (if use_battery {
            battery_awake.or(awake)
        } else {
            awake
        }) != Some(0),
        sleep: sleep != Some(0),
        shutdown: shutdown != Some(0),
    }
}

impl ZonePower {
    fn bits(self) -> u8 {
        u8::from(self.boot)
            | (u8::from(self.awake) << 1)
            | (u8::from(self.sleep) << 2)
            | (u8::from(self.shutdown) << 3)
    }
}

pub fn power_message(flags: Power) -> [u8; 8] {
    let mut keys = 0;
    for i in 0..4 {
        keys |= ((flags.logo.bits() >> i) & 1) << (2 * i);
        keys |= ((flags.keyboard.bits() >> i) & 1) << (2 * i + 1);
    }
    let bar = (u8::from(flags.bar.awake) * 5)
        | (u8::from(flags.bar.boot) << 1)
        | (u8::from(flags.bar.sleep) << 3)
        | (u8::from(flags.bar.shutdown) << 4);
    let lid = flags.lid.bits();
    let rear = flags.rear.bits();
    [
        AURA_ID,
        0xbd,
        1,
        keys,
        bar,
        lid | (lid << 4),
        rear | (rear << 4),
        0xff,
    ]
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PowerStep {
    Input([u8; 5]),
    Output([u8; 8]),
    Acpi(ZonePower),
}

pub fn apply_power(mut flags: Power, z13: bool, ally: bool, acpi: bool) -> Vec<PowerStep> {
    flags.rear = flags.lid;
    if z13 {
        flags.bar = flags.logo;
        flags.lid = flags.logo;
    }
    if ally {
        return vec![PowerStep::Input([
            INPUT_ID,
            0xd1,
            9,
            1,
            flags.keyboard.bits(),
        ])];
    }
    let mut steps = vec![PowerStep::Output(power_message(flags))];
    if acpi {
        steps.push(PowerStep::Acpi(flags.keyboard));
    }
    steps
}

pub fn color_dim(color: Color, brightness: i32, default: f64) -> Color {
    let factor = match brightness {
        1 => 0.1,
        2 => 0.3,
        _ => default,
    };
    color.map(|channel| (f64::from(channel) * factor) as u8)
}

pub fn gradient(color1: Color, color2: Color, lamp: bool) -> [Color; 8] {
    let mut colors = [[0; 3]; 8];
    let order = if lamp { [4, 5, 6, 7] } else { [7, 6, 4, 5] };
    for (i, bar) in order.into_iter().enumerate() {
        let color = weighted_color(color2, color1, i as f32 / 3.);
        colors[i] = color;
        colors[bar] = color;
    }
    colors
}

#[cfg(test)]
mod effect_tests {
    use super::*;

    #[test]
    fn modes_follow_the_keyboard_type() {
        assert_eq!(modes(None, true, false, false, false), [0, 1, 10]);
        assert_eq!(
            modes(None, false, false, false, false),
            [0, 1, 2, 10, 20, 21, 22, 23, 26, 27]
        );
        assert_eq!(modes(None, false, true, false, false), [0, 1, 2, 10, 23]);
        let zones = modes(Some(BacklightType::MultiZone), false, false, false, false);
        assert_eq!(zones, [0, 1, 2, 3, 10, 20, 21, 22, 23, 26, 27, 24, 25]);
        let keys = modes(Some(BacklightType::PerKey), false, false, false, false);
        assert_eq!(keys[..10], [0, 1, 2, 3, 4, 5, 6, 7, 8, 10]);
        assert!(has_second_color(1, false) && !has_second_color(1, true));
    }

    #[test]
    fn custom_and_dynamic_modes_follow_the_source() {
        let zones = Some(BacklightType::MultiZone);
        assert!(has_custom(zones, false, false) && !has_custom(zones, true, false));
        assert!(has_custom(None, true, true));
        assert!(!has_custom(Some(BacklightType::SingleZone), false, false));
        assert_eq!(modes(zones, false, false, false, true).last(), Some(&28));
        // 白色背光和 ROG Ally 在此之前就返回了。
        assert_eq!(modes(None, true, false, true, true), [0, 1, 10]);
        assert_eq!(modes(None, false, true, false, true), [0, 1, 2, 10, 23]);
        assert_eq!(modes(None, false, false, true, false), [0, 1, 3, 10]);
    }

    #[test]
    fn key_colors_are_counted_and_stored_as_argb() {
        assert_eq!(key_targets(Some(99), false, true), 99);
        assert_eq!(key_targets(Some(99), true, false), 178);
        assert_eq!(key_targets(None, false, true), 8);
        assert_eq!(key_targets(None, false, false), 178);
        assert_eq!(
            parse_colors("ff010203,zz, 000a0b0c ", 4, [9; 3]),
            [[1, 2, 3], [9; 3], [10, 11, 12], [9; 3]]
        );
        assert_eq!(parse_colors("ff010203,ff040506", 1, [9; 3]), [[1, 2, 3]]);
        assert_eq!(parse_colors("", 1, [9; 3]), [[9; 3]]);
        assert_eq!(
            format_colors(&[[1, 2, 3], [255, 0, 171]]),
            "ff010203,ffff00ab"
        );
    }

    #[test]
    fn dynamic_effects_carry_the_source_arguments() {
        use DynamicEffect::{Breathing, Rainbow, Solid, Wave};
        assert_eq!(dynamic_effect(1, 2), (Wave, [true, true], Some(10)));
        assert_eq!(dynamic_effect(3, 1), (Rainbow, [false, false], Some(5)));
        assert_eq!(dynamic_effect(10, 0), (Breathing, [true, false], Some(10)));
        assert_eq!(dynamic_effect(0, 2), (Solid, [true, false], None));
    }

    #[test]
    fn software_colors_match_the_source_stops() {
        let heat = |celsius| heatmap_color(celsius, &HEAT_STOPS);
        assert_eq!(heat(10.), BLUE);
        assert_eq!(heat(40.), GREEN);
        assert_eq!(heat(65.), YELLOW);
        assert_eq!(heat(95.), RED);
        assert_eq!(html_color("#0A80ff"), Some([10, 128, 255]));
        assert_eq!(html_color("red"), None);
        assert_eq!(html_color("#é1234"), None);
        assert_eq!(battery_color(5.), RED);
        assert_eq!(battery_color(60.), YELLOW);
        assert_eq!(battery_color(100.), LIME);
        assert_eq!([0, 1, 2].map(gpu_mode_color), [YELLOW, GREEN, RED]);
        let gray = [[Rgb::new(100, 100, 100); 4]; 2];
        let zones = ambient_zones(&gray, true, 1);
        assert_eq!(zones[0], Rgb::new(10, 10, 10));
        assert_eq!(zones[4], Rgb::new(100, 100, 100));
    }
}

#[cfg(test)]
mod direct_tests {
    use super::*;

    #[test]
    fn per_key_trailing_bytes_rear_strip_and_g835_packet() {
        let keys = std::array::from_fn(|i| [i as u8, 1, 2]);
        let steps = direct_legacy(
            DirectLayout {
                g835: true,
                rear_strip: true,
                ..Default::default()
            },
            DirectColors::Keys(&keys),
            true,
        )
        .unwrap();
        assert_eq!(
            steps[..2],
            [
                DirectStep::Feature(vec![0x5d, 0xbc, 0]),
                DirectStep::DelayMs(50)
            ]
        );
        let DirectStep::Feature(last_key) = &steps[22] else {
            panic!("missing key report")
        };
        assert_eq!(
            last_key[..12],
            [0x5d, 0xbc, 0, 1, 1, 1, 160, 7, 0, 160, 1, 2]
        );
        assert_eq!(last_key[30..33], [151, 1, 2]);
        let DirectStep::Feature(panel) = &steps[24] else {
            panic!("missing panel report")
        };
        assert_eq!(
            panel[..18],
            [
                0x5d, 0xbc, 2, 1, 0, 0, 0, 0, 0, 176, 1, 2, 176, 1, 2, 174, 1, 2
            ]
        );
        let DirectStep::Feature(extra) = &steps[25] else {
            panic!("missing extra LED report")
        };
        assert_eq!(extra[9..18], [167, 1, 2, 0, 0, 0, 169, 1, 2]);
        assert_eq!(extra[42..45], [155, 1, 2]);
        let DirectStep::Feature(rear) = &steps[30] else {
            panic!("missing rear report")
        };
        assert_eq!(rear[4..9], [5, 0, 33, 7, 0]);
        assert_eq!(rear[27..33], [3, 1, 2, 0, 0, 0]);
    }

    #[test]
    fn four_zone_flip_and_solid_fallback_order() {
        let colors = std::array::from_fn(|i| [i as u8, 9, 8]);
        let normal = direct_lightbar(&colors, false, false).unwrap();
        let flipped = direct_lightbar(&colors, true, false).unwrap();
        assert_eq!(
            normal[27..45],
            [7, 9, 8, 7, 9, 8, 6, 9, 8, 5, 9, 8, 4, 9, 8, 4, 9, 8]
        );
        assert_eq!(
            flipped[27..45],
            [4, 9, 8, 4, 9, 8, 5, 9, 8, 6, 9, 8, 7, 9, 8, 7, 9, 8]
        );
        assert_eq!(direct_lightbar(&colors, true, true), None);
        let mut ctx = SolidContext {
            on: true,
            acpi: true,
            lamp_available: true,
            no_direct_rgb: true,
            ..Default::default()
        };
        assert_eq!(
            direct_solid([1, 2, 3], ctx),
            [DirectStep::AcpiRgb([1, 2, 3], 0)]
        );
        ctx.acpi = false;
        assert_eq!(
            direct_solid([1, 2, 3], ctx),
            [DirectStep::LampColor([1, 2, 3])]
        );
        ctx.lamp_available = false;
        assert_eq!(
            direct_solid([1, 2, 3], ctx),
            [
                DirectStep::Feature(vec![
                    0x5d, 0xb3, 0, 0, 1, 2, 3, 0xeb, 0, 0, 1, 2, 3, 0, 0, 0, 0
                ]),
                DirectStep::Feature(vec![0x5d, 0xb5, 0, 0, 0]),
            ]
        );
    }

    #[test]
    fn power_battery_fallback_and_z13_rear_uses_original_lid() {
        let keyboard = zone_power([None, Some(0), Some(0), Some(0)], Some(1), true);
        let logo = ZonePower {
            awake: true,
            ..Default::default()
        };
        let lid = ZonePower {
            sleep: true,
            ..Default::default()
        };
        let power = Power {
            keyboard,
            logo,
            lid,
            ..Default::default()
        };
        assert_eq!(
            apply_power(power, true, false, true),
            [
                PowerStep::Output([0x5d, 0xbd, 1, 14, 5, 0x22, 0x44, 255]),
                PowerStep::Acpi(keyboard)
            ]
        );
        assert_eq!(
            apply_power(power, true, true, true),
            [PowerStep::Input([0x5a, 0xd1, 9, 1, 3])]
        );
        assert_eq!(zone_power([Some(0); 4], None, true), ZonePower::default());
        assert_eq!(
            gradient([90; 3], [0; 3], false),
            [
                [0; 3], [30; 3], [60; 3], [90; 3], [60; 3], [90; 3], [30; 3], [0; 3]
            ]
        );
    }
}

pub fn wheel_report(has_wheel: bool) -> Option<[u8; 4]> {
    has_wheel.then_some([AURA_ID, 0xba, 0xc6, 0x64])
}

pub fn sleep_brightness(supported: bool, configured: bool) -> Option<i32> {
    (!supported || !configured).then_some(0)
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ModeReports {
    pub primary: [u8; 17],
    pub set: [u8; 5],
    pub apply: [u8; 2],
}

pub fn mode_reports(mode: i32, colors: [Color; 2], speed: u8, white: bool) -> ModeReports {
    ModeReports {
        primary: aura_message(mode, colors[0], colors[1], i32::from(speed), white),
        set: MESSAGE_SET,
        apply: MESSAGE_APPLY,
    }
}

impl ModeReports {
    /// Firmware effects and rear light use SET then APPLY. Battery and GPU colors reverse it.
    pub fn ordered(&self, apply_first: bool) -> [&[u8]; 3] {
        if apply_first {
            [&self.primary, &self.apply, &self.set]
        } else {
            [&self.primary, &self.set, &self.apply]
        }
    }
}

#[cfg(test)]
mod order_tests {
    use super::*;

    #[test]
    fn mode_report_order_varies_by_upstream_caller() {
        let mode = mode_reports(0, [[1, 2, 3], [4, 5, 6]], 0xeb, false);
        let expected = [0x5d, 0xb3, 0, 0, 1, 2, 3, 0xeb, 0, 0, 4, 5, 6, 0, 0, 0, 0];
        assert_eq!(
            mode.ordered(false),
            [&expected[..], &[0x5d, 0xb5, 0, 0, 0], &[0x5d, 0xb4]]
        );
        assert_eq!(
            mode.ordered(true),
            [&expected[..], &[0x5d, 0xb4], &[0x5d, 0xb5, 0, 0, 0]]
        );
        assert_eq!(wheel_report(true), Some([0x5d, 0xba, 0xc6, 0x64]));
        assert_eq!(wheel_report(false), None);
        assert_eq!(sleep_brightness(false, true), Some(0));
        assert_eq!(sleep_brightness(true, true), None);
    }
}
