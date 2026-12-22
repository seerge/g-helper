//! `app/AnimeMatrix/AnimeMatrixDevice.cs` 的报文、布局、像素和帧。
//! 图像重采样及文字栅格化由调用方提供。

use super::{SIGNATURE, float_byte, off_bit, packet};

pub type Report = [u8; 640];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Model {
    Ga401,
    Ga402,
    Gu604,
    Strix,
}

const STRIX_MODELS: [&str; 4] = ["G635", "G615", "G835", "G815"];

pub fn model_supported(model: &str) -> bool {
    let model = model.to_ascii_uppercase();
    ["GA401", "GA402", "GU604V"]
        .into_iter()
        .chain(STRIX_MODELS)
        .any(|p| model.contains(p))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Layout {
    pub model: Model,
    pub columns: i32,
    pub rows: i32,
    pub full_rows: i32,
    pub led_start: usize,
    pub led_count: usize,
    pub page_length: usize,
}

impl Layout {
    pub fn detect(model: &str, forced: Option<&str>) -> Self {
        let normalized = model.to_ascii_uppercase();
        let name = forced.filter(|s| !s.is_empty()).unwrap_or(&normalized);
        let ga401 = name.contains("401");
        let model = if STRIX_MODELS.iter().any(|p| name.contains(p)) {
            Model::Strix
        } else if name.contains("GU604") {
            Model::Gu604
        } else if ga401 {
            Model::Ga401
        } else {
            Model::Ga402
        };
        let mut layout = Self::new(model);
        // The constructor uses independent branches. Later matches retain LedStart.
        layout.led_start = usize::from(ga401);
        layout
    }

    pub const fn new(model: Model) -> Self {
        let (columns, rows, full_rows, led_start, led_count, page_length) = match model {
            Model::Ga401 => (33, 55, 5, 1, 1245, 410),
            Model::Ga402 => (34, 61, 11, 0, 1450, 490),
            Model::Gu604 => (39, 92, 9, 0, 1711, 630),
            Model::Strix => (34, 68, 29, 0, 810, 490),
        };
        Self {
            model,
            columns,
            rows,
            full_rows,
            led_start,
            led_count,
            page_length,
        }
    }

    pub fn width(self, y: i32) -> i32 {
        if self.model == Model::Strix {
            1 + y / 2
        } else {
            self.columns
        }
    }

    pub fn first_x(self, y: i32) -> i32 {
        if matches!(self.model, Model::Ga401 | Model::Gu604) && y < self.full_rows && y % 2 == 0 {
            1
        } else {
            let remaining = y.saturating_sub(self.full_rows).max(0);
            remaining / 2 + remaining % 2
        }
    }

    pub fn pitch(self, y: i32) -> i32 {
        match self.model {
            Model::Ga401 => match y {
                0 | 2 | 4 => 33,
                1 | 3 => 35,
                _ => 36 - y / 2,
            },
            Model::Gu604 if (0..10).contains(&y) => 38 + y % 2,
            _ => self.width(y) - self.first_x(y),
        }
    }

    pub fn row_start(self, y: i32) -> Option<usize> {
        (0..self.rows)
            .contains(&y)
            .then(|| self.led_start + (0..y).map(|row| self.pitch(row) as usize).sum::<usize>())
    }

    pub fn address(self, x: i32, y: i32) -> Option<usize> {
        let start = self.row_start(y)?;
        let first = self.first_x(y);
        if !(first..self.width(y)).contains(&x) {
            return None;
        }
        let address = start + (x - first) as usize;
        (address < self.led_count).then_some(address)
    }

    pub fn text_origin(self) -> (i32, i32) {
        let half = self.full_rows / 2;
        let x = if self.model == Model::Strix {
            9
        } else {
            12 - half
        };
        (x, self.rows - self.full_rows - half - 1)
    }
}

pub fn planar(x: i32, y: i32, dx: i32, dy: i32) -> (i32, i32) {
    let x = x.wrapping_add(dx);
    let y = y.wrapping_sub(dy);
    let diff = x.wrapping_sub(y);
    (if diff == -1 { -1 } else { diff / 2 }, x.wrapping_add(y))
}

pub fn wake() -> Report {
    packet(0x5e, SIGNATURE)
}

pub fn brightness(value: i32) -> Report {
    packet(0x5e, &[0xc0, 4, value as u8])
}

pub fn display_state(enabled: bool) -> Report {
    packet(0x5e, &[0xc3, 1, off_bit(enabled)])
}

pub fn built_in(enabled: bool) -> Report {
    packet(0x5e, &[0xc4, 1, off_bit(enabled)])
}

pub fn animation(running: i32, sleeping: i32, shutdown: i32, startup: i32) -> Report {
    let bits = (running & 1) | ((sleeping & 1) << 1) | ((shutdown & 1) << 2) | ((startup & 1) << 3);
    packet(0x5e, &[0xc5, bits as u8])
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    layout: Layout,
    pixels: Vec<u8>,
}

impl Frame {
    pub fn new(layout: Layout) -> Self {
        Self {
            layout,
            pixels: vec![0; layout.led_count],
        }
    }

    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    pub fn clear(&mut self) {
        self.pixels.fill(0);
    }

    pub fn set_linear(&mut self, address: usize, value: u8) {
        if let Some(pixel) = self.pixels.get_mut(address) {
            *pixel = value;
        }
    }

    pub fn set_planar(&mut self, x: i32, y: i32, value: u8) {
        if let Some(address) = self.layout.address(x, y) {
            self.set_linear(address, value);
        }
    }

    pub fn set_diagonal(&mut self, x: i32, y: i32, dx: i32, dy: i32, value: u8) {
        let (x, y) = planar(x, y, dx, dy);
        self.set_planar(x, y, value);
    }

    /// 按行输出矩形快照，空位为零。
    pub fn snapshot(&self) -> Vec<Vec<u8>> {
        (0..self.layout.rows)
            .map(|y| {
                (0..self.layout.columns)
                    .map(|x| self.layout.address(x, y).map_or(0, |a| self.pixels[a]))
                    .collect()
            })
            .collect()
    }

    /// 关闭显示时无报文。调用方可独立消费快照。
    pub fn present(&self, display_on: bool) -> Vec<Report> {
        if !display_on {
            return Vec::new();
        }
        let length = self.layout.page_length;
        let mut reports = Vec::new();
        for (page, pixels) in self.pixels.chunks(length).enumerate() {
            let start = (page * length + 1) as u16;
            let count = pixels.len() as u16;
            let [lo, hi] = start.to_le_bytes();
            let [size_lo, size_hi] = count.to_le_bytes();
            let mut report = packet(0x5e, &[0xc0, 2, lo, hi, size_lo, size_hi]);
            report[7..7 + pixels.len()].copy_from_slice(pixels);
            reports.push(report);
        }
        reports.push(packet(0x5e, &[0xc0, 3]));
        reports
    }

    /// 输入为完成缩放及平移后的 RGB 行。
    pub fn apply_rgb(
        &mut self,
        raster: &[Vec<[u8; 3]>],
        placement: Placement,
        contrast: i32,
        gamma: i32,
    ) {
        self.clear();
        for (y, row) in raster.iter().enumerate() {
            for (x, &rgb) in row.iter().enumerate() {
                let Some(value) = lit_rgb(rgb, contrast, gamma) else {
                    continue;
                };
                match placement {
                    Placement::Planar if x % 2 == y % 2 => {
                        self.set_planar((x / 2) as i32, y as i32, value)
                    }
                    Placement::Planar => {}
                    Placement::Diagonal { dx, dy } => {
                        self.set_diagonal(
                            x as i32,
                            y as i32,
                            dx,
                            dy - self.layout.full_rows / 2 - 1,
                            value,
                        );
                    }
                }
            }
        }
    }

    pub fn draw_bar(&mut self, pos: i32, height: f64) {
        let dx = pos * 2;
        let value = float_byte(height * 255.0 / 30.0);
        if self.layout.model == Model::Strix {
            for y in 0..(height / 2.0)
                .ceil()
                .clamp(0.0, f64::from(self.layout.rows)) as i32
            {
                for x in 0..2 {
                    self.set_diagonal(x + dx, -y, 13, 1 - self.layout.full_rows / 2, value);
                }
            }
        } else {
            let rows = height - height % 2.0;
            for y in 0..rows.clamp(0.0, f64::from(self.layout.rows)) as i32 {
                for x in 0..2 - y % 2 {
                    self.set_planar(x + dx, 20 + y, value);
                    self.set_planar(x + dx, 20 - y, 255);
                }
            }
        }
    }

    pub fn draw_spectrogram_row(&mut self, slice: i32, bands: &[u8]) {
        let l = self.layout;
        if l.model == Model::Strix {
            for (i, &value) in bands.iter().enumerate() {
                for y in 0..2 {
                    for x in 0..2 {
                        self.set_diagonal(
                            (bands.len() - i) as i32 * 2 + x,
                            slice * 2 + y,
                            10,
                            -(l.full_rows / 2),
                            value,
                        );
                    }
                }
            }
        } else if !bands.is_empty() {
            let edge = (l.full_rows - 1) / 2;
            let len = (l.rows - 1 - edge).min(2 * (l.columns - 1) + edge) - edge + 1;
            let count = (bands.len() as i32).min(len / 2);
            let last = (l.rows - 1 - edge + slice).min(2 * l.columns - 1 + edge - slice);
            for x in (edge - slice).abs()..=last {
                let band = ((edge + len - 1 - x) * count / len).clamp(0, count - 1);
                self.set_diagonal(x, -slice, 0, -edge, bands[band as usize]);
            }
        }
    }
}

pub fn lit_rgb(rgb: [u8; 3], contrast: i32, gamma: i32) -> Option<u8> {
    let total = rgb.into_iter().map(i32::from).sum::<i32>();
    let value = (total.wrapping_add(gamma).wrapping_mul(contrast) / 300).min(255);
    (value > 20).then_some(value as u8)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Placement {
    Planar,
    Diagonal { dx: i32, dy: i32 },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PictureGeometry {
    pub canvas: (i32, i32),
    pub rectangle: [f32; 4],
    pub placement: Placement,
}

pub fn picture_geometry(
    layout: Layout,
    image: (i32, i32),
    zoom: f32,
    pan: (i32, i32),
    diagonal: bool,
) -> Option<PictureGeometry> {
    let (iw, ih) = image;
    if iw <= 0 || ih <= 0 {
        return None;
    }
    let (pan_x, pan_y) = pan;
    if diagonal {
        let width = layout.rows + layout.full_rows;
        let mut height = layout.columns + layout.full_rows;
        if ih / iw > height / width {
            height = layout.columns;
        }
        let scale = (width as f32 / iw as f32).min(height as f32 / ih as f32) * zoom / 100.0;
        let (w, h) = (iw as f32 * scale, ih as f32 * scale);
        Some(PictureGeometry {
            canvas: (width, height),
            rectangle: [(width as f32 - w) / 2.0, height as f32 - h, w, h],
            placement: Placement::Diagonal {
                dx: -pan_x,
                dy: height + pan_y,
            },
        })
    } else {
        let width = (layout.columns / 2 * 6) as f32;
        let height = layout.rows as f32;
        let target = (layout.columns * 2) as f32;
        let scale = (width / iw as f32).min(height / ih as f32) * zoom / 100.0;
        let (w, h) = (iw as f32 * scale, ih as f32 * scale);
        Some(PictureGeometry {
            canvas: (target as i32, layout.rows),
            rectangle: [
                (target - (w + pan_x as f32) * target / width).round_ties_even(),
                -(pan_y as f32),
                (w * target / width).round_ties_even(),
                h,
            ],
            placement: Placement::Planar,
        })
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Frames {
    frames: Vec<Frame>,
    index: usize,
}

impl Frames {
    pub fn clear(&mut self) {
        self.frames.clear();
        self.index = 0;
    }

    pub fn add(&mut self, frame: &Frame) {
        self.frames.push(frame.clone());
    }

    pub fn next_frame(&mut self) -> Option<&Frame> {
        if self.index >= self.frames.len() {
            self.index = 0;
        }
        let frame = self.frames.get(self.index)?;
        self.index += 1;
        Some(frame)
    }

    pub fn len(&self) -> usize {
        self.frames.len()
    }
    pub fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }
    pub fn index(&self) -> usize {
        self.index
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LitPixel {
    pub x: i32,
    pub y: i32,
    pub value: u8,
}

pub fn text_pixels(raster: &[Vec<[u8; 3]>]) -> Vec<LitPixel> {
    raster
        .iter()
        .enumerate()
        .flat_map(|(y, row)| {
            row.iter().enumerate().filter_map(move |(x, rgb)| {
                let gray = rgb.iter().copied().map(u16::from).sum::<u16>() / 3;
                (gray > 20).then_some(LitPixel {
                    x: x as i32,
                    y: y as i32,
                    value: gray as u8,
                })
            })
        })
        .collect()
}

fn flip_pixels(lines: &mut [Vec<LitPixel>; 2], flip: bool) {
    if !flip {
        return;
    }
    let mut points = lines.iter().flatten();
    let Some(first) = points.next() else { return };
    let (mut min_x, mut max_x, mut min_y, mut max_y) = (first.x, first.x, first.y, first.y);
    for p in points {
        min_x = min_x.min(p.x);
        max_x = max_x.max(p.x);
        min_y = min_y.min(p.y);
        max_y = max_y.max(p.y);
    }
    for p in lines.iter_mut().flatten() {
        p.x = min_x + max_x - p.x;
        p.y = min_y + max_y - p.y;
    }
}

fn plot_text(
    layout: Layout,
    lines: &[Vec<LitPixel>; 2],
    offsets: [(i32, i32); 2],
    dx: i32,
) -> Frame {
    let mut frame = Frame::new(layout);
    let (_, dy) = layout.text_origin();
    for (line, (ox, oy)) in lines.iter().zip(offsets) {
        for p in line {
            let (x, y) = planar(p.x, p.y, dx, dy);
            frame.set_planar(x + ox, y + oy, p.value);
        }
    }
    frame
}

pub fn still_text(
    layout: Layout,
    mut lines: [Vec<LitPixel>; 2],
    mut offsets: [(i32, i32); 2],
    flip: bool,
    drag: Option<(usize, i32, i32)>,
) -> Frame {
    if let Some((line @ 1..=2, x, y)) = drag {
        offsets[line - 1] = (x, y);
    }
    flip_pixels(&mut lines, flip);
    plot_text(layout, &lines, offsets, layout.text_origin().0)
}

pub fn scroll_text(
    layout: Layout,
    mut lines: [Vec<LitPixel>; 2],
    widths: [i32; 2],
    offsets: [(i32, i32); 2],
    flip: bool,
    previous_index: usize,
) -> Option<Frames> {
    const MAX_SCROLL_FRAMES: i64 = 100_000;

    if lines.iter().all(Vec::is_empty) {
        return None;
    }
    flip_pixels(&mut lines, flip);
    let pad = offsets
        .into_iter()
        .map(|(x, y)| {
            y.checked_abs()?
                .checked_add(x.checked_abs()?.checked_mul(2)?)
        })
        .collect::<Option<Vec<_>>>()?
        .into_iter()
        .max()
        .unwrap_or(0);
    let last = layout
        .rows
        .checked_add(widths[0].max(widths[1]))?
        .checked_add(layout.full_rows / 2)?
        .checked_add(6)?
        .checked_add(pad)?;
    let start = pad.checked_neg()?;
    let frame_count = i64::from(last) - i64::from(start) + 1;
    if last < start || frame_count <= 0 || frame_count > MAX_SCROLL_FRAMES {
        return None;
    }
    let mut frames: Vec<_> = (-pad..=last)
        .map(|shift| plot_text(layout, &lines, offsets, 5 + layout.rows - shift))
        .collect();
    if frames.is_empty() {
        return None;
    }
    if flip {
        frames.reverse();
    }
    Some(Frames {
        index: previous_index % frames.len(),
        frames,
    })
}

pub fn hit_test_text(
    layout: Layout,
    mut lines: [Vec<LitPixel>; 2],
    offsets: [(i32, i32); 2],
    flip: bool,
    point: (i32, i32),
) -> usize {
    flip_pixels(&mut lines, flip);
    let (dx, dy) = layout.text_origin();
    let distance = |line: usize| {
        lines[line]
            .iter()
            .map(|p| {
                let (x, y) = planar(p.x, p.y, dx, dy);
                let (ox, oy) = offsets[line];
                let x = i128::from(point.0) - i128::from(x) - i128::from(ox);
                let y = i128::from(point.1) - i128::from(y) - i128::from(oy);
                x * x + y * y
            })
            .min()
            .unwrap_or(i128::MAX)
    };
    if distance(1) < distance(0) { 2 } else { 1 }
}

pub const TEXT_FONTS: [&str; 5] = ["", "Arial", "Segoe UI", "Consolas", "Impact"];

pub fn text_prefix(line: usize) -> &'static str {
    if line == 2 {
        "matrix_text2"
    } else {
        "matrix_text"
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct TextRasterPlan<'a> {
    pub text: &'a str,
    pub font: &'static str,
    pub nominal_size: i32,
    pub height: i32,
    pub baseline_y: f32,
}

/// 对应 DrawTextBitmap 的字体选项与绘制起点。字号归一化由字体度量提供。
pub fn text_raster_plan<'a>(
    layout: Layout,
    line: usize,
    text: Option<&'a str>,
    size: Option<i32>,
    font: Option<i32>,
    second_line: Option<(&str, Option<i32>)>,
) -> Option<TextRasterPlan<'a>> {
    let text = text.unwrap_or(if line == 2 { "" } else { "Hello!" });
    if text.is_empty() {
        return None;
    }
    let nominal_size = size.unwrap_or(15).clamp(8, 30);
    let bottom = second_line
        .filter(|(text, _)| line == 1 && !text.is_empty())
        .map_or(0, |(_, size)| size.unwrap_or(15));
    let height = layout.rows - layout.full_rows;
    Some(TextRasterPlan {
        text,
        font: TEXT_FONTS[font.unwrap_or(0).clamp(0, 4) as usize],
        nominal_size,
        height,
        baseline_y: height as f32 - nominal_size as f32 * 1.25 - bottom as f32,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BatteryGeometry {
    pub canvas_width: i32,
    pub outline: [i32; 4],
    pub terminal: [i32; 4],
    pub fill: Option<[i32; 4]>,
    pub label_x: i32,
}

/// 对应 DrawBatteryBitmap；缺少两行以上的亮像素时保留原始数字。
pub fn battery_geometry(
    label_width: i32,
    lit_label: &[LitPixel],
    capacity: f64,
) -> Option<BatteryGeometry> {
    let min = lit_label.iter().map(|p| p.y).min()?;
    let max = lit_label.iter().map(|p| p.y).max()?;
    if max <= min {
        return None;
    }
    let top = min - 1;
    let h = max - min + 2;
    let w = 2 * h;
    let charge = (capacity as i32).max(0);
    let fill_width = (w - 3).wrapping_mul(charge) / 100;
    Some(BatteryGeometry {
        canvas_width: w + 8 + label_width,
        outline: [2, top, w, h],
        terminal: [w + 3, top + h / 2 - 1, 2, 3],
        fill: (fill_width > 0).then_some([4, top + 2, fill_width, h - 3]),
        label_x: w + 8,
    })
}
