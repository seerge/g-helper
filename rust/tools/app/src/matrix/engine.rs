//! `AniMatrixControl` 和 `AnimeMatrixDevice`：选定的画面怎样变成报文，以及设置窗口的操作。
//! 不依赖 Windows，文字和图片由 `Painter` 画。

use super::clock::{Culture, Now, format};
use super::page::{DIM_LEVELS, MODES, SlashFlags, matrix_page, slash_page};
use crate::peripherals::store::Store;
use crate::peripherals::{Gone, Page, Port, bus};
use asus_planner::matrix::anime::{
    Frame, Frames, Layout, LitPixel, battery_geometry, built_in, hit_test_text, picture_geometry,
    scroll_text, still_text, text_pixels, text_prefix, text_raster_plan,
};
use asus_planner::matrix::policy::{
    AUDIO, AUDIO_BANDS, AudioFrame, AudioState, AudioTarget, BatteryTick, CLOCK, ClockContent,
    DEFAULT_DATE_FORMAT, DEFAULT_TIME_FORMAT, Device, MatrixConfig, MatrixStep, MatrixTick,
    PICTURE, PictureStep, SlashConfig, SlashReplies, SlashStep, TEXT, battery_auto_reapply,
    battery_tick, clock_date_format, clock_lines, clock_time_format, lid_reapply, matrix_tick,
    picture_frame_delay, process_picture, set_matrix, set_slash,
};
use asus_planner::matrix::slash::{self, Slash, mode_code, record_flag, record_update};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

/// 每行从左到右的 RGB。
pub type Raster = Vec<Vec<[u8; 3]>>;

/// `DebounceTimer`：停止输入半秒后才套用。
const TYPING: Duration = Duration::from_millis(500);
const SCROLL_MS: u32 = 100;
/// 这么多帧的动图在拖动时停在一帧。
const LONG_PICTURE: usize = 60;
const BRIGHTNESS_LEVELS: i32 = 4;

/// 一张图片，可能有多帧。
pub trait Image {
    fn size(&self) -> (i32, i32);
    fn frames(&self) -> usize;
    fn select(&self, frame: usize);
    /// 各帧的间隔，每帧四个字节，单位是百分之一秒。
    fn delays(&self) -> Option<Vec<u8>>;
    /// 把当前的一帧画进 `canvas` 大小的画布。
    fn draw(&self, canvas: (i32, i32), place: [f32; 4], quality: i32) -> Option<Raster>;
}

pub trait Painter {
    /// 有没有 ROG 的点阵字体。
    fn has_font(&self) -> bool;
    /// 字体下载好了，重新查找。
    fn find_font(&mut self);
    /// `DrawTextBitmap`：`y` 是文字的上缘，字体名称为空时用默认的。
    fn text(&self, text: &str, name: &str, size: f32, height: i32, y: f32) -> Option<Raster>;
    fn open(&self, path: &str) -> Option<Box<dyn Image>>;
}

/// 每次用到时重新读取的系统状态。
pub trait System {
    fn now(&self) -> Now;
    fn culture(&self) -> &dyn Culture;
    fn plugged_in(&self) -> bool;
    fn battery(&self) -> Option<u8>;
    fn charge_limit(&self) -> i32;
}

/// 处理完一件事之后要告诉界面的内容。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    /// 预览图变了。
    Preview,
    /// 主窗口上的亮度或画面变了。
    State,
    /// 还没有选过图片，要打开文件对话框。
    Choose,
    /// 画面自己换了，开着的窗口要换到它的那一页（`VisualiseMode`）。
    Page,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DragPhase {
    Start,
    Move,
    End,
}

struct Drag {
    line: usize,
    base: (i32, i32),
    moved: (i32, i32),
    from: (f32, f32),
    /// 动图边拖边放：下一帧的编号、时间和间隔。
    animation: Option<(usize, Instant, Duration)>,
}

pub struct Engine {
    pub device: Device,
    port: Box<dyn Port>,
    painter: Box<dyn Painter>,
    system: Box<dyn System>,
    store: Store,
    frame: Frame,
    frames: Frames,
    display_on: bool,
    timer: Option<(Instant, Duration)>,
    battery_timer: Option<(Instant, Duration)>,
    audio: AudioState,
    target: Option<AudioTarget>,
    lid_closed: bool,
    open: bool,
    /// 窗口打开时留着的图片，拖动时用。
    picture: Option<(String, Box<dyn Image>)>,
    drag: Option<Drag>,
    /// 文字框里输入过的，关上窗口之前一直留着。输入停下来以后才保存，不成立的格式不保存。
    typed: BTreeMap<String, String>,
    text_due: Option<Instant>,
    clock_due: Option<Instant>,
    flags: SlashFlags,
    pub events: Vec<Event>,
}

/// 两行文字的设置，其余的文字框是时钟的格式。
fn is_line(id: &str) -> bool {
    id.starts_with("matrix_text")
}

impl Engine {
    pub fn new(
        device: Device,
        port: Box<dyn Port>,
        painter: Box<dyn Painter>,
        system: Box<dyn System>,
        store: Store,
    ) -> Self {
        let layout = match device {
            Device::Matrix(layout) => layout,
            Device::Slash(_) => Layout::new(asus_planner::matrix::anime::Model::Ga402),
        };
        Self {
            device,
            port,
            painter,
            system,
            store,
            frame: Frame::new(layout),
            frames: Frames::default(),
            display_on: true,
            timer: None,
            battery_timer: None,
            audio: AudioState::default(),
            target: None,
            lid_closed: false,
            open: false,
            picture: None,
            drag: None,
            typed: BTreeMap::new(),
            text_due: None,
            clock_due: None,
            flags: SlashFlags::default(),
            events: Vec::new(),
        }
    }

    fn int(&self, key: &str) -> i32 {
        self.store.int(key).unwrap_or(0)
    }

    fn mode(&self) -> i32 {
        self.int("matrix_running")
    }

    fn layout(&self) -> Option<Layout> {
        match self.device {
            Device::Matrix(layout) => Some(layout),
            Device::Slash(_) => None,
        }
    }

    fn slash(&self) -> Option<Slash> {
        match self.device {
            Device::Slash(slash) => Some(slash),
            Device::Matrix(_) => None,
        }
    }

    /// 要不要系统正在播放的声音。
    pub fn listens(&self) -> bool {
        self.target.is_some()
    }

    fn event(&mut self, event: Event) {
        if !self.events.contains(&event) {
            self.events.push(event);
        }
    }

    // 套用

    /// `SetDevice`。
    pub fn apply(&mut self, wake: bool) {
        let result = match self.device {
            Device::Matrix(_) => self.apply_matrix(wake),
            Device::Slash(slash) => self.apply_slash(slash, wake),
        };
        if result.is_err() {
            note("matrix: the device refused a report");
        }
    }

    /// `SetAutoModes`：换电源时源码只重写 AniMe，Slash 由设备自己处理。
    pub fn apply_auto(&mut self, power_changed: bool) {
        if !power_changed || self.layout().is_some() {
            self.apply(true);
        }
    }

    pub fn set_lid(&mut self, closed: bool) {
        self.lid_closed = closed;
        self.lid_mode(false);
    }

    /// `SetLidMode`。
    fn lid_mode(&mut self, force: bool) {
        if lid_reapply(Some(self.device), self.store.is("matrix_lid"), force) {
            self.apply(true);
        }
    }

    fn config(&self) -> MatrixConfig {
        MatrixConfig {
            brightness: self.int("matrix_brightness"),
            mode: self.mode(),
            auto: self.store.is("matrix_auto"),
            ac_online: self.system.plugged_in(),
            lid_gate: self.store.is("matrix_lid"),
            lid_closed: self.lid_closed,
            preview: self.open,
            sleeping: self.store.int("matrix_sleep"),
            shutdown: self.store.int("matrix_shutdown"),
            startup: self.store.int("matrix_startup"),
        }
    }

    fn apply_matrix(&mut self, wake: bool) -> Result<(), Gone> {
        let config = self.config();
        self.display_on = !config.gated();
        for step in set_matrix(config, wake, true) {
            match step {
                MatrixStep::StopTimer => self.timer = None,
                MatrixStep::StopAudio => self.target = None,
                MatrixStep::ClearFrames => self.frames.clear(),
                MatrixStep::Report(report) => self.port.set_feature(&*report)?,
                MatrixStep::Picture => self.set_picture(),
                MatrixStep::ClockTimer(interval) => self.start_timer(interval),
                MatrixStep::StartAudio => {
                    let Some(layout) = self.layout() else { break };
                    self.audio.clear_slices();
                    let mode = self.int("matrix_audio_mode");
                    self.target = Some(AudioTarget::matrix(layout, mode));
                }
                MatrixStep::Text => self.set_text(),
            }
        }
        Ok(())
    }

    fn apply_slash(&mut self, device: Slash, wake: bool) -> Result<(), Gone> {
        let _bus = bus();
        let custom = self.store.text("slash_custom");
        let config = SlashConfig {
            brightness: self.int("matrix_brightness"),
            mode: self.mode(),
            interval: self.int("matrix_interval"),
            custom: custom.as_deref(),
        };
        let mut replies = SlashReplies::default();
        let mut index = 0;
        loop {
            // 后面的步骤由前面读到的内容决定。
            let steps = set_slash(device, config, wake, true, replies);
            let Some(step) = steps.into_iter().nth(index) else {
                return Ok(());
            };
            index += 1;
            match step {
                SlashStep::StopAudio => self.target = None,
                SlashStep::Send(report) => self.port.set_feature(&report)?,
                SlashStep::Read(query) => {
                    let reply = self.read(&query)?;
                    if config.mode == slash::DARK {
                        replies.dark = Some(reply);
                    } else {
                        replies.mode = Some(reply);
                    }
                }
                SlashStep::StartBatteryTimer(interval) => {
                    let interval = Duration::from_millis(interval.into());
                    self.battery_timer = Some((Instant::now() + interval, interval));
                }
                SlashStep::BatteryTick => self.battery_tick(device)?,
                SlashStep::StartAudio { mode, brightness } => {
                    self.target = Some(AudioTarget::Slash {
                        device,
                        mode,
                        brightness,
                    });
                }
            }
        }
    }

    fn read(&mut self, query: &slash::Report) -> Result<slash::Report, Gone> {
        let reply = self.port.get_feature(query)?;
        reply.try_into().map_err(|_| Gone)
    }

    /// `SlashTimer_tick`。
    fn battery_tick(&mut self, device: Slash) -> Result<(), Gone> {
        let brightness = self.int("matrix_brightness");
        let (percent, limit) = (self.system.battery(), self.system.charge_limit());
        match battery_tick(Some(device), self.mode(), brightness, percent, Some(limit)) {
            BatteryTick::StopTimer => self.battery_timer = None,
            BatteryTick::Update(reports) => {
                for report in *reports {
                    self.port.set_feature(&report)?;
                }
            }
            BatteryTick::NoDevice | BatteryTick::InvalidReading => {}
        }
        Ok(())
    }

    fn start_timer(&mut self, interval: u32) {
        let interval = Duration::from_millis(interval.into());
        self.timer = Some((Instant::now() + interval, interval));
    }

    /// 下一次要调用 `tick` 的时间。
    pub fn due(&self) -> Option<Instant> {
        let drag = self.drag.as_ref().and_then(|drag| drag.animation);
        [
            self.timer.map(|(due, _)| due),
            self.battery_timer.map(|(due, _)| due),
            self.text_due,
            self.clock_due,
            drag.map(|(_, due, _)| due),
        ]
        .into_iter()
        .flatten()
        .min()
    }

    pub fn tick(&mut self, now: Instant) {
        if let Some((due, interval)) = self.timer
            && due <= now
        {
            // 电脑睡过一段时间后不补放错过的帧。
            self.timer = Some(((due + interval).max(now), interval));
            match matrix_tick(self.mode()) {
                MatrixTick::NextFrame => {
                    if let Some(frame) = self.frames.next_frame() {
                        self.frame = frame.clone();
                        self.present();
                    }
                }
                MatrixTick::Clock => self.present_clock(None),
                MatrixTick::None => {}
            }
        }
        if let Some((due, interval)) = self.battery_timer
            && due <= now
            && let Some(slash) = self.slash()
        {
            self.battery_timer = Some((now + interval, interval));
            let _bus = bus();
            let _ = self.battery_tick(slash);
        }
        if self.text_due.is_some_and(|due| due <= now) {
            self.apply_text();
        }
        if self.clock_due.is_some_and(|due| due <= now) {
            self.apply_clock();
        }
        if let Some(drag) = &mut self.drag
            && let Some((frame, due, interval)) = drag.animation
            && due <= now
        {
            drag.animation = Some((frame + 1, now + interval, interval));
            if let Some((_, image)) = &self.picture {
                image.select(frame % image.frames());
            }
            self.show_dragged();
        }
    }

    /// G-Helper 启动了：停下所有会自己写设备的动画。
    pub fn halt(&mut self) {
        self.timer = None;
        self.battery_timer = None;
        self.target = None;
        self.drag = None;
        (self.text_due, self.clock_due) = (None, None);
    }

    // 画面

    /// `Present`：显示关着时只更新预览。
    fn present(&mut self) {
        for report in self.frame.present(self.display_on) {
            if self.port.set_feature(&report).is_err() {
                note("matrix: a frame was not accepted");
                break;
            }
        }
        self.preview();
    }

    fn preview(&mut self) {
        if self.open {
            self.event(Event::Preview);
        }
    }

    /// 声音的一帧频谱。
    pub fn hear(&mut self, magnitudes: &[f64], now_ms: i64) {
        let Some(target) = self.target else { return };
        let Some(bands) = magnitudes.first_chunk::<AUDIO_BANDS>() else {
            return;
        };
        match self.audio.sample(now_ms, *bands, target) {
            Some(AudioFrame::Matrix(frame)) => {
                self.frame = frame;
                self.present();
            }
            Some(AudioFrame::Slash(report)) => {
                let _bus = bus();
                let _ = self.port.set_feature(&report);
            }
            None => {}
        }
    }

    /// `SetMatrixPicture`。
    fn set_picture(&mut self) {
        self.timer = None;
        self.target = None;
        let Some(path) = self.store.text("matrix_picture") else {
            return;
        };
        if self.process_picture(&path).is_none() {
            note(&format!("matrix picture could not be shown: {path}"));
            return;
        }
        if self.open {
            self.load(path);
        }
    }

    fn process_picture(&mut self, path: &str) -> Option<()> {
        let image = self.painter.open(path)?;
        let speed = self.store.int("matrix_speed");
        let frames = image.frames();
        let pan = (self.int("matrix_x"), self.int("matrix_y"));
        for step in process_picture(frames, speed, image.delays().as_deref()) {
            match step {
                PictureStep::DisableAnimation => self.port.set_feature(&built_in(false)).ok()?,
                PictureStep::ClearFrames => self.frames.clear(),
                PictureStep::Generate(index) => {
                    if frames > 1 {
                        image.select(index);
                    }
                    self.frame = self.picture_frame(image.as_ref(), pan)?;
                }
                PictureStep::AddFrame => self.frames.add(&self.frame),
                PictureStep::Present => self.present(),
                PictureStep::StartTimer(interval) => {
                    self.start_timer(u32::try_from(interval).ok()?);
                }
            }
        }
        Some(())
    }

    /// `GeneratePictureFrame`。
    fn picture_frame(&self, image: &dyn Image, pan: (i32, i32)) -> Option<Frame> {
        let layout = self.layout()?;
        let get = |key: &str, default: i32| self.store.int(key).unwrap_or(default);
        let zoom = get("matrix_zoom", 100) as f32;
        let diagonal = get("matrix_rotation", 0) != 0;
        let shape = picture_geometry(layout, image.size(), zoom, pan, diagonal)?;
        let raster = image.draw(shape.canvas, shape.rectangle, get("matrix_quality", 0))?;
        let mut frame = Frame::new(layout);
        let (contrast, gamma) = (get("matrix_contrast", 100), get("matrix_gamma", 0));
        frame.apply_rgb(&raster, shape.placement, contrast, gamma);
        Some(frame)
    }

    /// `VisualiseMatrix`：为拖动留一份图片。
    fn load(&mut self, path: String) {
        if self
            .picture
            .as_ref()
            .is_none_or(|(known, _)| *known != path)
        {
            self.picture = self.painter.open(&path).map(|image| (path, image));
        }
        self.preview();
    }

    /// 两行文字亮着的点和宽度。
    fn text_lines(&self) -> ([Vec<LitPixel>; 2], [i32; 2]) {
        let mut lines = [Vec::new(), Vec::new()];
        let mut widths = [0; 2];
        let Some(layout) = self.layout() else {
            return (lines, widths);
        };
        let second = self.store.text("matrix_text2").unwrap_or_default();
        let second = Some((second.as_str(), self.store.int("matrix_text2_size")));
        for line in 1..=2 {
            let prefix = text_prefix(line);
            let text = self.store.text(prefix);
            let get = |name: &str| self.store.int(&format!("{prefix}_{name}"));
            let plan = text_raster_plan(
                layout,
                line,
                text.as_deref(),
                get("size"),
                get("font"),
                second,
            );
            let raster = plan.and_then(|plan| {
                let size = plan.nominal_size as f32;
                self.painter
                    .text(plan.text, plan.font, size, plan.height, plan.baseline_y)
            });
            if let Some(raster) = raster {
                widths[line - 1] = raster.first().map_or(0, Vec::len) as i32;
                lines[line - 1] = text_pixels(&raster);
            }
        }
        (lines, widths)
    }

    fn offset(&self, prefix: &str) -> (i32, i32) {
        let get = |axis: &str| self.int(&format!("{prefix}_{axis}"));
        (get("x"), get("y"))
    }

    fn text_offsets(&self) -> [(i32, i32); 2] {
        [1, 2].map(|line| self.offset(text_prefix(line)))
    }

    /// `PresentText`。
    fn present_text(&mut self, drag: Option<(usize, i32, i32)>) {
        let Some(layout) = self.layout() else { return };
        let flip = self.store.is("matrix_flip");
        let (lines, _) = self.text_lines();
        self.frame = still_text(layout, lines, self.text_offsets(), flip, drag);
        self.present();
    }

    /// `SetText`。
    fn set_text(&mut self) {
        let Some(layout) = self.layout() else { return };
        let index = self.frames.index();
        self.frames.clear();
        if !self.store.is("matrix_text_running") {
            return self.present_text(None);
        }
        let (lines, widths) = self.text_lines();
        let flip = self.store.is("matrix_flip");
        match scroll_text(layout, lines, widths, self.text_offsets(), flip, index) {
            Some(frames) => {
                self.frames = frames;
                self.start_timer(SCROLL_MS);
            }
            None => {
                self.frame.clear();
                self.present();
            }
        }
    }

    /// `SetMatrixText`、`SetMatrixClock`：窗口里改了内容后重新开始。
    fn restart(&mut self, text: bool) {
        self.target = None;
        if text {
            self.timer = None;
        } else {
            self.frames.clear();
        }
        if self.port.set_feature(&built_in(false)).is_err() {
            return note("matrix: the device refused a report");
        }
        if text {
            self.set_text();
        } else {
            self.start_timer(1000);
        }
    }

    /// `PresentClock`。
    fn present_clock(&mut self, offset: Option<(i32, i32)>) {
        let Some(layout) = self.layout() else { return };
        let offset = offset.unwrap_or_else(|| self.offset("matrix_clock"));
        let (now, font) = (self.system.now(), self.painter.has_font());
        let battery = self.store.is("matrix_clock_battery");
        let height = layout.rows - layout.full_rows;
        let mut lit = Vec::new();
        for line in clock_lines(layout.model, battery, font) {
            let written = |pattern: &str, default: &str| {
                let culture = self.system.culture();
                format(pattern, &now, culture)
                    .or_else(|| format(default, &now, culture))
                    .unwrap_or_default()
            };
            let charge = i32::from(self.system.battery().unwrap_or(0));
            let text = match line.content {
                ClockContent::Time => {
                    let saved = self.store.text("matrix_time");
                    let pattern = clock_time_format(saved.as_deref(), now.second as u8, font);
                    written(&pattern, DEFAULT_TIME_FORMAT)
                }
                ClockContent::Date => {
                    let saved = self.store.text("matrix_date");
                    written(clock_date_format(saved.as_deref()), DEFAULT_DATE_FORMAT)
                }
                ClockContent::Battery => charge.to_string(),
            };
            let y = height as f32 - line.size * 1.25 - line.bottom;
            if let Some(raster) = self.painter.text(&text, "", line.size, height, y) {
                lit.extend(match line.content {
                    ClockContent::Battery => with_battery(&raster, charge),
                    _ => text_pixels(&raster),
                });
            }
        }
        let flip = self.store.is("matrix_flip");
        self.frame = still_text(layout, [lit, Vec::new()], [offset, (0, 0)], flip, None);
        self.present();
    }

    // 设置窗口

    pub fn page(&self) -> Page {
        let mut page = match self.device {
            Device::Matrix(layout) => matrix_page(&self.store, layout),
            Device::Slash(_) => slash_page(&self.store, self.flags),
        };
        for row in &mut page.below {
            if let Some(typed) = self.typed.get(&row.id) {
                row.text.clone_from(typed);
            }
        }
        page
    }

    /// 窗口打开。返回 true 时应该去下载字体。
    pub fn opened(&mut self) -> bool {
        self.open = true;
        if self.slash().is_some() {
            self.load_flags();
            return false;
        }
        if self.config().gated() {
            self.apply(false);
        } else if self.mode() == PICTURE
            && let Some(path) = self.store.text("matrix_picture")
        {
            self.load(path);
        }
        self.preview();
        !self.painter.has_font()
    }

    pub fn font_ready(&mut self) {
        self.painter.find_font();
        if self.open {
            self.apply(false);
        }
    }

    pub fn closed(&mut self) {
        self.open = false;
        self.picture = None;
        self.drag = None;
        self.typed.clear();
        (self.text_due, self.clock_due) = (None, None);
        self.events.clear();
        if self.layout().is_some() && self.config().gated() {
            self.apply(false);
        }
    }

    /// `SetMatrixRunning`。
    fn set_running(&mut self, mode: i32) {
        self.store.set_int("matrix_running", mode);
        self.apply(false);
        self.event(Event::State);
        self.preview();
    }

    /// `ApplyPicture`。
    fn apply_picture(&mut self) {
        if self.store.text("matrix_picture").is_none() {
            return;
        }
        if self.mode() == PICTURE {
            self.set_picture();
        } else {
            self.set_running(PICTURE);
        }
    }

    fn apply_text(&mut self) {
        self.text_due = None;
        for (key, text) in self.typed.iter().filter(|(key, _)| is_line(key)) {
            self.store.set_text(key, text);
        }
        if self.mode() == TEXT {
            self.restart(true);
        } else {
            self.set_running(TEXT);
            self.event(Event::Page);
        }
    }

    /// `ApplyClock`：只保存能用的格式。
    fn apply_clock(&mut self) {
        self.clock_due = None;
        for (key, text) in self.typed.iter().filter(|(key, _)| !is_line(key)) {
            if format(text, &self.system.now(), self.system.culture()).is_some() {
                self.store.set_text(key, text);
            }
        }
        self.present_clock(None);
    }

    /// `OpenMatrixPicture` 选好了文件。
    pub fn choose(&mut self, path: &str) {
        self.store.set_text("matrix_picture", path);
        self.store.set_int("matrix_running", PICTURE);
        self.set_picture();
        self.event(Event::State);
        self.preview();
    }

    pub fn write(&mut self, id: &str, text: &str) {
        self.typed.insert(id.to_owned(), text.to_owned());
        let due = if is_line(id) {
            &mut self.text_due
        } else {
            &mut self.clock_due
        };
        *due = Some(Instant::now() + TYPING);
    }

    pub fn set(&mut self, id: &str, value: i32) {
        match id {
            "matrix_brightness" => {
                self.store
                    .set_int(id, value.clamp(0, BRIGHTNESS_LEVELS - 1));
                self.apply(false);
                self.event(Event::State);
            }
            "matrix_running" => self.set_running(value),
            _ if self.layout().is_some() => self.set_matrix(id, value),
            _ => {
                if self.set_slash(id, value).is_none() {
                    note(&format!("slash: {id} could not be set"));
                }
            }
        }
    }

    fn set_matrix(&mut self, id: &str, value: i32) {
        match (id, value) {
            ("matrix-mode", index) => {
                let mode = MODES[index.clamp(0, 3) as usize];
                if mode == PICTURE && self.store.text("matrix_picture").is_none() {
                    self.event(Event::Choose);
                } else {
                    self.set_running(mode);
                }
            }
            ("matrix-buttons", 0) => self.event(Event::Choose),
            ("matrix-buttons" | "matrix-reset", _) => self.reset(),
            ("matrix_auto", _) => {
                self.store.set_int(id, value);
                if battery_auto_reapply(Some(self.device)) {
                    self.apply(false);
                }
            }
            ("matrix_lid", _) => {
                self.store.set_int(id, value);
                self.lid_mode(true);
            }
            ("matrix_audio_mode", _) => {
                self.store.set_int(id, value);
                self.set_running(AUDIO);
            }
            ("matrix_clock_battery" | "matrix_flip", _) => {
                self.store.set_int(id, value);
                self.present_clock(None);
            }
            _ => {
                self.store.set_int(id, value);
                if is_line(id) {
                    self.apply_text();
                } else {
                    self.apply_picture();
                }
            }
        }
    }

    fn reset(&mut self) {
        let set = |values: &[(&str, i32)]| {
            let values = values
                .iter()
                .map(|(key, value)| ((*key).to_owned(), *value));
            self.store.set_ints(values.collect());
        };
        match self.store.int("matrix_running").unwrap_or(0) {
            TEXT => {
                set(&[
                    ("matrix_text_x", 0),
                    ("matrix_text_y", 0),
                    ("matrix_text2_x", 0),
                    ("matrix_text2_y", 0),
                    ("matrix_text_size", 15),
                    ("matrix_text2_size", 15),
                ]);
                self.apply_text();
            }
            CLOCK => {
                set(&[
                    ("matrix_clock_x", 0),
                    ("matrix_clock_y", 0),
                    ("matrix_clock_battery", 0),
                ]);
                self.store.set_text("matrix_time", DEFAULT_TIME_FORMAT);
                self.store.set_text("matrix_date", DEFAULT_DATE_FORMAT);
                self.typed.clear();
                self.clock_due = None;
                self.present_clock(None);
            }
            _ => {
                set(&[
                    ("matrix_gamma", 0),
                    ("matrix_contrast", 100),
                    ("matrix_zoom", 100),
                    ("matrix_x", 0),
                    ("matrix_y", 0),
                ]);
                self.apply_picture();
            }
        }
    }

    // 拖动预览图

    /// `point` 是预览图上的位置，宽高各为 1。
    pub fn drag(&mut self, phase: DragPhase, point: (f32, f32)) {
        let Some(layout) = self.layout() else { return };
        let columns = (layout.columns + 1) as f32;
        let rows = (layout.rows + 1) as f32;
        let cell = (point.0 * columns, point.1 * rows);
        match phase {
            DragPhase::Start => self.start_drag(layout, cell),
            DragPhase::Move => self.move_drag(cell),
            DragPhase::End => self.end_drag(),
        }
    }

    fn start_drag(&mut self, layout: Layout, cell: (f32, f32)) {
        let mode = self.mode();
        let even = |(x, y): (i32, i32)| (x, y / 2 * 2);
        let mut drag = Drag {
            line: 0,
            base: (0, 0),
            moved: (0, 0),
            from: cell,
            animation: None,
        };
        match mode {
            TEXT => {
                let (lines, _) = self.text_lines();
                let flip = self.store.is("matrix_flip");
                let point = (cell.0 as i32, cell.1 as i32);
                drag.line = hit_test_text(layout, lines, self.text_offsets(), flip, point);
                drag.base = even(self.offset(text_prefix(drag.line)));
                self.present_text(Some((drag.line, drag.base.0, drag.base.1)));
            }
            CLOCK => drag.base = even(self.offset("matrix_clock")),
            PICTURE => {
                let Some((_, image)) = &self.picture else {
                    return;
                };
                self.frames.clear();
                drag.base = self.offset("matrix");
                if (2..LONG_PICTURE).contains(&image.frames()) {
                    let speed = self.store.int("matrix_speed");
                    let delay = picture_frame_delay(speed, image.delays().as_deref());
                    let interval = Duration::from_millis(delay.unwrap_or(100).max(1) as u64);
                    drag.animation = Some((0, Instant::now() + interval, interval));
                }
            }
            _ => return,
        }
        self.timer = None;
        self.drag = Some(drag);
    }

    fn move_drag(&mut self, cell: (f32, f32)) {
        let mode = self.mode();
        let diagonal = self.int("matrix_rotation") != 0;
        let Some(drag) = &mut self.drag else { return };
        let (columns, rows) = (cell.0 - drag.from.0, cell.1 - drag.from.1);
        let round = |value: f32| value.round_ties_even() as i32;
        let moved = if mode != PICTURE {
            // 各行左右错开，移动奇数行会有锯齿。
            (round(columns), 2 * round(rows / 2.))
        } else if diagonal {
            let x = round(-columns - rows / 2.);
            (x, -x - round(rows))
        } else {
            (round(-columns * 3.), round(-rows))
        };
        if moved != drag.moved {
            drag.moved = moved;
            self.show_dragged();
        }
    }

    fn show_dragged(&mut self) {
        let Some(drag) = &self.drag else { return };
        let (x, y) = (drag.base.0 + drag.moved.0, drag.base.1 + drag.moved.1);
        let line = drag.line;
        match self.mode() {
            TEXT => self.present_text(Some((line, x, y))),
            CLOCK => self.present_clock(Some((x, y))),
            _ => {
                let image = self.picture.as_ref();
                let frame = image.and_then(|(_, image)| self.picture_frame(image.as_ref(), (x, y)));
                if let Some(frame) = frame {
                    self.frame = frame;
                    self.preview();
                }
            }
        }
    }

    fn end_drag(&mut self) {
        let Some(drag) = self.drag.take() else { return };
        let mode = self.mode();
        let prefix = match mode {
            TEXT => text_prefix(drag.line),
            CLOCK => "matrix_clock",
            _ => "matrix",
        };
        self.store.set_ints(vec![
            (format!("{prefix}_x"), drag.base.0 + drag.moved.0),
            (format!("{prefix}_y"), drag.base.1 + drag.moved.1),
        ]);
        let animated = self
            .picture
            .as_ref()
            .is_some_and(|(_, image)| image.frames() > 1);
        match mode {
            TEXT => self.restart(true),
            CLOCK => self.restart(false),
            _ if animated => self.apply_picture(),
            _ => self.present(),
        }
    }

    // Slash 设置窗口

    /// `GetRecord`。
    fn record(&mut self, region: u8) -> Option<slash::Report> {
        let query = self.slash()?.record_query(region);
        self.port.set_feature(&query).ok()?;
        slash::valid_record(self.read(&query).ok())
    }

    fn load_flags(&mut self) {
        let _bus = bus();
        let sleep = self.record(0xa1);
        self.flags = SlashFlags {
            boot: record_flag(self.record(0xa0)),
            sleep: record_flag(sleep),
            pattern: sleep.map(|record| record[6] != 0),
            low_battery: record_flag(self.record(0xa2)),
            battery_level: record_flag(self.record(0xa3)),
            power_saving: record_flag(self.record(0xa8)),
        };
    }

    /// `SetRecordByte`：设备没有这项记录时不写。
    fn set_record(&mut self, region: u8, index: usize, value: u8) -> Option<()> {
        let update = record_update(self.record(region), index, value)?;
        self.port.set_feature(&update).ok()
    }

    fn set_slash(&mut self, id: &str, value: i32) -> Option<()> {
        let slash = self.slash()?;
        let on = value != 0;
        if id == "matrix_interval" {
            if self.int(id) != value {
                self.store.set_int(id, value);
                self.apply(false);
            }
            return Some(());
        }
        let _bus = bus();
        const FLAG: usize = 8;
        let flag = u8::from(on);
        match id {
            "matrix_auto" => {
                self.store.set_int(id, value);
                self.port.set_feature(&slash.lighting_on_battery(!on)).ok()
            }
            "matrix_lid" => {
                self.store.set_int(id, value);
                self.port
                    .set_feature(&slash.lighting_on_lid_close(!on))
                    .ok()
            }
            "boot" => {
                self.flags.boot = on;
                let first = self.set_record(0xa0, FLAG, flag);
                self.set_record(0xa4, FLAG, flag).and(first)
            }
            "sleep" => {
                self.flags.sleep = on;
                self.set_record(0xa1, FLAG, flag)
            }
            "sleep-pattern" => {
                self.flags.pattern = Some(on);
                let pattern = if on { mode_code(self.mode()) } else { 0 };
                self.set_record(0xa1, 6, pattern)
            }
            "low-battery" => {
                self.flags.low_battery = on;
                self.set_record(0xa2, FLAG, flag)
            }
            "battery-level" => {
                self.flags.battery_level = on;
                for report in slash.battery_animation(on) {
                    self.port.set_feature(&report).ok()?;
                }
                self.set_record(0xa5, FLAG, flag)
            }
            "power-saving" => {
                self.flags.power_saving = on;
                let level = self.store.int("slash_dim").unwrap_or(20);
                self.port.set_feature(&slash.power_saving(on, level)).ok()?;
                self.set_record(0xa8, FLAG, flag)
            }
            "slash_dim" => {
                let level = DIM_LEVELS[usize::try_from(value).unwrap_or(0).min(5)];
                self.store.set_int(id, level);
                let on = self.flags.power_saving;
                self.port.set_feature(&slash.power_saving(on, level)).ok()
            }
            _ => None,
        }
    }

    /// `RenderPreview`：每个灯画成一个小椭圆。返回宽、高和逐行的 RGB。
    pub fn render(&self) -> Option<(u32, u32, Vec<u8>)> {
        let layout = self.layout()?;
        let (width, height) = ((layout.columns + 1) * 12, (layout.rows + 1) * 4);
        let mut pixels = vec![0; (width * height * 3) as usize];
        let shape = ellipse();
        for (y, row) in self.frame.snapshot().iter().enumerate() {
            let y = y as i32;
            for x in layout.first_x(y)..layout.width(y).min(layout.columns) {
                let value = f32::from(row[x as usize]);
                let value = if value > 0. { value } else { 35. };
                let (left, top) = (x * 12 + (y % 2) * 6, y * 4);
                for (index, cover) in shape.iter().enumerate() {
                    let (dx, dy) = ((index % 7) as i32, (index / 7) as i32);
                    let at = (((top + dy) * width + left + dx) * 3) as usize;
                    pixels[at..at + 3].fill((value * cover).round() as u8);
                }
            }
        }
        Some((width as u32, height as u32, pixels))
    }
}

/// 7×3 的椭圆盖住每个点的比例，边缘因此平滑。
fn ellipse() -> [f32; 21] {
    const FINE: usize = 8;
    std::array::from_fn(|index| {
        let inside = (0..FINE * FINE).filter(|sample| {
            let step = |at: usize| (at as f32 + 0.5) / FINE as f32;
            let x = ((index % 7) as f32 + step(sample % FINE)) / 3.5 - 1.;
            let y = ((index / 7) as f32 + step(sample / FINE)) / 1.5 - 1.;
            x * x + y * y <= 1.
        });
        inside.count() as f32 / (FINE * FINE) as f32
    })
}

/// `DrawBatteryBitmap`：在数字左边画上电池。
fn with_battery(label: &Raster, percent: i32) -> Vec<LitPixel> {
    let lit = text_pixels(label);
    let width = label.first().map_or(0, Vec::len) as i32;
    let Some(shape) = battery_geometry(width, &lit, percent.into()) else {
        return lit;
    };
    let height = label.len() as i32;
    let mut pixels: Vec<LitPixel> = Vec::new();
    let mut paint = |x: i32, y: i32| {
        let inside = (0..shape.canvas_width).contains(&x) && (0..height).contains(&y);
        if inside && !pixels.iter().any(|lit| (lit.x, lit.y) == (x, y)) {
            pixels.push(LitPixel { x, y, value: 255 });
        }
    };
    let [x, y, w, h] = shape.outline;
    for step in 0..=w {
        paint(x + step, y);
        paint(x + step, y + h);
    }
    for step in 0..=h {
        paint(x, y + step);
        paint(x + w, y + step);
    }
    for [x, y, w, h] in [Some(shape.terminal), shape.fill].into_iter().flatten() {
        for row in y..y + h {
            for column in x..x + w {
                paint(column, row);
            }
        }
    }
    pixels.extend(lit.into_iter().map(|pixel| LitPixel {
        x: pixel.x + shape.label_x,
        ..pixel
    }));
    pixels
}

fn note(line: &str) {
    #[cfg(windows)]
    crate::journal::write(line);
    #[cfg(not(windows))]
    let _ = line;
}
