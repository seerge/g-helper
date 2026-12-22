//! `AsusKeyboard` 的连接状态和 `AsusKeyboardSettings` 的窗口内容。

use super::{Context, Device, Key, Kind, Page, Port, Row, RowKind, Tile, hex, log};
use asus_planner::keyboard::{
    AuraSpeed, Keyboard, KeyboardLightingMode, KeyboardModel, LaptopAuraConfig, LightingPlan,
    LightingSettings, OledAction, OledModeItem, Rgb, StoredLighting, profile_from_event,
};
use asus_planner::keyboard_layout::{
    DATA, KEY_LIST, KEYS, KeyDef, LayoutData, MEDIA_KEYS, MOUSE_LIST, MULTIMEDIA_LIST, legend,
};
use std::sync::Arc;
use std::time::{Duration, Instant};

const PROFILE_COUNT: usize = 6;
const NEVER: u8 = 0xff;
/// 启动程序的绑定：键盘发出 Ctrl + Shift + Alt + F1 至 F4。
pub const LAUNCH_CODE: u16 = 0xc200;
pub const LAUNCH_SLOTS: u16 = 4;

pub(super) const PALETTE: [i32; 14] = [
    0x000000, 0xffffff, 0xff0000, 0xff8000, 0xffff00, 0x80ff00, 0x00ff00, 0x00ffff, 0x0080ff,
    0x0000ff, 0x8000ff, 0xff00ff, 0xff0080, 0x808080,
];

/// 组合键。代码只记在设置里，不会发给键盘。
const COMBOS: [(u16, &str, &[&str]); 12] = [
    (0xc101, "Copy", &["Ctrl", "C"]),
    (0xc102, "Paste", &["Ctrl", "V"]),
    (0xc103, "Cut", &["Ctrl", "X"]),
    (0xc104, "Undo", &["Ctrl", "Z"]),
    (0xc105, "Select All", &["Ctrl", "A"]),
    (0xc106, "Alt + Tab", &["Alt", "Tab"]),
    (0xc107, "Alt + F4", &["Alt", "F4"]),
    (0xc108, "Show Desktop", &["Win", "D"]),
    (0xc109, "Lock PC", &["Win", "L"]),
    (0xc10a, "Task Manager", &["Ctrl", "Shift", "Esc"]),
    (0xc10b, "Screenshot", &["Win", "PrtSc"]),
    (0xc10c, "Snipping Tool", &["Win", "Shift", "S"]),
];

pub fn launch_key(slot: u16) -> String {
    format!("kb_launch_{slot}")
}

/// 绑定列表的一项；带按键的是组合键。
struct Target {
    code: u16,
    keys: Vec<u16>,
}

/// 按键图上的一个键。同名相邻的灯合成一个。
pub(super) struct Cell {
    pub legend: String,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub led: usize,
    pub span: usize,
    /// 键名，合并的键用第一个。
    name: String,
    code: Option<u16>,
}

/// `KeyGrid.Build`：各键的位置和整张图的大小。
pub(super) fn grid(rows: &[Vec<KeyDef>], multi_layout: i32) -> (Vec<Cell>, (f32, f32)) {
    let mut cells: Vec<Cell> = Vec::new();
    let (mut led, mut width, mut y) = (0, 0f32, 0f32);
    for row in rows {
        let mut x = 0f32;
        let start = cells.len();
        for def in row {
            x += def.gap;
            let text = legend(&def.name, multi_layout);
            if cells.len() > start
                && def.gap == 0.0
                && def.name != "Lightbar"
                && let Some(previous) = cells.last_mut()
                && !previous.legend.is_empty()
                && previous.legend == text
            {
                previous.width = x + def.width - previous.x;
                previous.span += 1;
            } else {
                let code = KEYS
                    .get(def.name.as_str())
                    .or_else(|| MEDIA_KEYS.get(def.name.as_str()));
                cells.push(Cell {
                    legend: text,
                    x,
                    y: y + def.top,
                    width: def.width,
                    height: def.height,
                    led,
                    span: 1,
                    name: def.name.to_string(),
                    code: code.copied(),
                });
            }
            x += def.width;
            led += 1;
        }
        width = width.max(x);
        let bottom = row
            .iter()
            .map(|def| def.top + def.height)
            .fold(0f32, f32::max);
        y += bottom.min(1.0);
    }
    (cells, (width.max(1.0), y.max(1.0)))
}

/// `KeyGrid.BindPaint`：涂色、色块和全部填充。
pub(super) fn paint_rows(paint: i32, enabled: bool) -> [Row; 3] {
    let mut palette = Row::choice("palette", "", None, Vec::new()).enabled(enabled);
    palette.kind = RowKind::Palette;
    palette.colors = PALETTE.to_vec();
    [
        Row::color("paint", "{Color}", paint).enabled(enabled),
        palette,
        Row::action("fill", &["{Fill All}"]).enabled(enabled),
    ]
}

/// 灯效预览，只在设置窗口开着时计算。
#[derive(Default)]
struct Preview {
    phase: f32,
    glow: Vec<(f32, Rgb)>,
    ripple: (f32, f32, f32),
    seed: u32,
}

pub struct KeyboardDevice {
    keyboard: Keyboard,
    port: Box<dyn Port>,
    ready: bool,
    gone: bool,
    battery: i32,
    charging: bool,
    power_off: u8,
    profile: usize,
    /// 键盘自己回报的灯效，没有存过设置时用。
    mode: KeyboardLightingMode,
    multi_layout: i32,
    /// `ForcedLayoutName`：假键盘可以换成别的布局来看。
    forced_layout: Option<&'static str>,
    colors: Vec<Rgb>,
    paint: Rgb,
    cells: Vec<Cell>,
    size: (f32, f32),
    selected: Option<usize>,
    changed: bool,
    oled_shown: Option<usize>,
    clock: Option<Instant>,
    targets: Vec<Option<Target>>,
    target_names: Arc<[String]>,
    preview: Preview,
}

fn key_code(name: &str) -> u16 {
    KEYS.get(name).copied().unwrap_or(0)
}

fn color(rgb: Rgb) -> i32 {
    rgb.to_argb() & 0xff_ffff
}

fn mode_name(mode: KeyboardLightingMode) -> &'static str {
    match mode {
        KeyboardLightingMode::Static => "{Static}",
        KeyboardLightingMode::Breathing => "{Breathe}",
        KeyboardLightingMode::ColorCycle => "{Color Cycle}",
        KeyboardLightingMode::Reactive => "{React}",
        KeyboardLightingMode::Wave => "{Rainbow}",
        KeyboardLightingMode::Ripple => "Ripple",
        KeyboardLightingMode::StarryNight => "Starry Night",
        KeyboardLightingMode::Quicksand => "Quicksand",
        KeyboardLightingMode::Current => "Current",
        KeyboardLightingMode::RainDrop => "Rain Drop",
        KeyboardLightingMode::Direct => "Custom",
    }
}

impl KeyboardDevice {
    pub fn new(keyboard: Keyboard, port: Box<dyn Port>, context: &Context) -> Self {
        let profile = context
            .store
            .int(&keyboard.profile_config_key())
            .unwrap_or(0)
            .clamp(0, PROFILE_COUNT as i32 - 1);
        let mut device = Self {
            keyboard,
            port,
            ready: false,
            gone: false,
            battery: -1,
            charging: false,
            power_off: NEVER,
            profile: profile as usize,
            mode: KeyboardLightingMode::Static,
            multi_layout: -1,
            forced_layout: None,
            colors: Vec::new(),
            paint: Rgb::RED,
            cells: Vec::new(),
            size: (1.0, 1.0),
            selected: None,
            changed: false,
            oled_shown: None,
            clock: None,
            targets: Vec::new(),
            target_names: Arc::from([]),
            preview: Preview::default(),
        };
        device.arrange();
        device.load_colors(context);
        device.reset_paint(context);
        device
    }

    pub fn model(&self) -> KeyboardModel {
        self.keyboard.model
    }

    /// `WriteForResponse`：只读一次，超时和 FF AA 都算没有回应。
    fn exchange(&mut self, packet: &[u8]) -> Option<Vec<u8>> {
        if self.gone {
            return None;
        }
        let mut packet = packet.to_vec();
        packet.resize(self.keyboard.packet_size(), 0);
        self.port.drain(packet.len());
        // 假设备由 `Canned` 自己记。
        let name = self.keyboard.display_name();
        let logged = !self.port.test();
        if logged {
            log(&format!("{name} OUT: {}", hex(&packet, 21)));
        }
        let mut response = vec![0; packet.len()];
        let port = &mut self.port;
        let read = port
            .write(&packet)
            .and_then(|()| port.read(&mut response, packet[0]));
        if read.is_ok_and(|length| length > 0) {
            if logged {
                log(&format!("{name} IN:  {}", hex(&response, 21)));
            }
            if response[1..3] != [0xff, 0xaa] {
                return Some(response);
            }
        } else {
            log(&format!("{name}: Failed to communicate"));
        }
        // 没有回应不一定是断开，系统里找不到了才移除。
        self.gone = !self.port.present();
        None
    }

    fn led_ids(&self) -> &'static [u8] {
        &self.layout().led_ids
    }

    fn layout(&self) -> &'static LayoutData {
        self.keyboard.layout(self.multi_layout, self.forced_layout)
    }

    /// 依次写入，没有回应就停下。
    fn send(&mut self, packets: &[Vec<u8>]) -> bool {
        packets.iter().all(|packet| self.exchange(packet).is_some())
    }

    fn save(&mut self) {
        let packet = self.keyboard.save_lighting_packet();
        self.exchange(&packet);
    }

    fn arrange(&mut self) {
        let mut rows = self.layout().rows.clone();
        let media = self.keyboard.media_key_count();
        if media > 0 {
            rows.push((1..=media).map(|i| KeyDef::new(format!("M{i}"))).collect());
        }
        let (cells, size) = grid(&rows, self.multi_layout);
        self.size = size;
        self.preview = Preview {
            glow: vec![(0.0, Rgb::BLACK); cells.len()],
            seed: 0x9e37_79b9,
            ..Preview::default()
        };
        self.cells = cells;
        self.selected = None;
        self.list_targets();
    }

    fn list_targets(&mut self) {
        let mut targets = Vec::new();
        let mut names = Vec::new();
        let mut group = |title: &str, items: Vec<(Target, String)>| {
            targets.push(None);
            names.push(format!("— {title} —"));
            for (target, name) in items {
                targets.push(Some(target));
                names.push(name);
            }
        };
        let single = |code| Target {
            code,
            keys: Vec::new(),
        };
        let layout = self.multi_layout;
        let regional = |name: &str| {
            // 地区键帽没有列出的保留全名，不缩短。
            let text = legend(name, layout);
            if text == legend(name, -1) {
                name.to_owned()
            } else {
                text
            }
        };
        let plain = |list: &[(&str, u16)]| {
            list.iter()
                .map(|(name, code)| (single(*code), (*name).to_owned()))
                .collect()
        };
        group(
            "{Keyboard}",
            KEY_LIST
                .iter()
                .map(|(name, code)| (single(*code), regional(name)))
                .collect(),
        );
        group("{Multimedia}", plain(MULTIMEDIA_LIST));
        group("{Mouse}", plain(MOUSE_LIST));
        let press = |code, keys: &[&str]| Target {
            code,
            keys: keys.iter().map(|name| key_code(name)).collect(),
        };
        group(
            "{Combos}",
            COMBOS
                .iter()
                .map(|(code, name, keys)| (press(*code, keys), (*name).to_owned()))
                .collect(),
        );
        group(
            "{Launch}",
            (0..LAUNCH_SLOTS)
                .map(|slot| {
                    let function = format!("F{}", slot + 1);
                    let keys = ["Ctrl", "Shift", "Alt", function.as_str()];
                    let name = format!("Launch App {}", slot + 1);
                    (press(LAUNCH_CODE + slot, &keys), name)
                })
                .collect(),
        );
        self.targets = targets;
        self.target_names = names.into();
    }

    fn stored(&self, context: &Context) -> StoredLighting {
        self.keyboard
            .stored_lighting(self.profile, |key| context.store.int(key), self.mode)
    }

    fn settings(&self, context: &Context) -> LightingSettings {
        let stored = self.stored(context);
        LightingSettings {
            mode: self.shown_mode(&stored),
            color: stored.color,
            color2: stored.color2,
            color3: stored.color3,
            speed: stored.speed,
            brightness: stored.brightness,
        }
    }

    /// 键盘不支持的灯效在窗口里显示为第一项。
    fn shown_mode(&self, stored: &StoredLighting) -> KeyboardLightingMode {
        let modes = self.keyboard.supported_lighting_modes();
        stored
            .mode
            .filter(|mode| modes.contains(mode))
            .or_else(|| modes.first().copied())
            .unwrap_or(KeyboardLightingMode::Static)
    }

    /// `HasTransientLighting`：逐键颜色不存在键盘里，每次要重新写。
    pub fn transient(&self, context: &Context) -> bool {
        self.stored(context).mode == Some(KeyboardLightingMode::Direct)
    }

    fn colors_key(&self) -> String {
        self.keyboard.config_key(self.profile, "key_colors")
    }

    fn load_colors(&mut self, context: &Context) {
        let fill = self.stored(context).color;
        let count = self
            .keyboard
            .layout_led_count(self.multi_layout, self.forced_layout);
        self.colors = vec![fill; count];
        let text = context.store.text(&self.colors_key()).unwrap_or_default();
        for (slot, value) in self.colors.iter_mut().zip(text.split(',')) {
            if let Ok(argb) = u32::from_str_radix(value.trim(), 16) {
                *slot = Rgb::from_argb(argb as i32);
            }
        }
    }

    /// `BuildKeyGrid`：建按键图时把涂色换成当前灯效的颜色，换配置文件时不动。
    fn reset_paint(&mut self, context: &Context) {
        self.paint = self.stored(context).color;
    }

    /// `BuildTestLayoutSelector` 的选项，第一项是键盘自己的布局。
    fn test_layouts() -> Vec<&'static str> {
        let mut names: Vec<&str> = DATA.iter().map(|(name, _)| *name).collect();
        names.sort_unstable_by_key(|name| name.to_lowercase());
        names
    }

    fn store_colors(&self, context: &Context) {
        if self.keyboard.has_per_key_rgb() && !self.colors.is_empty() {
            let text: Vec<String> = self
                .colors
                .iter()
                .map(|color| format!("{:08x}", color.to_argb()))
                .collect();
            context.store.set_text(&self.colors_key(), &text.join(","));
        }
    }

    pub fn apply_stored(&mut self, context: &Context) {
        let stored = self.stored(context);
        let leds = self.led_ids();
        let packets = self
            .keyboard
            .apply_stored_lighting_packets(&stored, &self.colors, leds);
        self.send(&packets.unwrap_or_default());
    }

    fn run(&mut self, plan: Option<LightingPlan>, context: &Context) {
        let Some(plan) = plan else {
            return;
        };
        context.store.set_ints(plan.config);
        let answered = self.send(&plan.lighting);
        if answered || !plan.save_requires_lighting_ack {
            self.exchange(&plan.save);
        }
    }

    fn laptop(context: &Context) -> LaptopAuraConfig {
        LaptopAuraConfig {
            mode: context.aura.mode,
            speed: context.aura.speed,
            color: context.aura.color,
            color2: context.aura.color2,
        }
    }

    fn change(&mut self, context: &Context, change: impl FnOnce(&mut LightingSettings)) {
        let sync = context.store.is("keyboard_aura_sync");
        let mut settings = self.settings(context);
        change(&mut settings);
        let leds = self.led_ids();
        let plan = self.keyboard.apply_settings_plan(
            self.profile,
            false,
            sync,
            &settings,
            &self.colors,
            leds,
        );
        if plan.is_some() {
            self.store_colors(context);
            self.changed = true;
        }
        self.run(plan, context);
    }

    fn change_brightness(&mut self, value: i32, context: &Context) {
        let mut settings = self.settings(context);
        settings.brightness = value;
        self.store_colors(context);
        self.changed = true;
        let leds = self.led_ids();
        let plan = self.keyboard.slider_brightness_plan(
            self.profile,
            false,
            context.store.is("keyboard_aura_sync"),
            &settings,
            &self.colors,
            leds,
            Self::laptop(context),
        );
        self.run(plan, context);
    }

    fn paintable(&self, context: &Context) -> bool {
        self.keyboard.has_per_key_rgb()
            && !context.store.is("keyboard_aura_sync")
            && self.settings(context).mode == KeyboardLightingMode::Direct
    }

    fn write_colors(&mut self, context: &Context) {
        self.changed = true;
        let stored = self.stored(context);
        let leds = self.led_ids();
        let packets = self.keyboard.set_led_colors_packets(
            &self.colors,
            leds,
            stored.speed,
            stored.brightness,
        );
        self.send(&packets);
    }

    fn click(&mut self, index: usize, context: &Context) {
        let Some(cell) = self.cells.get(index) else {
            return;
        };
        self.selected = Some(index);
        if !self.paintable(context) {
            return;
        }
        let mut painted = false;
        for slot in self.colors.iter_mut().skip(cell.led).take(cell.span) {
            painted |= *slot != self.paint;
            *slot = self.paint;
        }
        if painted {
            self.write_colors(context);
        }
    }

    fn binding(&self, code: u16, context: &Context) -> u16 {
        let key = self.keyboard.binding_config_key(self.profile, code);
        context.store.int(&key).unwrap_or(0) as u16
    }

    fn selected_code(&self) -> Option<u16> {
        self.cells.get(self.selected?)?.code
    }

    fn bind(&mut self, index: i32, context: &Context) {
        let Some(source) = self.selected_code() else {
            return;
        };
        // 选中分组标题时改选它下面的第一项。
        let picked = usize::try_from(index).ok().and_then(|index| {
            let rest = self.targets.get(index..)?;
            rest.iter().take(2).find_map(Option::as_ref)
        });
        let Some(target) = picked else {
            return;
        };
        let code = target.code;
        let (packets, value) = if target.keys.is_empty() {
            let packet = self.keyboard.binding_packet(source, code);
            (
                packet.map(|packet| vec![packet]),
                if code == source { 0 } else { code },
            )
        } else {
            (self.keyboard.combo_packets(source, &target.keys), code)
        };
        self.changed = true;
        if packets.is_some_and(|packets| self.send(&packets)) {
            let key = self.keyboard.binding_config_key(self.profile, source);
            context.store.set_int(&key, i32::from(value));
        }
        self.save();
    }

    fn reset_bindings(&mut self, context: &Context) {
        self.changed = true;
        let rows = &self.layout().rows;
        let plan = self
            .keyboard
            .reset_all_bindings_plan(self.profile, rows, |code| self.binding(code, context));
        for reset in plan.resets {
            if self.exchange(&reset.packet).is_some() {
                context.store.set_int(&reset.config_key, 0);
            }
        }
        self.exchange(&plan.save);
    }

    fn remember_profile(&mut self, profile: usize, context: &Context) {
        self.profile = profile;
        context
            .store
            .set_int(&self.keyboard.profile_config_key(), profile as i32);
    }

    fn read_profile(&mut self, context: &Context) {
        let request = self.keyboard.profile_read_request();
        let state = self
            .exchange(&request)
            .and_then(|response| self.keyboard.parse_profile(&response, PROFILE_COUNT));
        if let Some(state) = state {
            self.remember_profile(state.profile, context);
            self.mode = state.lighting.unwrap_or(self.mode);
        }
    }

    fn pick_profile(&mut self, profile: usize, context: &Context) {
        if profile == self.profile {
            return;
        }
        if self.changed {
            self.store_colors(context);
            self.save();
        }
        self.changed = false;
        let was_direct = self.transient(context);
        let packet = self.keyboard.profile_set_packet(profile, PROFILE_COUNT);
        if packet.is_some_and(|packet| self.exchange(&packet).is_some()) {
            self.remember_profile(profile, context);
        }
        self.load(context);
        if was_direct || self.transient(context) {
            self.apply_stored(context);
        }
        self.read_battery(context);
    }

    /// `LoadSettings`。
    fn load(&mut self, context: &Context) {
        self.load_colors(context);
        self.oled_shown = self
            .keyboard
            .oled_animation_read_request()
            .and_then(|request| self.exchange(&request))
            .and_then(|response| self.keyboard.parse_oled_animation(&response));
    }

    fn low_battery_key(&self) -> String {
        format!("keyboard_lowbattery_{}", self.keyboard.type_name())
    }

    fn low_battery(&self, context: &Context) -> i32 {
        context.store.int(&self.low_battery_key()).unwrap_or(0)
    }

    fn set_energy(&mut self, low: i32, power_off: u8, context: &Context) {
        for packet in self.keyboard.energy_packets(low, power_off) {
            self.exchange(&packet);
        }
        context.store.set_int(&self.low_battery_key(), low);
        self.power_off = power_off;
    }

    fn oled(&self, name: &str, context: &Context) -> Option<i32> {
        context.store.int(&self.keyboard.oled_config_key(name)?)
    }

    fn set_oled(&self, name: &str, value: i32, context: &Context) {
        if let Some(key) = self.keyboard.oled_config_key(name) {
            context.store.set_int(&key, value);
        }
    }

    fn set_clock(&mut self, enabled: bool, context: &Context) {
        self.clock = None;
        let (now, pattern) = (context.now)();
        let Some(plan) = self.keyboard.oled_clock_plan(enabled, now, &pattern) else {
            return;
        };
        context.store.set_ints(vec![plan.config]);
        if self.send(&plan.packets) {
            self.clock = plan.timer_delay_ms.map(after);
        }
    }

    fn pick_oled(&mut self, index: i32, context: &Context) {
        let enabled = Keyboard::oled_enabled_from_config(self.oled("switch", context));
        let actions = self.keyboard.oled_mode_selection(index, false, enabled);
        for action in actions.unwrap_or_default() {
            match action {
                OledAction::SetClock(on) => self.set_clock(on, context),
                OledAction::SetEnabled(on) => {
                    let packet = self.keyboard.oled_enabled_packet(on);
                    if packet.is_some_and(|packet| self.exchange(&packet).is_some()) {
                        self.set_oled("switch", i32::from(on), context);
                    }
                }
                OledAction::SetAnimation(index) => {
                    let Some((packet, rest)) = self.keyboard.oled_animation_plan(index) else {
                        continue;
                    };
                    if self.exchange(&packet).is_some() {
                        self.send(&rest);
                        self.set_oled("anime", index as i32, context);
                        self.oled_shown = Some(index);
                    }
                }
            }
        }
    }

    fn lighting_rows(&self, context: &Context) -> Vec<Row> {
        let keyboard = self.keyboard;
        let manual = !context.store.is("keyboard_aura_sync");
        let settings = self.settings(context);
        let modes = keyboard.supported_lighting_modes();
        let mut rows = vec![
            Row::section("{Lighting}"),
            Row::check("aura-sync", "{Sync with laptop}", !manual),
            Row::combo(
                "light-mode",
                "{Lighting Mode}",
                modes.iter().position(|mode| *mode == settings.mode),
                modes
                    .iter()
                    .map(|mode| mode_name(*mode).to_owned())
                    .collect(),
            )
            .enabled(manual),
            Row::combo(
                "light-speed",
                "{Animation Speed}",
                usize::try_from(settings.speed.config_value()).ok(),
                ["{Slow}", "{Normal}", "{Fast}"].map(str::to_owned).to_vec(),
            )
            .enabled(manual),
            Row::slider(
                "light-brightness",
                "{Brightness}",
                settings.brightness,
                (0, i32::from(keyboard.max_brightness()), 1),
                "",
            ),
        ];
        let mode = settings.mode;
        for (id, label, value, shown) in [
            (
                "light-color",
                "{Color}",
                settings.color,
                keyboard.supports_color(mode),
            ),
            (
                "light-color2",
                "{Color} 2",
                settings.color2,
                keyboard.supports_color2(mode),
            ),
            (
                "light-color3",
                "{Background}",
                settings.color3,
                keyboard.supports_color3(mode),
            ),
        ] {
            if shown {
                rows.push(Row::color(id, label, color(value)).enabled(manual));
            }
        }
        if keyboard.has_per_key_rgb() {
            if self.port.test() {
                let names = Self::test_layouts();
                let index = self.forced_layout.and_then(|forced| {
                    let place = names.iter().position(|name| *name == forced)?;
                    Some(place + 1)
                });
                let names = std::iter::once("(device)").chain(names);
                rows.push(Row::combo(
                    "test-layout",
                    "{Test Layout}",
                    Some(index.unwrap_or(0)),
                    names.map(str::to_owned).collect(),
                ));
            }
            rows.push(Row::section("{Keys}"));
            if mode == KeyboardLightingMode::Direct {
                rows.extend(paint_rows(color(self.paint), manual));
            }
        }
        rows
    }

    fn below_rows(&self, context: &Context) -> Vec<Row> {
        let keyboard = self.keyboard;
        let mut rows = Vec::new();
        if keyboard.has_per_key_rgb() && keyboard.has_key_bindings() {
            let source = self.selected_code();
            let current = source.map(|source| match self.binding(source, context) {
                0 => source,
                code => code,
            });
            let index = current.and_then(|code| {
                let same =
                    |target: &Option<Target>| target.as_ref().is_some_and(|t| t.code == code);
                self.targets.iter().position(same)
            });
            let label = match self.selected.and_then(|index| self.cells.get(index)) {
                Some(cell) => format!("{{Key Bindings}}: {}", cell.legend),
                None => String::from("{Key Bindings}"),
            };
            let mut row = Row::combo("bind", &label, index, Vec::new()).enabled(source.is_some());
            row.options = self.target_names.clone();
            rows.push(row);
            if let Some(slot) = current.and_then(|code| code.checked_sub(LAUNCH_CODE))
                && slot < LAUNCH_SLOTS
            {
                let command = context.store.text(&launch_key(slot)).unwrap_or_default();
                rows.push(Row::text(&format!("launch-{slot}"), "", command));
            }
            rows.push(Row::action("bind-reset", &["{Reset}"]));
        }
        if keyboard.has_auto_power_off() || keyboard.has_low_battery_warning() {
            rows.push(Row::section("{Energy Settings}"));
        }
        if keyboard.has_auto_power_off() {
            let mut names = vec![String::from("1 {Minute}")];
            names.extend([2, 3, 5, 10].map(|minutes| format!("{minutes} {{Minutes}}")));
            names.push(String::from("{Never}"));
            let index = usize::from(self.power_off).min(names.len() - 1);
            rows.push(Row::combo(
                "power-off",
                "{Auto Power Off After}",
                Some(index),
                names,
            ));
        }
        if keyboard.has_low_battery_warning() {
            let max = i32::from(keyboard.low_battery_warning_max());
            let mut row = Row::slider(
                "low-battery",
                "{Low Battery Warning at}",
                self.low_battery(context).clamp(0, max),
                (0, max, i32::from(keyboard.low_battery_warning_step())),
                "%",
            );
            row.zero = String::from("{Never}");
            rows.push(row);
        }
        if let Some(items) = keyboard.oled_mode_items() {
            let last = items.len() - 1;
            let index = if !Keyboard::oled_enabled_from_config(self.oled("switch", context)) {
                0
            } else if self.oled("clock", context) == Some(1) {
                last
            } else {
                let saved = self.oled("anime", context).unwrap_or(0).max(0) as usize;
                self.oled_shown.unwrap_or(saved) + 1
            };
            let names = items
                .iter()
                .map(|item| match item {
                    OledModeItem::Off => String::from("{Off}"),
                    OledModeItem::Animation(index) => format!("Animation {index}"),
                    OledModeItem::Clock => String::from("Clock"),
                })
                .collect();
            rows.push(Row::section("OLED"));
            rows.push(Row::combo("oled-mode", "{Animation}", Some(index), names));
            let brightness = self.oled("brightness", context).filter(|value| *value >= 0);
            rows.push(Row::slider(
                "oled-brightness",
                "{Brightness}",
                brightness.unwrap_or(100).min(100),
                (0, 100, 1),
                "",
            ));
        }
        rows
    }
}

fn after(milliseconds: i32) -> Instant {
    Instant::now() + Duration::from_millis(u64::try_from(milliseconds).unwrap_or(0))
}

impl Device for KeyboardDevice {
    fn tile(&self) -> Tile {
        Tile {
            name: self.keyboard.display_name().to_owned(),
            kind: Kind::Keyboard,
            ready: self.ready,
            battery: self
                .keyboard
                .has_battery()
                .then_some((self.battery, self.charging)),
        }
    }

    fn page(&self, context: &Context) -> Page {
        let mut rows = Vec::new();
        let mut names = vec![String::from("Default")];
        names.extend((1..PROFILE_COUNT).map(|index| format!("{{Profile}} {index}")));
        rows.push(Row::combo(
            "profile",
            "{Profile}",
            Some(self.profile),
            names,
        ));
        rows.extend(self.lighting_rows(context));
        let settings = self.settings(context);
        let shown = |cell: &Cell| match settings.mode {
            KeyboardLightingMode::Direct => self
                .colors
                .get(cell.led)
                .map_or(0x808080, |value| color(*value)),
            mode if self.keyboard.supports_color(mode) => color(settings.color),
            _ => 0x808080,
        };
        let keys = self
            .cells
            .iter()
            .filter(|_| self.keyboard.has_per_key_rgb())
            .map(|cell| Key {
                legend: cell.legend.clone(),
                x: cell.x,
                y: cell.y,
                width: cell.width,
                height: cell.height,
                rgb: shown(cell),
                bound: cell
                    .code
                    .is_some_and(|code| self.binding(code, context) != 0),
                tip: format!("{} (LED {})", cell.name, cell.led),
            })
            .collect();
        Page {
            title: self.keyboard.display_name().to_owned(),
            battery: self.tile().battery,
            rows,
            keys,
            selected_key: self.selected,
            below: self.below_rows(context),
            ..Page::default()
        }
    }

    fn attach(&mut self, context: &Context) {
        if self.oled("clock", context) == Some(1) {
            self.set_clock(true, context);
        }
    }

    fn synchronize(&mut self, context: &Context) {
        if self.keyboard.has_battery() {
            self.read_battery(context);
        }
        if !self.keyboard.has_battery() || self.model() == KeyboardModel::ClaymoreIi {
            self.ready = !self.gone;
        }
    }

    fn connected(&mut self, context: &Context) {
        let request = self.keyboard.multi_layout_request();
        let layout = self
            .exchange(&request)
            .and_then(|response| Keyboard::parse_multi_layout(&response));
        if let Some(layout) = layout {
            self.multi_layout = i32::from(layout);
            self.arrange();
        }
        self.read_profile(context);
        self.load_colors(context);
        if context.store.is("keyboard_aura_sync") {
            self.sync_aura(context);
        } else if self.transient(context) {
            self.apply_stored(context);
        }
    }

    fn read_battery(&mut self, _: &Context) {
        let Some(request) = self.keyboard.battery_request() else {
            return;
        };
        let Some(response) = self.exchange(&request) else {
            return;
        };
        match self.keyboard.parse_battery(&response) {
            Some(state) => {
                self.battery = i32::from(state.battery);
                self.charging = state.charging;
                self.power_off = state.power_off.unwrap_or(self.power_off);
                self.ready = true;
            }
            None => {
                (self.battery, self.charging, self.ready) = (-1, false, false);
            }
        }
    }

    fn opened(&mut self, context: &Context) {
        self.read_profile(context);
        self.load(context);
        self.reset_paint(context);
    }

    fn closed(&mut self, context: &Context) {
        if std::mem::take(&mut self.changed) {
            self.store_colors(context);
            self.save();
        }
    }

    fn set(&mut self, id: &str, value: i32, context: &Context) {
        let index = usize::try_from(value).unwrap_or(0);
        match id {
            "profile" => self.pick_profile(index, context),
            "aura-sync" => {
                context.store.set_int("keyboard_aura_sync", value);
                if value == 1 {
                    self.sync_aura(context);
                } else {
                    self.change(context, |_| {});
                }
            }
            "light-mode" => {
                if let Some(mode) = self.keyboard.supported_lighting_modes().get(index).copied() {
                    self.change(context, |settings| settings.mode = mode);
                }
            }
            "light-speed" => {
                self.change(context, |settings| {
                    settings.speed = AuraSpeed::from_config(value)
                });
            }
            "light-color" => {
                self.change(context, |settings| settings.color = Rgb::from_argb(value));
            }
            "light-color2" => {
                self.change(context, |settings| settings.color2 = Rgb::from_argb(value));
            }
            "light-color3" => {
                self.change(context, |settings| settings.color3 = Rgb::from_argb(value));
            }
            "light-brightness" => self.change_brightness(value, context),
            "paint" => self.paint = Rgb::from_argb(value),
            "palette" => {
                if let Some(value) = PALETTE.get(index) {
                    self.paint = Rgb::from_argb(*value);
                }
            }
            "fill" if self.paintable(context) => {
                self.colors.fill(self.paint);
                self.write_colors(context);
            }
            "key" => self.click(index, context),
            // 源码把窗口关掉再打开。
            "test-layout" if self.port.test() => {
                let picked = index.checked_sub(1);
                self.closed(context);
                self.forced_layout =
                    picked.and_then(|index| Self::test_layouts().get(index).copied());
                self.arrange();
                self.opened(context);
            }
            "bind" => self.bind(value, context),
            "bind-reset" => self.reset_bindings(context),
            "power-off" => {
                let power_off = if value >= 5 { NEVER } else { value as u8 };
                self.set_energy(self.low_battery(context), power_off, context);
            }
            "low-battery" => self.set_energy(value, self.power_off, context),
            "oled-mode" => self.pick_oled(value, context),
            "oled-brightness" => {
                let packet = self.keyboard.oled_brightness_packet(value);
                if packet.is_some_and(|packet| self.exchange(&packet).is_some()) {
                    self.set_oled("brightness", value, context);
                }
            }
            _ => {}
        }
    }

    fn set_text(&mut self, id: &str, text: &str, context: &Context) {
        let slot = id
            .strip_prefix("launch-")
            .and_then(|slot| slot.parse().ok());
        if let Some(slot) = slot {
            context.store.set_text(&launch_key(slot), text);
        }
    }

    fn woke(&mut self, context: &Context) {
        if self.transient(context) && !context.store.is("keyboard_aura_sync") {
            self.apply_stored(context);
        }
    }

    fn restore(&mut self, context: &Context) {
        if self.model() == KeyboardModel::StrixScopeIi {
            self.woke(context);
        }
    }

    fn sync_aura(&mut self, context: &Context) {
        let stored = self.stored(context);
        let plan = self.keyboard.sync_from_laptop_aura_plan(
            Self::laptop(context),
            stored.brightness,
            stored.color3,
        );
        self.run(Some(plan), context);
    }

    fn stream(&mut self, rgb: i32, context: &Context) {
        if self.gone || !self.ready {
            return;
        }
        let mut packet = self.keyboard.build_aura_packet(
            KeyboardLightingMode::Static,
            Rgb::from_argb(rgb),
            Rgb::BLACK,
            self.stored(context).color3,
            AuraSpeed::Normal,
            self.stored(context).brightness,
        );
        packet.resize(self.keyboard.packet_size(), 0);
        let _ = self.port.write(&packet);
    }

    fn event(&mut self, report: &[u8], context: &Context) -> bool {
        let Some(profile) = profile_from_event(report, PROFILE_COUNT, self.profile) else {
            return false;
        };
        self.remember_profile(profile, context);
        self.load(context);
        true
    }

    fn frame(&mut self, context: &Context) -> Option<Vec<i32>> {
        let settings = self.settings(context);
        if !self.keyboard.has_per_key_rgb()
            || self.cells.is_empty()
            || matches!(
                settings.mode,
                KeyboardLightingMode::Static | KeyboardLightingMode::Direct
            )
        {
            return None;
        }
        let background = if self.keyboard.supports_color3(settings.mode) {
            settings.color3
        } else {
            Rgb::BLACK
        };
        Some(
            self.preview
                .step(&settings, background, &self.cells, self.size),
        )
    }

    fn due(&self) -> Option<Instant> {
        self.clock.filter(|_| !self.gone)
    }

    fn tick(&mut self, context: &Context) {
        let (now, pattern) = (context.now)();
        self.clock = self
            .keyboard
            .oled_clock_tick(now, &pattern)
            .map(|(packet, delay)| {
                self.exchange(&packet);
                after(delay)
            });
    }

    fn gone(&self) -> bool {
        self.gone
    }
}

fn mix(from: Rgb, to: Rgb, t: f32) -> Rgb {
    let part = |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * t) as u8;
    Rgb {
        r: part(from.r, to.r),
        g: part(from.g, to.g),
        b: part(from.b, to.b),
    }
}

fn hue(value: f32) -> Rgb {
    let h = value.rem_euclid(1.0) * 6.0;
    let f = h.fract();
    let (q, t) = ((255.0 * (1.0 - f)) as u8, (255.0 * f) as u8);
    let (r, g, b) = match h as u8 {
        0 => (255, t, 0),
        1 => (q, 255, 0),
        2 => (0, 255, t),
        3 => (0, q, 255),
        4 => (t, 0, 255),
        _ => (255, 0, q),
    };
    Rgb { r, g, b }
}

impl Preview {
    fn random(&mut self) -> f32 {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 17;
        self.seed ^= self.seed << 5;
        (self.seed >> 8) as f32 / 16_777_216.0
    }

    /// `PreviewTimer_Tick`，每 120 毫秒一次。
    fn step(
        &mut self,
        settings: &LightingSettings,
        background: Rgb,
        cells: &[Cell],
        size: (f32, f32),
    ) -> Vec<i32> {
        use KeyboardLightingMode as Mode;
        let step = match settings.speed {
            AuraSpeed::Slow => 0.02,
            AuraSpeed::Normal => 0.045,
            AuraSpeed::Fast => 0.09,
        };
        self.phase = (self.phase + step) % 1.0;
        let first = settings.color;
        let second = if settings.color2 == Rgb::BLACK {
            first
        } else {
            settings.color2
        };
        let sparkle = matches!(
            settings.mode,
            Mode::Reactive | Mode::StarryNight | Mode::Current | Mode::RainDrop
        );
        if sparkle {
            for (glow, _) in &mut self.glow {
                *glow = (*glow - 0.09).max(0.0);
            }
            let count = if settings.mode == Mode::StarryNight {
                3
            } else {
                1
            };
            for _ in 0..count {
                if self.random() < 0.7 {
                    let index = (self.random() * self.glow.len() as f32) as usize;
                    let color = if self.random() < 0.5 { first } else { second };
                    if let Some(slot) = self.glow.get_mut(index) {
                        *slot = (1.0, color);
                    }
                }
            }
        }
        if settings.mode == Mode::Ripple {
            self.ripple.2 += 0.06;
            if self.ripple.2 > 1.3 {
                self.ripple = (self.random(), self.random(), 0.0);
            }
        }
        let triangle = if self.phase < 0.5 {
            self.phase * 2.0
        } else {
            2.0 - self.phase * 2.0
        };
        cells
            .iter()
            .enumerate()
            .map(|(index, cell)| {
                let x = (cell.x + cell.width / 2.0) / size.0;
                let y = (cell.y + cell.height / 2.0) / size.1;
                color(match settings.mode {
                    Mode::Breathing => mix(settings.color2, first, triangle),
                    Mode::ColorCycle => hue(self.phase),
                    Mode::Wave => hue(self.phase + x),
                    Mode::Quicksand => hue(y - self.phase),
                    Mode::Ripple => {
                        let distance = (x - self.ripple.0).hypot(y - self.ripple.1);
                        let band = (distance - self.ripple.2).abs();
                        let light = if band < 0.12 {
                            0.15 + 0.85 * (1.0 - band / 0.12)
                        } else {
                            0.15
                        };
                        mix(Rgb::BLACK, first, light)
                    }
                    _ if sparkle => {
                        let (glow, spark) = self.glow.get(index).copied().unwrap_or((0.0, first));
                        mix(background, spark, glow)
                    }
                    _ => first,
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::super::fake::{FakePort, context, heads};
    use super::*;
    use std::sync::Mutex;

    type Written = Arc<Mutex<Vec<Vec<u8>>>>;

    /// 档位 3，电量 77%，美式布局。
    fn reply(packet: &[u8]) -> Option<Vec<u8>> {
        let mut answer = vec![0; packet.len()];
        answer[..3].copy_from_slice(&packet[..3]);
        match packet[1..3] {
            [0x12, 0x01] => {
                (answer[6], answer[7], answer[9]) = (77, 2, 1);
                answer[11] = 55;
            }
            [0x12, 0x12] => answer[6] = 17,
            [0x12, 0x00] => (answer[10], answer[11]) = (4, 3),
            _ => {}
        }
        Some(answer)
    }

    fn device(model: KeyboardModel, context: &Context) -> (KeyboardDevice, Written) {
        let port = FakePort::new(reply);
        let written = port.written.clone();
        let device = KeyboardDevice::new(Keyboard::new(model), Box::new(port), context);
        (device, written)
    }

    fn row<'a>(page: &'a Page, id: &str) -> Option<&'a Row> {
        page.rows.iter().chain(&page.below).find(|row| row.id == id)
    }

    fn key(page: &Page, legend: &str) -> i32 {
        page.keys
            .iter()
            .position(|key| key.legend == legend)
            .unwrap() as i32
    }

    #[test]
    fn connecting_reads_the_state_without_writing_lighting() {
        let context = context();
        let (mut keyboard, written) = device(KeyboardModel::AzothWireless, &context);
        keyboard.attach(&context);
        keyboard.synchronize(&context);
        keyboard.connected(&context);
        let sent: Vec<_> = heads(&written, 3).iter().map(|p| p[1..].to_vec()).collect();
        assert_eq!(sent, [[0x12, 0x01], [0x12, 0x12], [0x12, 0x00]]);
        assert_eq!(keyboard.tile().battery, Some((77, true)));
        let page = keyboard.page(&context);
        assert_eq!(row(&page, "profile").unwrap().value, 3);
        assert_eq!(row(&page, "power-off").unwrap().value, 2);
        assert!(page.keys.len() > 60);
    }

    #[test]
    fn no_answer_only_drops_a_keyboard_that_windows_no_longer_lists() {
        struct Silent(bool);
        impl Port for Silent {
            fn write(&mut self, _: &[u8]) -> Result<(), super::super::Gone> {
                Err(super::super::Gone)
            }
            fn read(&mut self, _: &mut [u8], _: u8) -> Result<usize, super::super::Gone> {
                Ok(0)
            }
            fn drain(&mut self, _: usize) {}
            fn present(&self) -> bool {
                self.0
            }
        }
        let context = context();
        for present in [true, false] {
            let keyboard = Keyboard::new(KeyboardModel::Azoth);
            let mut keyboard = KeyboardDevice::new(keyboard, Box::new(Silent(present)), &context);
            keyboard.read_battery(&context);
            assert_eq!(keyboard.gone(), !present);
        }
    }

    #[test]
    fn the_paint_colour_survives_a_profile_change_but_not_reopening() {
        let context = context();
        let (mut keyboard, _) = device(KeyboardModel::StrixScopeIi, &context);
        keyboard.opened(&context);
        keyboard.set("paint", 0x12_3456, &context);
        keyboard.set("profile", 1, &context);
        assert_eq!(color(keyboard.paint), 0x12_3456);
        keyboard.opened(&context);
        assert_eq!(color(keyboard.paint), 0xff_0000);
    }

    #[test]
    fn a_lighting_change_is_stored_applied_and_saved() {
        let context = context();
        let (mut keyboard, written) = device(KeyboardModel::StrixScopeIi, &context);
        keyboard.set("light-color", 0x102030, &context);
        let sent = heads(&written, 13);
        assert_eq!(sent.len(), 2);
        assert_eq!(sent[0][1..3], [0x51, 0x2c]);
        assert_eq!(sent[0][10..], [0x10, 0x20, 0x30]);
        assert_eq!(sent[1][1..3], [0x50, 0x55]);
        let color = context.store.int("kb_StrixScopeII_p0_color").unwrap();
        assert_eq!(color as u32, 0xff10_2030);
        // 关窗时再存一次，之后不重复。
        keyboard.closed(&context);
        keyboard.closed(&context);
        assert_eq!(heads(&written, 3).len(), 1);
    }

    #[test]
    fn keys_are_painted_only_in_the_custom_effect() {
        let context = context();
        let (mut keyboard, written) = device(KeyboardModel::StrixScopeIi, &context);
        let q = key(&keyboard.page(&context), "Q");
        keyboard.set("palette", 6, &context);
        keyboard.set("key", q, &context);
        assert!(heads(&written, 3).is_empty());
        let direct = keyboard.keyboard.supported_lighting_modes().len() as i32 - 1;
        keyboard.set("light-mode", direct, &context);
        heads(&written, 3);
        keyboard.set("key", q, &context);
        assert_eq!(heads(&written, 3)[0][1..], [0xc0, 0x81]);
        assert_eq!(keyboard.page(&context).keys[q as usize].rgb, 0x00ff00);
        keyboard.closed(&context);
        let (reopened, _) = device(KeyboardModel::StrixScopeIi, &context);
        assert_eq!(reopened.page(&context).keys[q as usize].rgb, 0x00ff00);
        assert!(reopened.transient(&context));
    }

    #[test]
    fn a_key_is_bound_to_a_program_and_reset() {
        let context = context();
        let (mut keyboard, written) = device(KeyboardModel::StrixScopeIi, &context);
        let q = key(&keyboard.page(&context), "Q");
        keyboard.set("key", q, &context);
        let page = keyboard.page(&context);
        let launch = row(&page, "bind").unwrap().options.len() as i32 - 4;
        keyboard.set("bind", launch, &context);
        let sent = heads(&written, 6);
        assert_eq!(sent[0][1..5], [0x51, 0x18, 2, 0]);
        assert_eq!(sent.last().unwrap()[1..3], [0x50, 0x55]);
        keyboard.set_text("launch-0", "notepad", &context);
        let page = keyboard.page(&context);
        assert!(page.keys[q as usize].bound);
        assert_eq!(row(&page, "launch-0").unwrap().text, "notepad");
        keyboard.set("bind-reset", 0, &context);
        assert_eq!(heads(&written, 3).len(), 2);
        assert!(!keyboard.page(&context).keys[q as usize].bound);
    }

    #[test]
    fn the_clock_is_refreshed_after_the_next_minute() {
        let context = context();
        let (mut keyboard, written) = device(KeyboardModel::Azoth, &context);
        let page = keyboard.page(&context);
        let clock = row(&page, "oled-mode").unwrap().options.len() as i32 - 1;
        keyboard.set("oled-mode", clock, &context);
        assert_eq!(
            heads(&written, 12)[0][1..],
            [0x63, 0, 0, 0, 0, 0xea, 7, 12, 22, 15, 4]
        );
        let wait = keyboard.due().unwrap() - Instant::now();
        assert!(wait > Duration::from_secs(29) && wait < Duration::from_secs(31));
        keyboard.tick(&context);
        assert_eq!(heads(&written, 2)[0][1], 0x63);
        keyboard.set("oled-mode", 0, &context);
        assert!(keyboard.due().is_none());
    }

    #[test]
    fn every_model_builds_a_window() {
        let context = context();
        for id in 0x1700..0x1e00 {
            for model in Keyboard::models_for_product_id(id) {
                let (mut keyboard, _) = device(model, &context);
                keyboard.synchronize(&context);
                keyboard.connected(&context);
                keyboard.opened(&context);
                let page = keyboard.page(&context);
                assert!(!page.rows.is_empty());
                assert_eq!(page.keys.is_empty(), !keyboard.keyboard.has_per_key_rgb());
                for mode in 0..keyboard.keyboard.supported_lighting_modes().len() {
                    keyboard.set("light-mode", mode as i32, &context);
                    if let Some(colors) = keyboard.frame(&context) {
                        assert_eq!(colors.len(), page.keys.len());
                    }
                }
            }
        }
    }
}
