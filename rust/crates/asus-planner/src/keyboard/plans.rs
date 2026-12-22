//! AsusKeyboard / Azoth / AsusKeyboardSettings 中依赖配置或时间的纯计划函数。
//! 调用方负责 HID 收发、配置读写与计时器；这里只给出包、配置键和顺序。

use super::{AuraSpeed, Keyboard, KeyboardLightingMode, KeyboardModel, Rgb};
use crate::keyboard_layout::{self, KeyDef, LayoutData};

/// C# `IsoMultiLayouts`：这些出厂布局 id 视为 ISO 键盘。
pub const ISO_MULTI_LAYOUTS: [i32; 13] = [3, 4, 5, 7, 8, 11, 12, 15, 18, 19, 20, 23, 25];

/// C# `IsIsoLayout`；未读取布局时 MultiLayout 为 -1。
pub fn is_iso_layout(multi_layout: i32) -> bool {
    ISO_MULTI_LAYOUTS.contains(&multi_layout)
}

/// C# `MapAuraMode`：笔记本 AuraMode 整数值映射到外接键盘灯效。
pub fn map_aura_mode(aura_mode: i32) -> KeyboardLightingMode {
    match aura_mode {
        1 => KeyboardLightingMode::Breathing,
        2 => KeyboardLightingMode::ColorCycle,
        3 => KeyboardLightingMode::Wave,
        4 => KeyboardLightingMode::StarryNight,
        5 => KeyboardLightingMode::RainDrop,
        6 => KeyboardLightingMode::Reactive,
        8 => KeyboardLightingMode::Ripple,
        _ => KeyboardLightingMode::Static,
    }
}

/// UI 选定或配置中保存的一组灯光参数（StoreLighting 的参数）。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LightingSettings {
    pub mode: KeyboardLightingMode,
    pub color: Rgb,
    pub color2: Rgb,
    pub color3: Rgb,
    pub speed: AuraSpeed,
    pub brightness: i32,
}

/// Stored* 属性读出的结果。`mode` 为 None 表示配置里的整数不是已定义模式。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StoredLighting {
    pub has_stored: bool,
    pub mode: Option<KeyboardLightingMode>,
    pub color: Rgb,
    pub color2: Rgb,
    pub color3: Rgb,
    pub speed: AuraSpeed,
    pub brightness: i32,
}

/// SyncFromLaptopAura 读取的笔记本 Aura 配置原始整数（缺省均为 -1）。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LaptopAuraConfig {
    pub mode: i32,
    pub speed: i32,
    pub color: i32,
    pub color2: i32,
}

impl LaptopAuraConfig {
    /// 从 `aura_mode`/`aura_speed`/`aura_color`/`aura_color2` 读取，`AppConfig.Get` 缺省 -1。
    pub fn from_config(get: impl Fn(&str) -> Option<i32>) -> Self {
        Self {
            mode: get("aura_mode").unwrap_or(-1),
            speed: get("aura_speed").unwrap_or(-1),
            color: get("aura_color").unwrap_or(-1),
            color2: get("aura_color2").unwrap_or(-1),
        }
    }
}

/// 灯光写入计划：`lighting` 依次 WriteForResponse，任一无应答即停止；
/// `save` 只在全部应答后发送（SyncFromLaptopAura）或总是发送（ApplySettings）。
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LightingPlan {
    pub config: Vec<(String, i32)>,
    pub lighting: Vec<Vec<u8>>,
    pub save: [u8; 3],
    pub save_requires_lighting_ack: bool,
}

/// ResetAllBindings 中单个键的复位：`packet` 应答后把 `config_key` 置 0。
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BindingReset {
    pub code: u16,
    pub packet: Vec<u8>,
    pub config_key: String,
}

/// ResetAllBindings：逐个复位（单个失败不影响后续），最后总是发送 SaveLighting。
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResetBindingsPlan {
    pub resets: Vec<BindingReset>,
    pub save: [u8; 3],
}

/// Azoth SetOledTime 使用的本地时间字段（DateTime.Now）。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct OledDateTime {
    pub year: i32,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
    pub millisecond: u16,
}

/// Azoth SetOledClock 计划：先写配置；`packets` 依次发送且都需应答；
/// 全部成功后按 `timer_delay_ms` 启动单次计时器，到点调用 [`Keyboard::oled_clock_tick`]。
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OledClockPlan {
    pub config: (String, i32),
    pub packets: Vec<Vec<u8>>,
    pub timer_delay_ms: Option<i32>,
}

/// SetupOled 下拉框条目：0 = 关闭，随后是内置动画，最后是时钟。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OledModeItem {
    Off,
    Animation(usize),
    Clock,
}

/// SetupOled 下拉框关闭后按顺序执行的 Azoth 调用。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OledAction {
    SetClock(bool),
    SetEnabled(bool),
    SetAnimation(usize),
}

/// C# `Azoth.NextMinuteDelay`：下一分钟过 0.5 秒时触发。
pub fn next_minute_delay_ms(second: i32, millisecond: i32) -> i32 {
    60500 - second * 1000 - millisecond
}

impl Keyboard {
    /// C# `GetType().Name`，用于各配置键。
    pub fn type_name(self) -> &'static str {
        match self.model {
            KeyboardModel::Azoth => "Azoth",
            KeyboardModel::AzothExtreme => "AzothExtreme",
            KeyboardModel::AzothExtremeSe => "AzothExtremeSE",
            KeyboardModel::AzothWireless => "AzothWireless",
            KeyboardModel::AzothX => "AzothX",
            KeyboardModel::AzothXWireless => "AzothXWireless",
            KeyboardModel::AzothOmni => "AzothOmni",
            KeyboardModel::AzothExtremeOmni => "AzothExtremeOmni",
            KeyboardModel::AzothExtremeSeOmni => "AzothExtremeSEOmni",
            KeyboardModel::ClaymoreIi => "ClaymoreII",
            KeyboardModel::Falchion => "Falchion",
            KeyboardModel::FalchionWireless => "FalchionWireless",
            KeyboardModel::FalchionRx => "FalchionRX",
            KeyboardModel::FalchionAceHfx => "FalchionAceHFX",
            KeyboardModel::FalchionAce75He => "FalchionAce75HE",
            KeyboardModel::FalchionAce => "FalchionAce",
            KeyboardModel::FalchionRxLowProfileOmni => "FalchionRXLowProfileOmni",
            KeyboardModel::StrixFlare => "StrixFlare",
            KeyboardModel::StrixFlareCod => "StrixFlareCOD",
            KeyboardModel::StrixFlarePnk => "StrixFlarePNK",
            KeyboardModel::StrixFlareIi => "StrixFlareII",
            KeyboardModel::StrixFlareIiAnimate => "StrixFlareIIAnimate",
            KeyboardModel::StrixScopeIi => "StrixScopeII",
            KeyboardModel::StrixScopeIiRx => "StrixScopeIIRX",
            KeyboardModel::StrixScope96Wireless => "StrixScopeII96Wireless",
            KeyboardModel::StrixScope96RxWireless => "StrixScopeII96RXWireless",
            KeyboardModel::StrixScope96WirelessOmni => "StrixScopeII96WirelessOmni",
            KeyboardModel::StrixScope96RxWirelessOmni => "StrixScopeII96RXWirelessOmni",
            KeyboardModel::StrixScopeRx => "StrixScopeRX",
            KeyboardModel::StrixScopeRxEva => "StrixScopeRXEVA",
            KeyboardModel::StrixScopeRxEva02 => "StrixScopeRXEVA02",
            KeyboardModel::StrixScopeRxTklWireless => "StrixScopeRXTKLWireless",
            KeyboardModel::StrixScopeRxTklWired => "StrixScopeRXTKLWired",
            KeyboardModel::TufK1 => "TUFK1",
            KeyboardModel::TufK3 => "TUFK3",
            KeyboardModel::TufK3GenIi => "TUFK3GenII",
            KeyboardModel::TufK3GenIiMiku => "TUFK3GenIIMiku",
            KeyboardModel::TufK3GenIiMikuTg => "TUFK3GenIIMikuTG",
            KeyboardModel::Tx98 => "TX98",
        }
    }

    /// C# `ConfigKey(name)` = `kb_{Type}_p{Profile}_{name}`。
    pub fn config_key(self, profile: usize, name: &str) -> String {
        format!("kb_{}_p{}_{}", self.type_name(), profile, name)
    }

    /// 键位绑定记录 `bind_{sourceCode:X4}`。
    pub fn binding_config_key(self, profile: usize, source: u16) -> String {
        self.config_key(profile, &format!("bind_{source:04X}"))
    }

    /// C# `ProfileConfigKey` = `keyboard_profile_{Type}`。
    pub fn profile_config_key(self) -> String {
        format!("keyboard_profile_{}", self.type_name())
    }

    /// C# `Layout()`：ForcedLayoutName ?? LayoutName()，找不到时回落 StrixScopeII。
    pub fn layout(self, multi_layout: i32, forced: Option<&str>) -> &'static LayoutData {
        let name = forced.unwrap_or_else(|| self.layout_name(is_iso_layout(multi_layout)));
        keyboard_layout::layout(name)
            .or_else(|| keyboard_layout::layout("StrixScopeII"))
            .expect("Data 含 StrixScopeII")
    }

    /// C# `LedCount()`：布局键数加媒体键数。
    pub fn layout_led_count(self, multi_layout: i32, forced: Option<&str>) -> usize {
        let keys = self
            .layout(multi_layout, forced)
            .rows
            .iter()
            .map(Vec::len)
            .sum();
        self.led_count(keys)
    }

    /// C# `ApplyLighting`：TUF K1 wave 走两包；分块模型的 wave/ripple/quicksand
    /// 走 ApplyChunked；其余发送一个 BuildAuraPacket。依次发送，无应答即停止。
    pub fn apply_lighting_packets(
        self,
        mode: KeyboardLightingMode,
        color: Rgb,
        color2: Rgb,
        color3: Rgb,
        speed: AuraSpeed,
        brightness: i32,
    ) -> Vec<Vec<u8>> {
        self.chunked_wave_packets(mode, speed, brightness)
            .unwrap_or_else(|| {
                vec![self.build_aura_packet(mode, color, color2, color3, speed, brightness)]
            })
    }

    /// C# `SetLedColors`：颜色全相同时改发 ApplyLighting(Static, colors[0], Black,
    /// StoredSpeed, StoredBrightness)，否则按 C0 81 逐键分包。
    pub fn set_led_colors_packets(
        self,
        colors: &[Rgb],
        led_ids: &[u8],
        stored_speed: AuraSpeed,
        stored_brightness: i32,
    ) -> Vec<Vec<u8>> {
        if let Some(first) = colors.first()
            && colors.iter().all(|color| color == first)
        {
            return self.apply_lighting_packets(
                KeyboardLightingMode::Static,
                *first,
                Rgb::BLACK,
                Rgb::BLACK,
                stored_speed,
                stored_brightness,
            );
        }
        self.direct_led_packets(colors, led_ids, stored_brightness)
    }

    /// C# `StoreLighting` 的写入顺序：mode, color, color2, color3, speed, brightness。
    pub fn store_lighting_config(
        self,
        profile: usize,
        settings: &LightingSettings,
    ) -> Vec<(String, i32)> {
        vec![
            (self.config_key(profile, "mode"), settings.mode as i32),
            (self.config_key(profile, "color"), settings.color.to_argb()),
            (
                self.config_key(profile, "color2"),
                settings.color2.to_argb(),
            ),
            (
                self.config_key(profile, "color3"),
                settings.color3.to_argb(),
            ),
            (
                self.config_key(profile, "speed"),
                settings.speed.config_value(),
            ),
            (self.config_key(profile, "brightness"), settings.brightness),
        ]
    }

    /// C# Stored* 属性：HasStoredLighting = mode >= 0；color 缺省 Red，color2/3 缺省
    /// Black，speed 缺省 Normal，brightness 缺省 100；无存储时 StoredMode 取当前 Mode。
    pub fn stored_lighting(
        self,
        profile: usize,
        get: impl Fn(&str) -> Option<i32>,
        current_mode: KeyboardLightingMode,
    ) -> StoredLighting {
        let read = |name: &str, empty: i32| get(&self.config_key(profile, name)).unwrap_or(empty);
        let has_stored = read("mode", -1) >= 0;
        StoredLighting {
            has_stored,
            mode: if has_stored {
                // (KeyboardLightingMode)int：byte 底层类型，按低 8 位转换
                KeyboardLightingMode::from_byte(read("mode", 0) as u8)
            } else {
                Some(current_mode)
            },
            color: Rgb::from_argb(read("color", Rgb::RED.to_argb())),
            color2: Rgb::from_argb(read("color2", Rgb::BLACK.to_argb())),
            color3: Rgb::from_argb(read("color3", Rgb::BLACK.to_argb())),
            speed: AuraSpeed::from_config(read("speed", 1)),
            brightness: read("brightness", 100),
        }
    }

    /// C# `ApplyStoredLighting`：无存储时不发送（返回 Some(空)）；Direct 走 SetLedColors，
    /// 其余走 ApplyLighting。存储的模式整数未定义时返回 None（未移植：C# 会把原始字节写入 [3]）。
    pub fn apply_stored_lighting_packets(
        self,
        stored: &StoredLighting,
        key_colors: &[Rgb],
        led_ids: &[u8],
    ) -> Option<Vec<Vec<u8>>> {
        if !stored.has_stored {
            return Some(Vec::new());
        }
        let mode = stored.mode?;
        Some(if mode == KeyboardLightingMode::Direct {
            self.set_led_colors_packets(key_colors, led_ids, stored.speed, stored.brightness)
        } else {
            self.apply_lighting_packets(
                mode,
                stored.color,
                stored.color2,
                stored.color3,
                stored.speed,
                stored.brightness,
            )
        })
    }

    /// C# `SyncFromLaptopAura`：MapAuraMode(aura_mode)、aura_speed、aura_color(2)
    /// 加 StoredBrightness 执行 ApplyLighting，全部应答后才 SaveLighting。
    /// color3 来自 BuildAuraPacket 中的 StoredColor3。
    pub fn sync_from_laptop_aura_plan(
        self,
        aura: LaptopAuraConfig,
        stored_brightness: i32,
        stored_color3: Rgb,
    ) -> LightingPlan {
        LightingPlan {
            config: Vec::new(),
            lighting: self.apply_lighting_packets(
                map_aura_mode(aura.mode),
                Rgb::from_argb(aura.color),
                Rgb::from_argb(aura.color2),
                stored_color3,
                AuraSpeed::from_config(aura.speed),
                stored_brightness,
            ),
            save: self.save_lighting_packet(),
            save_requires_lighting_ack: true,
        }
    }

    /// AsusKeyboardSettings `ApplySettings`：加载中或同步 Aura 时不做任何事；否则
    /// StoreSettings 写配置，再 ApplyStoredLighting（结果忽略）并总是 SaveLighting。
    /// StoreSettings 之后 Stored* 即等于 `settings`，所以直接用它生成灯光包。
    pub fn apply_settings_plan(
        self,
        profile: usize,
        loading: bool,
        sync_aura: bool,
        settings: &LightingSettings,
        key_colors: &[Rgb],
        led_ids: &[u8],
    ) -> Option<LightingPlan> {
        if loading || sync_aura {
            return None;
        }
        Some(self.stored_settings_plan(profile, settings, key_colors, led_ids))
    }

    /// AsusKeyboardSettings `SliderBrightness_MouseUp`：先 StoreSettings；勾选同步时
    /// 走 SyncFromLaptopAura（亮度取刚保存的值），否则同 ApplySettings 的灯光部分。
    #[allow(clippy::too_many_arguments)]
    pub fn slider_brightness_plan(
        self,
        profile: usize,
        loading: bool,
        sync_aura: bool,
        settings: &LightingSettings,
        key_colors: &[Rgb],
        led_ids: &[u8],
        aura: LaptopAuraConfig,
    ) -> Option<LightingPlan> {
        if loading {
            return None;
        }
        if !sync_aura {
            return Some(self.stored_settings_plan(profile, settings, key_colors, led_ids));
        }
        let mut plan = self.sync_from_laptop_aura_plan(aura, settings.brightness, settings.color3);
        plan.config = self.store_lighting_config(profile, settings);
        Some(plan)
    }

    fn stored_settings_plan(
        self,
        profile: usize,
        settings: &LightingSettings,
        key_colors: &[Rgb],
        led_ids: &[u8],
    ) -> LightingPlan {
        let lighting = if settings.mode == KeyboardLightingMode::Direct {
            self.set_led_colors_packets(key_colors, led_ids, settings.speed, settings.brightness)
        } else {
            self.apply_lighting_packets(
                settings.mode,
                settings.color,
                settings.color2,
                settings.color3,
                settings.speed,
                settings.brightness,
            )
        };
        LightingPlan {
            config: self.store_lighting_config(profile, settings),
            lighting,
            save: self.save_lighting_packet(),
            save_requires_lighting_ack: false,
        }
    }

    /// C# `ResetAllBindings`（ButtonResetBindings_Click 调用）：按布局顺序取各键
    /// Keys 代码（缺失为 0）并去重，已记录绑定不为 0 的键发送 code -> code；
    /// 代码 0 无法生成包而被跳过。最后总是 SaveLighting。
    pub fn reset_all_bindings_plan(
        self,
        profile: usize,
        rows: &[Vec<KeyDef>],
        binding: impl Fn(u16) -> u16,
    ) -> ResetBindingsPlan {
        let mut codes: Vec<u16> = Vec::new();
        for def in rows.iter().flatten() {
            let code = keyboard_layout::KEYS
                .get(def.name.as_str())
                .copied()
                .unwrap_or(0);
            if !codes.contains(&code) {
                codes.push(code);
            }
        }
        let resets = codes
            .into_iter()
            .filter(|&code| binding(code) != 0)
            .filter_map(|code| {
                Some(BindingReset {
                    code,
                    packet: self.binding_packet(code, code)?,
                    config_key: self.binding_config_key(profile, code),
                })
            })
            .collect();
        ResetBindingsPlan {
            resets,
            save: self.save_lighting_packet(),
        }
    }

    /// Azoth Extreme（含 SE 与 OMNI 变体）覆盖 IsAmoled = true。
    pub fn is_amoled(self) -> bool {
        matches!(
            self.model,
            KeyboardModel::AzothExtreme
                | KeyboardModel::AzothExtremeSe
                | KeyboardModel::AzothExtremeOmni
                | KeyboardModel::AzothExtremeSeOmni
        )
    }

    /// C# `OledConfigKey(name)` = `keyboard_oled_{name}_{Type}`，仅 Azoth 系列。
    pub fn oled_config_key(self, name: &str) -> Option<String> {
        self.is_azoth()
            .then(|| format!("keyboard_oled_{}_{}", name, self.type_name()))
    }

    /// C# `ShowAmoledScreen(index, enable)`：enable 时先发 6A 00 00 00 idx 01，
    /// 应答后再发 6A 01 00 00 idx；只在 IsAmoled 型号上调用。
    pub fn amoled_screen_packets(self, index: u8, enable: bool) -> Option<Vec<Vec<u8>>> {
        if !self.is_amoled() {
            return None;
        }
        let mut packets = Vec::with_capacity(2);
        if enable {
            packets.push(vec![self.report_id, 0x6a, 0x00, 0x00, 0x00, index, 0x01]);
        }
        packets.push(vec![self.report_id, 0x6a, 0x01, 0x00, 0x00, index]);
        Some(packets)
    }

    /// C# `SetOledAnimation`：61 包应答后，IsAmoled 型号再发 ShowAmoledScreen(0)
    /// （其结果被忽略）。返回 (必需的 61 包, 尽力发送的后续包)。
    pub fn oled_animation_plan(self, index: usize) -> Option<([u8; 6], Vec<Vec<u8>>)> {
        let packet = self.oled_animation_packet(index)?;
        Some((
            packet,
            self.amoled_screen_packets(0, false).unwrap_or_default(),
        ))
    }

    /// C# `SetOledTime`：63 00 00 00 fmt yLo yHi M D h m。ShortTimePattern 含 'H'
    /// 时 fmt = 0（24 小时）；否则 fmt 为 1（hour < 12）或 2，且 hour > 12 时减 12。
    pub fn oled_time_packet(self, now: OledDateTime, short_time_pattern: &str) -> Option<[u8; 12]> {
        if !self.is_azoth() {
            return None;
        }
        let mut hour = now.hour;
        let mut format = 0;
        if !short_time_pattern.contains('H') {
            format = if hour < 12 { 1 } else { 2 };
            if hour > 12 {
                hour -= 12;
            }
        }
        Some([
            self.report_id,
            0x63,
            0x00,
            0x00,
            0x00,
            format,
            (now.year & 0xff) as u8,
            (now.year >> 8) as u8,
            now.month,
            now.day,
            hour,
            now.minute,
        ])
    }

    /// C# `SetOledClock(enabled)`：先清计时器并写 clock 配置；关闭时到此为止。
    /// 开启时发送时间包，IsAmoled 型号再发 ShowAmoledScreen(1, true)，全部应答后
    /// 以 NextMinuteDelay 启动计时器。
    pub fn oled_clock_plan(
        self,
        enabled: bool,
        now: OledDateTime,
        short_time_pattern: &str,
    ) -> Option<OledClockPlan> {
        let config = (self.oled_config_key("clock")?, i32::from(enabled));
        if !enabled {
            return Some(OledClockPlan {
                config,
                packets: Vec::new(),
                timer_delay_ms: None,
            });
        }
        let mut packets = vec![self.oled_time_packet(now, short_time_pattern)?.to_vec()];
        packets.extend(self.amoled_screen_packets(1, true).unwrap_or_default());
        Some(OledClockPlan {
            config,
            packets,
            timer_delay_ms: Some(next_minute_delay_ms(
                i32::from(now.second),
                i32::from(now.millisecond),
            )),
        })
    }

    /// 时钟计时器回调：SetOledTime（结果忽略）后按新的 NextMinuteDelay 重排。
    pub fn oled_clock_tick(
        self,
        now: OledDateTime,
        short_time_pattern: &str,
    ) -> Option<([u8; 12], i32)> {
        Some((
            self.oled_time_packet(now, short_time_pattern)?,
            next_minute_delay_ms(i32::from(now.second), i32::from(now.millisecond)),
        ))
    }

    /// C# `OledEnabled`：`Get(switch, -1) != 0`，从未设置也视为开启。
    pub fn oled_enabled_from_config(switch: Option<i32>) -> bool {
        switch.unwrap_or(-1) != 0
    }

    /// SetupOled 的下拉框条目。
    pub fn oled_mode_items(self) -> Option<Vec<OledModeItem>> {
        let count = self.oled_animation_count()?;
        let mut items = vec![OledModeItem::Off];
        items.extend((1..=count).map(OledModeItem::Animation));
        items.push(OledModeItem::Clock);
        Some(items)
    }

    /// SetupOled 下拉框 DropDownClosed：加载中或未选中时不动作；0 关闭时钟与 OLED；
    /// 其余先在 OLED 关闭时打开它，超过动画数为时钟，否则关时钟并设动画 index - 1。
    pub fn oled_mode_selection(
        self,
        selected_index: i32,
        loading: bool,
        oled_enabled: bool,
    ) -> Option<Vec<OledAction>> {
        let count = self.oled_animation_count()? as i32;
        if loading || selected_index < 0 {
            return Some(Vec::new());
        }
        if selected_index == 0 {
            return Some(vec![
                OledAction::SetClock(false),
                OledAction::SetEnabled(false),
            ]);
        }
        let mut actions = Vec::new();
        if !oled_enabled {
            actions.push(OledAction::SetEnabled(true));
        }
        if selected_index > count {
            actions.push(OledAction::SetClock(true));
        } else {
            actions.push(OledAction::SetClock(false));
            actions.push(OledAction::SetAnimation(selected_index as usize - 1));
        }
        Some(actions)
    }
}
