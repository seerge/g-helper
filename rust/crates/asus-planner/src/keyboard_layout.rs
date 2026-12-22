//! Pure keyboard layout data and lamp-to-key mapping.
//!
//! This module ports the data-only parts of
//! `app/Peripherals/Keyboard/AuraKeyboardLayouts.cs`. HID discovery,
//! transport, and hardware access remain outside the planner.

use crate::keyboard::layout_data;
use std::collections::{HashMap, VecDeque};
use std::sync::LazyLock;

/// A key in a rendered keyboard row.
#[derive(Clone, Debug, PartialEq)]
pub struct KeyDef {
    pub name: String,
    pub width: f32,
    pub gap: f32,
    pub height: f32,
    pub top: f32,
}

impl KeyDef {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            width: 1.0,
            gap: 0.0,
            height: 1.0,
            top: 0.0,
        }
    }

    pub fn with_metrics(mut self, width: f32, gap: f32, height: f32, top: f32) -> Self {
        self.width = width;
        self.gap = gap;
        self.height = height;
        self.top = top;
        self
    }
}

/// A layout and the LED id assigned to each rendered key.
#[derive(Clone, Debug, PartialEq)]
pub struct LayoutData {
    pub rows: Vec<Vec<KeyDef>>,
    pub led_ids: Vec<u8>,
}

/// A lamp position returned by the Aura lamp array.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Lamp {
    pub x: i32,
    pub y: i32,
    pub usage: i32,
    pub purpose: i32,
}

pub type LampMapping = (Vec<Vec<KeyDef>>, Vec<usize>);

/// ASUS keyboard key names and wire codes.
pub static KEYS: LazyLock<HashMap<&'static str, u16>> =
    LazyLock::new(|| KEY_LIST.iter().copied().collect());

/// The same entries in source order, for lists shown to the user.
pub const KEY_LIST: &[(&str, u16)] = &[
    ("A", 0x1F),
    ("B", 0x32),
    ("C", 0x30),
    ("D", 0x21),
    ("E", 0x13),
    ("F", 0x22),
    ("G", 0x23),
    ("H", 0x24),
    ("I", 0x18),
    ("J", 0x25),
    ("K", 0x26),
    ("L", 0x27),
    ("M", 0x34),
    ("N", 0x33),
    ("O", 0x19),
    ("P", 0x1A),
    ("Q", 0x11),
    ("R", 0x14),
    ("S", 0x20),
    ("T", 0x15),
    ("U", 0x17),
    ("V", 0x31),
    ("W", 0x12),
    ("X", 0x2F),
    ("Y", 0x16),
    ("Z", 0x2E),
    ("1", 0x02),
    ("2", 0x03),
    ("3", 0x04),
    ("4", 0x05),
    ("5", 0x06),
    ("6", 0x07),
    ("7", 0x08),
    ("8", 0x09),
    ("9", 0x0A),
    ("0", 0x0B),
    ("Enter", 0x2B),
    ("Esc", 0x6E),
    ("Bksp", 0x0F),
    ("Tab", 0x10),
    ("Space", 0x3D),
    ("-", 0x0C),
    ("=", 0x0D),
    ("[", 0x1B),
    ("]", 0x1C),
    ("\\", 0x1D),
    (";", 0x28),
    ("'", 0x29),
    ("`", 0x01),
    (",", 0x35),
    (".", 0x36),
    ("/", 0x37),
    ("#", 0x2A),
    ("<", 0x2D),
    ("Caps", 0x1E),
    ("F1", 0x70),
    ("F2", 0x71),
    ("F3", 0x72),
    ("F4", 0x73),
    ("F5", 0x74),
    ("F6", 0x75),
    ("F7", 0x76),
    ("F8", 0x77),
    ("F9", 0x78),
    ("F10", 0x79),
    ("F11", 0x7A),
    ("F12", 0x7B),
    ("PrtSc", 0x7C),
    ("ScrLk", 0x7D),
    ("Pause", 0x7E),
    ("Ins", 0x4B),
    ("Home", 0x50),
    ("Pg Up", 0x55),
    ("Del", 0x4C),
    ("End", 0x51),
    ("Pg Dn", 0x56),
    ("→", 0x59),
    ("←", 0x4F),
    ("↓", 0x54),
    ("↑", 0x53),
    ("Num", 0x5A),
    ("Num /", 0x5F),
    ("Num *", 0x64),
    ("Num -", 0x69),
    ("Num +", 0x6A),
    ("Num Enter", 0x6C),
    ("Num 1", 0x5D),
    ("Num 2", 0x62),
    ("Num 3", 0x67),
    ("Num 4", 0x5C),
    ("Num 5", 0x61),
    ("Num 6", 0x66),
    ("Num 7", 0x5B),
    ("Num 8", 0x60),
    ("Num 9", 0x65),
    ("Num 0", 0x63),
    ("Num .", 0x68),
    ("Ctrl", 0x3A),
    ("Shift", 0x2C),
    ("Alt", 0x3C),
    ("Win", 0x3B),
    ("Menu", 0x41),
    ("Right Ctrl", 0x40),
    ("Right Shift", 0x39),
    ("Right Alt", 0x3E),
    ("Right Win", 0x80),
];

/// Media macro key names and wire codes.
pub static MEDIA_KEYS: LazyLock<HashMap<&'static str, u16>> =
    LazyLock::new(|| HashMap::from([("M1", 0xB7), ("M2", 0xB6), ("M3", 0xB5), ("M4", 0xB4)]));

/// Multimedia target names and wire codes.
pub static MULTIMEDIA_TARGETS: LazyLock<HashMap<&'static str, u16>> =
    LazyLock::new(|| MULTIMEDIA_LIST.iter().copied().collect());

/// The same entries in source order, for lists shown to the user.
pub const MULTIMEDIA_LIST: &[(&str, u16)] = &[
    ("Play/Pause", 0xB7),
    ("Stop", 0xB6),
    ("Next Track", 0xB5),
    ("Previous Track", 0xB4),
    ("Mute", 0xB8),
    ("Volume Up", 0xBB),
    ("Volume Down", 0xBC),
];

/// Mouse target names and wire codes.
pub static MOUSE_TARGETS: LazyLock<HashMap<&'static str, u16>> =
    LazyLock::new(|| MOUSE_LIST.iter().copied().collect());

/// The same entries in source order, for lists shown to the user.
pub const MOUSE_LIST: &[(&str, u16)] = &[
    ("Mouse Left", 0x01F0),
    ("Mouse Right", 0x01F1),
    ("Mouse Middle", 0x01F2),
    ("Scroll Up", 0x01E8),
    ("Scroll Down", 0x01E9),
];

/// Shortens the names used in the keyboard grid.
pub fn short_label(name: &str) -> String {
    name.strip_prefix("Num ")
        .or_else(|| name.strip_prefix("Right "))
        .unwrap_or(name)
        .to_owned()
}

/// Returns the regional layout id for a .NET-style culture name.
pub fn culture_layout(culture: &str) -> i32 {
    match culture {
        "de" | "de-DE" => 3,
        "en-GB" => 4,
        "fr" | "fr-FR" => 5,
        "hu" | "hu-HU" => 7,
        "it" | "it-IT" => 8,
        "nb" | "nn" | "sv" | "da" | "fi" => 11,
        "pt-PT" => 12,
        "es" | "es-ES" => 15,
        "tr" | "tr-TR" => 18,
        _ => culture
            .split('-')
            .next()
            .map_or(-1, |language| match language {
                "de" => 3,
                "fr" => 5,
                "hu" => 7,
                "it" => 8,
                "nb" | "nn" | "sv" | "da" | "fi" => 11,
                "es" => 15,
                "tr" => 18,
                _ => -1,
            }),
    }
}

/// Returns the key legend for a regional layout, falling back to [`short_label`].
pub fn legend(name: &str, multi_layout: i32) -> String {
    let legend = match (multi_layout, name) {
        (3, "Y") => Some("Z"),
        (3, "Z") => Some("Y"),
        (3, "`") => Some("^"),
        (3, "-") => Some("ß"),
        (3, "=") => Some("´"),
        (3, "[") => Some("Ü"),
        (3, "]") => Some("+"),
        (3, ";") => Some("Ö"),
        (3, "'") => Some("Ä"),
        (3, "/") => Some("-"),
        (3, "Right Alt") => Some("Alt Gr"),
        (4, "<") => Some("\\"),
        (5, "Q") => Some("A"),
        (5, "A") => Some("Q"),
        (5, "W") => Some("Z"),
        (5, "Z") => Some("W"),
        (5, "M") => Some(","),
        (5, ";") => Some("M"),
        (5, ",") => Some(";"),
        (5, ".") => Some(":"),
        (5, "/") => Some("!"),
        (5, "`") => Some("²"),
        (5, "[") => Some("^"),
        (5, "]") => Some("$"),
        (5, "'") => Some("ù"),
        (5, "#") => Some("*"),
        (5, "-") => Some(")"),
        (7, "Y") => Some("Z"),
        (7, "Z") => Some("Y"),
        (7, "`") => Some("0"),
        (7, "0") => Some("Ö"),
        (7, "-") => Some("Ü"),
        (7, "=") => Some("Ó"),
        (7, "[") => Some("Ő"),
        (7, "]") => Some("Ú"),
        (7, ";") => Some("É"),
        (7, "'") => Some("Á"),
        (7, "#") => Some("Ű"),
        (7, "<") => Some("Í"),
        (7, "/") => Some("-"),
        (8, "`") => Some("\\"),
        (8, "-") => Some("'"),
        (8, "=") => Some("ì"),
        (8, "[") => Some("è"),
        (8, "]") => Some("+"),
        (8, ";") => Some("ò"),
        (8, "'") => Some("à"),
        (8, "#") => Some("ù"),
        (8, "/") => Some("-"),
        (11, "`") => Some("|"),
        (11, "-") => Some("+"),
        (11, "=") => Some("\\"),
        (11, "[") => Some("Å"),
        (11, "]") => Some("¨"),
        (11, ";") => Some("ÖØ"),
        (11, "'") => Some("ÄÆ"),
        (11, "#") => Some("'"),
        (11, "/") => Some("-"),
        (12, "`") => Some("\\"),
        (12, "-") => Some("'"),
        (12, "=") => Some("«"),
        (12, "[") => Some("+"),
        (12, "]") => Some("´"),
        (12, ";") => Some("Ç"),
        (12, "'") => Some("º"),
        (12, "#") => Some("~"),
        (12, "/") => Some("-"),
        (15, "`") => Some("º"),
        (15, "-") => Some("'"),
        (15, "=") => Some("¡"),
        (15, "[") => Some("`"),
        (15, "]") => Some("+"),
        (15, ";") => Some("Ñ"),
        (15, "'") => Some("´"),
        (15, "#") => Some("Ç"),
        (15, "/") => Some("-"),
        (18, "`") => Some("\""),
        (18, "-") => Some("*"),
        (18, "=") => Some("-"),
        (18, "[") => Some("Ğ"),
        (18, "]") => Some("Ü"),
        (18, ";") => Some("Ş"),
        (18, "'") => Some("İ"),
        (18, "#") => Some(","),
        (18, ",") => Some("Ö"),
        (18, ".") => Some("Ç"),
        (18, "/") => Some("."),
        _ => None,
    };
    legend.map_or_else(|| short_label(name), str::to_owned)
}

/// Converts a USB HID usage id to the layout key name used by the source.
pub fn usage_name(usage: i32) -> String {
    match usage {
        0x04..=0x1D => char::from_u32(('A' as u32) + (usage - 0x04) as u32)
            .unwrap()
            .to_string(),
        0x1E..=0x26 => char::from_u32(('1' as u32) + (usage - 0x1E) as u32)
            .unwrap()
            .to_string(),
        0x27 => "0".to_owned(),
        0x3A..=0x45 => format!("F{}", usage - 0x39),
        0x59..=0x61 => format!("Num {}", usage - 0x58),
        0x28 => "Enter".to_owned(),
        0x29 => "Esc".to_owned(),
        0x2A => "Bksp".to_owned(),
        0x2B => "Tab".to_owned(),
        0x2C => "Space".to_owned(),
        0x2D => "-".to_owned(),
        0x2E => "=".to_owned(),
        0x2F => "[".to_owned(),
        0x30 => "]".to_owned(),
        0x31 => "\\".to_owned(),
        0x32 => "#".to_owned(),
        0x33 => ";".to_owned(),
        0x34 => "'".to_owned(),
        0x35 => "`".to_owned(),
        0x36 => ",".to_owned(),
        0x37 => ".".to_owned(),
        0x38 => "/".to_owned(),
        0x39 => "Caps".to_owned(),
        0x46 => "PrtSc".to_owned(),
        0x47 => "ScrLk".to_owned(),
        0x48 => "Pause".to_owned(),
        0x49 => "Ins".to_owned(),
        0x4A => "Home".to_owned(),
        0x4B => "Pg Up".to_owned(),
        0x4C => "Del".to_owned(),
        0x4D => "End".to_owned(),
        0x4E => "Pg Dn".to_owned(),
        0x4F => "→".to_owned(),
        0x50 => "←".to_owned(),
        0x51 => "↓".to_owned(),
        0x52 => "↑".to_owned(),
        0x53 => "Num".to_owned(),
        0x54 => "Num /".to_owned(),
        0x55 => "Num *".to_owned(),
        0x56 => "Num -".to_owned(),
        0x57 => "Num +".to_owned(),
        0x58 => "Num Enter".to_owned(),
        0x62 => "Num 0".to_owned(),
        0x63 => "Num .".to_owned(),
        0x64 => "<".to_owned(),
        0x65 => "Menu".to_owned(),
        0xE0 => "Ctrl".to_owned(),
        0xE1 => "Shift".to_owned(),
        0xE2 => "Alt".to_owned(),
        0xE3 => "Win".to_owned(),
        0xE4 => "Right Ctrl".to_owned(),
        0xE5 => "Right Shift".to_owned(),
        0xE6 => "Right Alt".to_owned(),
        0xE7 => "Right Win".to_owned(),
        _ => String::new(),
    }
}

/// Assigns each key cell to one of four horizontal zones.
pub fn zones(rows: &[Vec<KeyDef>]) -> Vec<usize> {
    let width = rows
        .iter()
        .map(|row| row.iter().map(|key| key.gap + key.width).sum::<f32>())
        .fold(0.0, f32::max);
    if width <= 0.0 {
        return rows.iter().flat_map(|row| vec![0; row.len()]).collect();
    }

    rows.iter()
        .flat_map(|row| {
            let mut x = 0.0;
            row.iter().enumerate().map(move |(index, key)| {
                x += key.gap;
                let zone = if key.name == "Lightbar" {
                    4 + index * 4 / row.len().max(1)
                } else {
                    (4.0 * (x + key.width / 2.0) / width).clamp(0.0, 3.0) as usize
                };
                x += key.width;
                zone
            })
        })
        .collect()
}

const LAMP_ROW_SPREAD_UM: i32 = 10_000;
const LAMP_PITCH_UM: f64 = 19_000.0;

fn is_key(lamp: Lamp) -> bool {
    lamp.purpose & 0x01 != 0
}

fn is_logo(lamp: Lamp) -> bool {
    !is_key(lamp) && lamp.purpose & 0x04 != 0
}

fn layout_width(rows: &[Vec<KeyDef>]) -> f32 {
    rows.iter()
        .map(|row| row.iter().map(|key| key.gap + key.width).sum())
        .fold(0.0, f32::max)
}

/// Maps physical lamps onto a known layout.
pub fn map_lamps(layout: &LayoutData, lamps: &[Lamp]) -> Option<LampMapping> {
    if layout.rows.is_empty() {
        return None;
    }

    let mut by_name: HashMap<String, VecDeque<usize>> = HashMap::new();
    for (index, lamp) in lamps.iter().copied().enumerate() {
        if is_key(lamp) {
            let name = usage_name(lamp.usage);
            if !name.is_empty() {
                by_name.entry(name).or_default().push_back(index);
            }
        }
    }
    let mut kbd: Vec<_> = lamps
        .iter()
        .enumerate()
        .filter_map(|(index, lamp)| is_key(*lamp).then_some(index))
        .collect();
    kbd.sort_by_key(|&index| lamps[index].x);
    if kbd.is_empty() {
        return None;
    }

    let mut key_indices: Vec<_> = kbd.clone();
    key_indices.sort_by_key(|&index| lamps[index].y);
    let mut key_rows: Vec<Vec<usize>> = Vec::new();
    for index in key_indices {
        if key_rows
            .last()
            .is_none_or(|row| lamps[index].y - lamps[row[0]].y > LAMP_ROW_SPREAD_UM)
        {
            key_rows.push(Vec::new());
        }
        key_rows.last_mut().unwrap().push(index);
    }
    let mut blanks: Vec<VecDeque<usize>> = key_rows
        .iter()
        .map(|row| {
            let mut indices: Vec<_> = row
                .iter()
                .copied()
                .filter(|&index| lamps[index].usage == 0)
                .collect();
            indices.sort_by_key(|&index| lamps[index].x);
            indices.into_iter().collect()
        })
        .collect();

    let key_top = lamps[key_rows[0][0]].y;
    let (min_x, max_x) = lamps.iter().fold((i32::MAX, i32::MIN), |(min, max), lamp| {
        (min.min(lamp.x), max.max(lamp.x))
    });
    let mid = (f64::from(min_x) + f64::from(max_x)) / 2.0;
    let mut front: Vec<_> = lamps
        .iter()
        .enumerate()
        .filter_map(|(index, lamp)| {
            (!is_key(*lamp) && !is_logo(*lamp) && lamp.y >= key_top).then_some(index)
        })
        .collect();
    front.sort_by(|&a, &b| {
        lamps[a].x.cmp(&lamps[b].x).then_with(|| {
            let a_y = if f64::from(lamps[a].x) < mid {
                lamps[a].y
            } else {
                -lamps[a].y
            };
            let b_y = if f64::from(lamps[b].x) < mid {
                lamps[b].y
            } else {
                -lamps[b].y
            };
            a_y.cmp(&b_y)
        })
    });
    let mut rear: Vec<_> = lamps
        .iter()
        .enumerate()
        .filter_map(|(index, lamp)| {
            (!is_key(*lamp) && !is_logo(*lamp) && lamp.y < key_top).then_some(index)
        })
        .collect();
    rear.sort_by(|&a, &b| {
        lamps[a].x.cmp(&lamps[b].x).then_with(|| {
            let a_y = if f64::from(lamps[a].x) < mid {
                -lamps[a].y
            } else {
                lamps[a].y
            };
            let b_y = if f64::from(lamps[b].x) < mid {
                -lamps[b].y
            } else {
                lamps[b].y
            };
            a_y.cmp(&b_y)
        })
    });
    let logo: Vec<_> = lamps
        .iter()
        .enumerate()
        .filter_map(|(index, lamp)| is_logo(*lamp).then_some(index))
        .collect();

    let width = layout_width(&layout.rows);
    let mut rows = Vec::new();
    let mut targets = Vec::new();
    if !rear.is_empty() {
        rows.push(
            rear.iter()
                .map(|_| KeyDef::new("").with_metrics(width / rear.len() as f32, 0.0, 0.5, 0.0))
                .collect(),
        );
    }
    targets.extend(rear.iter().copied());

    let mut table: Vec<Vec<KeyDef>> = layout
        .rows
        .iter()
        .map(|row| {
            if !row.is_empty() && !front.is_empty() && row.iter().all(|key| key.name == "Lightbar")
            {
                vec![row[0].clone().with_metrics(
                    row.iter().map(|key| key.width).sum::<f32>() / front.len() as f32,
                    row[0].gap,
                    row[0].height,
                    row[0].top,
                )]
                .into_iter()
                .cycle()
                .take(front.len())
                .collect()
            } else {
                row.clone()
            }
        })
        .collect();

    let first_width = table[0].iter().map(|key| key.gap + key.width).sum::<f32>();
    let mut first_row: Vec<_> = table[0]
        .iter()
        .cloned()
        .map(|mut key| {
            key.top += 0.15;
            key
        })
        .collect();
    for (index, _) in logo.iter().enumerate() {
        first_row.push(KeyDef::new("Logo").with_metrics(
            1.0,
            if index == 0 {
                width - first_width - logo.len() as f32
            } else {
                0.0
            },
            0.5,
            0.15,
        ));
    }
    table[0] = first_row;

    let zone_ids = zones(&table);
    let mut bar = 0;
    let mut cell = 0;
    let bar_count = table
        .iter()
        .map(|row| row.iter().filter(|key| key.name == "Lightbar").count())
        .sum::<usize>();
    let mut logos: VecDeque<_> = logo.into_iter().collect();

    for (row_number, defs) in table.iter().enumerate() {
        let all_lightbar = defs.iter().all(|key| key.name == "Lightbar");
        let mut blank_queue = if all_lightbar {
            None
        } else {
            blanks.get_mut(row_number)
        };
        for def in defs {
            let zone = zone_ids[cell];
            cell += 1;
            let target = if def.name == "Lightbar" {
                if front.is_empty() {
                    usize::MAX
                } else {
                    let target = front[bar * front.len() / bar_count];
                    bar += 1;
                    target
                }
            } else if def.name == "Logo" {
                logos.pop_front().unwrap_or(usize::MAX)
            } else if by_name.is_empty() {
                kbd[zone * kbd.len() / 4]
            } else if let Some(lamp_queue) = if by_name.contains_key(&def.name) {
                by_name.get_mut(&def.name)
            } else if def.name == "#" {
                by_name.get_mut("\\")
            } else {
                None
            } {
                if lamp_queue.len() > 1 {
                    lamp_queue.pop_front().unwrap()
                } else {
                    lamp_queue.front().copied().unwrap_or(usize::MAX)
                }
            } else {
                blank_queue
                    .as_mut()
                    .and_then(|queue| queue.pop_front())
                    .unwrap_or(usize::MAX)
            };
            targets.push(target);
        }
    }
    Some((rows.into_iter().chain(table).collect(), targets))
}

/// Builds rows from the physical lamp coordinates alone.
pub fn from_lamps(lamps: &[Lamp]) -> LampMapping {
    if lamps.is_empty() {
        return (Vec::new(), Vec::new());
    }

    let mut ordered: Vec<_> = (0..lamps.len()).collect();
    ordered.sort_by_key(|&index| lamps[index].y);
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for index in ordered {
        if groups
            .last()
            .is_none_or(|group| lamps[index].y - lamps[group[0]].y > LAMP_ROW_SPREAD_UM)
        {
            groups.push(Vec::new());
        }
        groups.last_mut().unwrap().push(index);
    }
    for group in &mut groups {
        group.sort_by_key(|&index| lamps[index].x);
    }

    let mut deltas: Vec<_> = groups
        .iter()
        .flat_map(|group| {
            group.windows(2).filter_map(|pair| {
                let delta = lamps[pair[1]].x - lamps[pair[0]].x;
                (delta > 0).then_some(delta)
            })
        })
        .collect();
    deltas.sort_unstable();
    let pitch = deltas
        .get(deltas.len() / 2)
        .map_or(LAMP_PITCH_UM, |&delta| f64::from(delta));
    let min_x = lamps.iter().map(|lamp| lamp.x).min().unwrap();

    let mut rows = Vec::new();
    let mut targets = Vec::new();
    for group in groups {
        let mut row = Vec::with_capacity(group.len());
        let mut right = 0.0;
        for (position, &index) in group.iter().enumerate() {
            let lamp = lamps[index];
            let mut width = if group.len() < 2 {
                1.0
            } else {
                let neighbor = if position + 1 < group.len() {
                    group[position + 1]
                } else {
                    group[position - 1]
                };
                (f64::from((lamps[neighbor].x - lamp.x).abs()) / pitch).clamp(0.5, 1.0)
            };
            if matches!(
                lamp.usage,
                0x28 | 0x2A | 0x2B | 0x2C | 0x31 | 0x39 | 0xE0 | 0xE1 | 0xE5
            ) && group.len() > 1
            {
                let previous = if position > 0 {
                    lamps[group[position - 1]].x
                } else {
                    2 * lamp.x - lamps[group[position + 1]].x
                };
                let next = if position + 1 < group.len() {
                    lamps[group[position + 1]].x
                } else {
                    2 * lamp.x - previous
                };
                width = (f64::from(next - previous) / pitch - 1.0).max(1.0);
            }
            let left = f64::from(lamp.x - min_x) / pitch + 0.5 - width / 2.0;
            let gap = if left - right < 0.1 {
                0.0
            } else {
                left - right
            };
            row.push(KeyDef::new(usage_name(lamp.usage)).with_metrics(
                width as f32,
                gap as f32,
                1.0,
                0.0,
            ));
            right += gap + width;
            targets.push(index);
        }
        rows.push(row);
    }
    (rows, targets)
}

/// 把生成的原始行数据转换成 [`KeyDef`] 行。
fn raw_rows(rows: layout_data::RawRows) -> Vec<Vec<KeyDef>> {
    rows.iter()
        .map(|row| {
            row.iter()
                .map(|&(name, width, gap, height, top)| {
                    KeyDef::new(name).with_metrics(width, gap, height, top)
                })
                .collect()
        })
        .collect()
}

/// C# `ToIso`：`\` 改名为 Enter；Enter 前插入 `#` 并把宽度改为 1.25；
/// Shift 宽度改为 1.25 后插入 `<`。其余字段（间隔、高度、顶部）沿用原键。
pub fn to_iso(rows: &[Vec<KeyDef>]) -> Vec<Vec<KeyDef>> {
    rows.iter()
        .map(|row| {
            let mut keys = Vec::with_capacity(row.len() + 1);
            for def in row {
                match def.name.as_str() {
                    "\\" => keys.push(KeyDef {
                        name: "Enter".to_owned(),
                        ..def.clone()
                    }),
                    "Enter" => {
                        keys.push(KeyDef::new("#"));
                        keys.push(KeyDef {
                            width: 1.25,
                            ..def.clone()
                        });
                    }
                    "Shift" => {
                        keys.push(KeyDef {
                            width: 1.25,
                            ..def.clone()
                        });
                        keys.push(KeyDef::new("<"));
                    }
                    _ => keys.push(def.clone()),
                }
            }
            keys
        })
        .collect()
}

/// C# `AuraKeyboardLayouts.Data`，按源中的声明顺序保存。
pub static DATA: LazyLock<Vec<(&'static str, LayoutData)>> = LazyLock::new(|| {
    layout_data::LAYOUTS
        .iter()
        .map(|&(name, iso, rows, led_ids)| {
            let rows = raw_rows(rows);
            let rows = if iso { to_iso(&rows) } else { rows };
            (
                name,
                LayoutData {
                    rows,
                    led_ids: led_ids.to_vec(),
                },
            )
        })
        .collect()
});

/// 等价于 `Data.TryGetValue(name, out var data)`。
pub fn layout(name: &str) -> Option<&'static LayoutData> {
    DATA.iter()
        .find(|(entry, _)| *entry == name)
        .map(|(_, data)| data)
}

/// 笔记本内置键盘中需要做 ISO 变换的布局（C# `IsoLaptops`）。
const ISO_LAPTOPS: [&str; 3] = ["Strix16", "Strix18", "Zephyrus"];

/// C# `LaptopNames`：LaptopLayouts 的布局名加 Strix15，去重后排序。
pub fn laptop_names() -> Vec<&'static str> {
    let mut names: Vec<&'static str> = layout_data::LAPTOP_LAYOUTS
        .iter()
        .map(|&(_, layout)| layout)
        .chain(std::iter::once("Strix15"))
        .collect();
    // Distinct + OrderBy：排序后相邻去重结果相同
    names.sort_unstable();
    names.dedup();
    names
}

/// C# `Laptop(name, iso)`。`model` 是 `AppConfig.ContainsModel` 所用的机型字符串，
/// 匹配按 OrdinalIgnoreCase 的子串规则，取 LaptopLayouts 中首个命中项，否则为 Strix15。
/// 显式给出且存在的 `name` 原样返回，不做 ISO 变换。
pub fn laptop(name: Option<&str>, iso: bool, model: &str) -> LayoutData {
    if let Some(data) = name.and_then(layout) {
        return data.clone();
    }
    let model = model.to_uppercase();
    let name = layout_data::LAPTOP_LAYOUTS
        .iter()
        .find(|(needle, _)| model.contains(&needle.to_uppercase()))
        .map_or("Strix15", |&(_, layout)| layout);
    let data = layout(name).expect("LaptopLayouts 只引用 Data 中存在的布局");
    if !iso || !ISO_LAPTOPS.contains(&name) {
        return data.clone();
    }
    let rows = data
        .rows
        .iter()
        .map(|row| {
            row.iter()
                .flat_map(|def| match def.name.as_str() {
                    "\\" => vec![KeyDef {
                        name: "#".to_owned(),
                        ..def.clone()
                    }],
                    "Shift" => vec![
                        KeyDef {
                            width: def.width - 1.0,
                            ..def.clone()
                        },
                        KeyDef::new("<"),
                    ],
                    _ => vec![def.clone()],
                })
                .collect()
        })
        .collect();
    let led_ids = data
        .led_ids
        .iter()
        .flat_map(|&id| if id == 105 { vec![105, 106] } else { vec![id] })
        .collect();
    LayoutData { rows, led_ids }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_tables_keep_protocol_codes_and_boundaries() {
        assert_eq!(KEYS.get("A"), Some(&0x1F));
        assert_eq!(KEYS.get("Right Win"), Some(&0x80));
        assert_eq!(MEDIA_KEYS.get("M4"), Some(&0xB4));
        assert_eq!(MULTIMEDIA_TARGETS.get("Volume Down"), Some(&0xBC));
        assert_eq!(MOUSE_TARGETS.get("Mouse Middle"), Some(&0x01F2));
        assert_eq!(KEYS.get("unknown"), None);
    }

    #[test]
    fn labels_and_culture_layouts_follow_source_fallbacks() {
        assert_eq!(short_label("Num Enter"), "Enter");
        assert_eq!(short_label("Right Shift"), "Shift");
        assert_eq!(short_label("Enter"), "Enter");
        assert_eq!(culture_layout("en-GB"), 4);
        assert_eq!(culture_layout("sv-SE"), 11);
        assert_eq!(culture_layout("en-US"), -1);
        assert_eq!(legend("Y", 3), "Z");
        assert_eq!(legend("Right Alt", 3), "Alt Gr");
        assert_eq!(legend("Num 7", 99), "7");
    }

    #[test]
    fn usage_name_covers_ranges_and_unknown_values() {
        assert_eq!(usage_name(0x04), "A");
        assert_eq!(usage_name(0x1D), "Z");
        assert_eq!(usage_name(0x27), "0");
        assert_eq!(usage_name(0x45), "F12");
        assert_eq!(usage_name(0x61), "Num 9");
        assert_eq!(usage_name(0xE7), "Right Win");
        assert_eq!(usage_name(0x03), "");
    }

    #[test]
    fn zones_clamp_cells_and_preserve_lightbar_zone_ids() {
        let rows = vec![
            vec![KeyDef::new("A"), KeyDef::new("B"), KeyDef::new("C")],
            vec![KeyDef::new("Lightbar"), KeyDef::new("Lightbar")],
        ];
        assert_eq!(zones(&rows), vec![0, 2, 3, 4, 6]);
        assert!(zones(&[]).is_empty());
    }

    #[test]
    fn from_lamps_splits_rows_and_assigns_wide_key_width() {
        let lamps = [
            Lamp {
                x: 0,
                y: 0,
                usage: 0x04,
                purpose: 1,
            },
            Lamp {
                x: 19_000,
                y: 0,
                usage: 0x2C,
                purpose: 1,
            },
            Lamp {
                x: 38_000,
                y: 0,
                usage: 0x05,
                purpose: 1,
            },
            Lamp {
                x: 0,
                y: 20_000,
                usage: 0xE1,
                purpose: 1,
            },
        ];
        let (rows, targets) = from_lamps(&lamps);
        assert_eq!(targets, vec![0, 1, 2, 3]);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0][0].name, "A");
        assert_eq!(rows[0][1].name, "Space");
        assert_eq!(rows[0][1].width, 1.0);
        assert_eq!(rows[1][0].name, "Shift");
        assert_eq!(from_lamps(&[]), (Vec::new(), Vec::new()));
    }

    #[test]
    fn map_lamps_handles_missing_keys_and_no_key_lamps() {
        let layout = LayoutData {
            rows: vec![vec![KeyDef::new("A"), KeyDef::new("B")]],
            led_ids: vec![1, 2],
        };
        let lamps = [Lamp {
            x: 0,
            y: 0,
            usage: 0x04,
            purpose: 1,
        }];
        let Some((rows, targets)) = map_lamps(&layout, &lamps) else {
            panic!("expected a mapping");
        };
        assert_eq!(rows[0].len(), 2);
        assert_eq!(targets, vec![0, usize::MAX]);

        let no_keys = [Lamp {
            x: 0,
            y: 0,
            usage: 0,
            purpose: 0,
        }];
        assert_eq!(map_lamps(&layout, &no_keys), None);
    }
}
