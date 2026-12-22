//! 审计缺口测试：断言与 AsusKeyboard.cs / Azoth.cs / TUFK3.cs /
//! AuraKeyboardLayouts.cs / AsusKeyboardSettings.cs 逐字节一致。

use super::*;
use crate::keyboard_layout::{self, DATA, KeyDef};

const WHITE: Rgb = Rgb {
    r: 255,
    g: 255,
    b: 255,
};

fn kb(model: KeyboardModel) -> Keyboard {
    Keyboard::new(model)
}

fn chunk(report: u8, mode: u8, tag: u8, head: Option<(u8, u8)>) -> Vec<u8> {
    let mut packet = vec![0; 16];
    packet[..5].copy_from_slice(&[report, 0x51, 0x2c, mode, tag]);
    if let Some((speed, brightness)) = head {
        packet[5] = speed;
        packet[6] = brightness;
        packet[7] = 1;
        packet[9] = 2;
    }
    packet
}

// ---- 407 ApplyChunked：quicksand 两块 01/00 ----

#[test]
fn quicksand_on_chunked_models_sends_two_chunks_tagged_one_then_zero() {
    let azoth = kb(KeyboardModel::Azoth);
    assert_eq!(
        azoth.chunked_wave_packets(KeyboardLightingMode::Quicksand, AuraSpeed::Fast, 70),
        Some(vec![chunk(0, 7, 1, Some((10, 70))), chunk(0, 7, 0, None)])
    );
    // OMNI 报告 id 为 2，亮度只限上界
    let omni = kb(KeyboardModel::StrixScope96RxWirelessOmni);
    assert_eq!(
        omni.apply_lighting_packets(
            KeyboardLightingMode::Quicksand,
            WHITE,
            WHITE,
            WHITE,
            AuraSpeed::Slow,
            150
        ),
        vec![chunk(2, 7, 1, Some((255, 100))), chunk(2, 7, 0, None)]
    );
    // wave/ripple 仍为 02/01/00
    let ripple = azoth
        .chunked_wave_packets(KeyboardLightingMode::Ripple, AuraSpeed::Normal, 5)
        .unwrap();
    assert_eq!(
        ripple,
        vec![
            chunk(0, 5, 2, Some((30, 5))),
            chunk(0, 5, 1, None),
            chunk(0, 5, 0, None)
        ]
    );
    // 其他模式与非分块型号不走 ApplyChunked
    assert_eq!(
        azoth.chunked_wave_packets(KeyboardLightingMode::Static, AuraSpeed::Normal, 5),
        None
    );
    for model in [
        KeyboardModel::FalchionAce,
        KeyboardModel::TufK3,
        KeyboardModel::TufK3GenIi,
        KeyboardModel::Tx98,
        KeyboardModel::ClaymoreIi,
    ] {
        let keyboard = kb(model);
        assert_eq!(
            keyboard.chunked_wave_packets(KeyboardLightingMode::Quicksand, AuraSpeed::Normal, 50),
            None,
            "{model:?}"
        );
        let packets = keyboard.apply_lighting_packets(
            KeyboardLightingMode::Quicksand,
            WHITE,
            Rgb::BLACK,
            Rgb::BLACK,
            AuraSpeed::Normal,
            50,
        );
        assert_eq!(packets.len(), 1);
        assert_eq!(packets[0].len(), 19);
        assert_eq!(packets[0][3], 7);
    }
}

// ---- 427/428 TUFK1 wave：14 字节 + 26 字节 ----

#[test]
fn tuf_k1_wave_sends_magenta_header_then_four_indexed_colours() {
    let tuf = kb(KeyboardModel::TufK1);
    let packets = tuf.apply_lighting_packets(
        KeyboardLightingMode::Wave,
        Rgb::BLACK,
        Rgb::BLACK,
        Rgb::BLACK,
        AuraSpeed::Fast,
        120,
    );
    assert_eq!(
        packets,
        vec![
            vec![0, 0x51, 0x2c, 3, 0, 2, 100, 0, 0, 0, 5, 255, 0, 255],
            vec![
                0, 0x51, 0x2c, 3, 0, 2, 100, 0, 0, 0, //
                1, 255, 0, 0, //
                2, 255, 255, 0, //
                3, 0, 255, 0, //
                4, 0, 0, 255,
            ],
        ]
    );
    assert_eq!(
        tuf.chunked_wave_packets(KeyboardLightingMode::Wave, AuraSpeed::Slow, 0)
            .unwrap()[0][5],
        0
    );
    // 非 wave 走 12 字节 BuildAuraPacket；TUFK1 不是分块型号
    for mode in [KeyboardLightingMode::Static, KeyboardLightingMode::Ripple] {
        let packets = tuf.apply_lighting_packets(
            mode,
            Rgb { r: 1, g: 2, b: 3 },
            WHITE,
            WHITE,
            AuraSpeed::Normal,
            40,
        );
        assert_eq!(
            packets,
            vec![vec![0, 0x51, 0x2c, mode as u8, 0, 1, 40, 0, 0, 1, 2, 3]]
        );
    }
}

// ---- 410 SetLedColors：全同色改发 Static ----

#[test]
fn set_led_colors_uses_static_shortcut_only_when_all_colours_match() {
    let azoth = kb(KeyboardModel::Azoth);
    let ids = &keyboard_layout::layout("Azoth").unwrap().led_ids;
    let red = Rgb { r: 200, g: 0, b: 0 };
    let same = vec![red; 81];
    assert_eq!(
        azoth.set_led_colors_packets(&same, ids, AuraSpeed::Slow, 50),
        vec![vec![
            0, 0x51, 0x2c, 0, 0, 255, 50, 0, 0, 2, 200, 0, 0, 0, 0, 0, 0, 0, 0
        ]]
    );
    // 单色数组同样走快捷路径
    assert_eq!(
        azoth
            .set_led_colors_packets(&[Rgb::BLACK], ids, AuraSpeed::Normal, 100)
            .len(),
        1
    );
    // 空数组：不发送任何包
    assert!(
        azoth
            .set_led_colors_packets(&[], ids, AuraSpeed::Normal, 100)
            .is_empty()
    );
    // 不同色：C0 81 分包，LED id 来自 Azoth LedIds，亮度按 StoredBrightness 衰减
    let mut mixed = same.clone();
    mixed[80] = Rgb { r: 0, g: 0, b: 100 };
    let packets = azoth.set_led_colors_packets(&mixed, ids, AuraSpeed::Normal, 50);
    assert_eq!(packets.len(), 6);
    assert_eq!(
        &packets[0][..13],
        &[0, 0xc0, 0x81, 14, 0, 0x00, 100, 0, 0, 0x08, 100, 0, 0]
    );
    assert_eq!(packets[5][3], 11);
    assert_eq!(&packets[5][packets[5].len() - 4..], &[125, 0, 0, 50]);
    // 超出 LedIds 的位置（媒体键）回落为下标本身
    let claymore = kb(KeyboardModel::ClaymoreIi);
    let mut colors = vec![red; 91];
    colors[0] = WHITE;
    let ids = &claymore.layout(-1, None).led_ids;
    let packets = claymore.set_led_colors_packets(&colors, ids, AuraSpeed::Normal, 100);
    assert_eq!(packets[6][5 + 6 * 4], 90);
}

// ---- 412 ReadProfile：未定义模式保留原 Mode ----

#[test]
fn read_profile_keeps_profile_when_mode_byte_is_undefined() {
    let keyboard = kb(KeyboardModel::StrixScopeIi);
    let response = |mode: u8, reported: u8| {
        let mut r = vec![0; 12];
        r[1..3].copy_from_slice(&[0x12, 0]);
        r[10] = mode;
        r[11] = reported;
        r
    };
    assert_eq!(
        keyboard.parse_profile(&response(10, 3), 6),
        Some(ProfileState {
            profile: 3,
            lighting: None
        })
    );
    assert_eq!(
        keyboard.parse_profile(&response(0xf0, 1), 6),
        Some(ProfileState {
            profile: 1,
            lighting: None
        })
    );
    assert_eq!(
        keyboard
            .parse_profile(&response(15, 6), 6)
            .unwrap()
            .lighting,
        Some(KeyboardLightingMode::Direct)
    );
    assert_eq!(
        keyboard.parse_profile(&response(7, 2), 6).unwrap().lighting,
        Some(KeyboardLightingMode::Quicksand)
    );
    assert_eq!(keyboard.parse_profile(&response(0, 0), 6), None);
    assert_eq!(keyboard.parse_profile(&response(0, 7), 6), None);
    let mut wrong = response(0, 1);
    wrong[2] = 1;
    assert_eq!(keyboard.parse_profile(&wrong, 6), None);
    assert_eq!(keyboard.parse_profile(&wrong[..11], 6), None);
}

// ---- 414 AuraKeyboardLayouts.Data / ToIso / Laptop / IsoMultiLayouts ----

#[test]
fn layout_data_matches_csharp_table_counts_and_samples() {
    // C# Data 共 32 项，LedIds 合计 3046 个字节
    assert_eq!(DATA.len(), 32);
    assert_eq!(
        DATA.iter().map(|(_, d)| d.led_ids.len()).sum::<usize>(),
        3046
    );
    assert_eq!(DATA[0].0, "Strix15");
    assert_eq!(DATA[31].0, "ClaymoreNoNumpadISO");
    // 每个布局的键数与 LedIds 数一致
    for (name, data) in DATA.iter() {
        let keys: usize = data.rows.iter().map(Vec::len).sum();
        assert_eq!(keys, data.led_ids.len(), "{name}");
    }
    let expect = |name: &str, rows: usize, leds: usize, first: [u8; 3], last: [u8; 3]| {
        let data = keyboard_layout::layout(name).unwrap();
        assert_eq!(data.rows.len(), rows, "{name}");
        assert_eq!(data.led_ids.len(), leds, "{name}");
        assert_eq!(data.led_ids[..3], first, "{name}");
        assert_eq!(data.led_ids[leds - 3..], last, "{name}");
    };
    expect("Strix15", 8, 106, [2, 3, 4], [171, 170, 169]);
    expect("Strix18", 8, 122, [2, 3, 4], [170, 169, 177]);
    expect("Zephyrus", 7, 94, [0, 19, 21], [140, 160, 161]);
    expect("Azoth", 6, 81, [0x00, 0x08, 0x10], [109, 117, 125]);
    expect("AzothISO", 6, 83, [0x00, 0x08, 0x10], [109, 117, 125]);
    expect("StrixScopeII", 6, 107, [0x00, 0x18, 0x20], [149, 157, 173]);
    expect(
        "StrixScopeII96Rx",
        6,
        102,
        [0x00, 0x08, 0x10],
        [125, 133, 141],
    );
    expect("FalchionRX", 5, 68, [0x01, 0x09, 0x11], [101, 109, 117]);
    expect("TUFK3GenII", 6, 97, [0x00, 0x10, 0x18], [125, 133, 141]);
    expect(
        "ClaymoreNoNumpad",
        6,
        87,
        [0x00, 0x10, 0x18],
        [133, 141, 149],
    );
    // AzothISO 与 Azoth 的 LedIds 第 41 项不同（0x6A -> 0x6B）
    assert_eq!(keyboard_layout::layout("Azoth").unwrap().led_ids[41], 0x6a);
    assert_eq!(
        keyboard_layout::layout("AzothISO").unwrap().led_ids[41],
        0x6b
    );
    assert!(keyboard_layout::layout("Nope").is_none());

    // KeyDef 字段：默认值、显式高度、Short(top, …)
    let full = &keyboard_layout::layout("StrixFlareII").unwrap().rows;
    assert_eq!(
        full[0][1],
        KeyDef::new("F1").with_metrics(1.0, 1.0, 1.0, 0.0)
    );
    let num_plus = full[2].iter().find(|k| k.name == "Num +").unwrap();
    assert_eq!(num_plus.height, 2.0);
    let strix15 = &keyboard_layout::layout("Strix15").unwrap().rows;
    assert_eq!(
        strix15[0][0],
        KeyDef::new("Vol-").with_metrics(1.0, 2.0, 0.5, 0.0)
    );
    assert_eq!(strix15[1][0].top, 0.25);
    assert_eq!(strix15[7].len(), 6);
    assert!(strix15[7].iter().all(|k| k.name == "Lightbar"));
    // StrixScopeII96Rx 复用 StrixScopeII96 前 5 行；Strix16 复用 Scar15 前 7 行
    let rx = &keyboard_layout::layout("StrixScopeII96Rx").unwrap().rows;
    let base = &keyboard_layout::layout("StrixScopeII96").unwrap().rows;
    assert_eq!(rx[..5], base[..5]);
    let strix16 = &keyboard_layout::layout("Strix16").unwrap().rows;
    let scar15 = &keyboard_layout::layout("Scar15").unwrap().rows;
    assert_eq!(strix16[..7], scar15[..7]);
    assert_eq!(strix16[7].len(), 4);
}

#[test]
fn to_iso_moves_backslash_and_adds_hash_and_less_than_keys() {
    let ansi = &keyboard_layout::layout("Azoth").unwrap().rows;
    let iso = keyboard_layout::to_iso(ansi);
    assert_eq!(&iso, &keyboard_layout::layout("AzothISO").unwrap().rows);
    let names = |rows: &[Vec<KeyDef>]| -> Vec<String> {
        rows.iter().flatten().map(|k| k.name.clone()).collect()
    };
    assert!(names(ansi).contains(&"\\".to_owned()));
    assert!(!names(&iso).contains(&"\\".to_owned()));
    for row in &iso {
        if let Some(i) = row.iter().position(|k| k.name == "#") {
            assert_eq!(row[i], KeyDef::new("#"));
            assert_eq!(row[i + 1].name, "Enter");
            assert_eq!(row[i + 1].width, 1.25);
        }
        if let Some(i) = row.iter().position(|k| k.name == "Shift") {
            assert_eq!(row[i].width, 1.25);
            assert_eq!(row[i + 1], KeyDef::new("<"));
        }
    }
    // 原先的 "\" 改名为 Enter 并保留原宽度
    let row = ansi
        .iter()
        .position(|r| r.iter().any(|k| k.name == "\\"))
        .unwrap();
    let col = ansi[row].iter().position(|k| k.name == "\\").unwrap();
    assert_eq!(iso[row][col].name, "Enter");
    assert_eq!(iso[row][col].width, ansi[row][col].width);
}

#[test]
fn laptop_layout_lookup_follows_model_order_and_iso_rules() {
    assert_eq!(
        keyboard_layout::laptop_names(),
        vec![
            "Scar15",
            "Scar15Q",
            "Strix15",
            "Strix16",
            "Strix17",
            "Strix18",
            "Strix2019",
            "Zephyrus"
        ]
    );
    let data = |name: &str| keyboard_layout::layout(name).unwrap().clone();
    // 显式名称存在时原样返回，即便 iso = true
    assert_eq!(
        keyboard_layout::laptop(Some("Strix18"), true, ""),
        data("Strix18")
    );
    // 未知名称按机型匹配；大小写不敏感，G533Q 排在 G533 之前
    assert_eq!(
        keyboard_layout::laptop(Some("x"), false, "ROG g533qs"),
        data("Scar15Q")
    );
    assert_eq!(
        keyboard_layout::laptop(None, false, "G533ZW"),
        data("Scar15")
    );
    assert_eq!(
        keyboard_layout::laptop(None, false, "UNKNOWN"),
        data("Strix15")
    );
    // Strix15 不在 IsoLaptops，iso 不改变
    assert_eq!(
        keyboard_layout::laptop(None, true, "UNKNOWN"),
        data("Strix15")
    );
    // Strix18 ISO：Shift 宽度减 1 并插入 "<"，LED 105 之后插入 106
    let ansi = data("Strix18");
    let iso = keyboard_layout::laptop(None, true, "G814JV");
    assert_eq!(iso.led_ids.len(), ansi.led_ids.len() + 1);
    let at = ansi.led_ids.iter().position(|&id| id == 105).unwrap();
    assert_eq!(iso.led_ids[at..at + 3], [105, 106, ansi.led_ids[at + 1]]);
    let shift_row = ansi
        .rows
        .iter()
        .position(|r| r.iter().any(|k| k.name == "Shift"))
        .unwrap();
    let col = ansi.rows[shift_row]
        .iter()
        .position(|k| k.name == "Shift")
        .unwrap();
    assert_eq!(
        iso.rows[shift_row][col].width,
        ansi.rows[shift_row][col].width - 1.0
    );
    assert_eq!(iso.rows[shift_row][col + 1], KeyDef::new("<"));
    let flat =
        |rows: &[Vec<KeyDef>], name: &str| rows.iter().flatten().filter(|k| k.name == name).count();
    assert_eq!(flat(&iso.rows, "\\"), 0);
    assert_eq!(
        flat(&iso.rows, "#"),
        flat(&ansi.rows, "#") + flat(&ansi.rows, "\\")
    );
    let keys: usize = iso.rows.iter().map(Vec::len).sum();
    assert_eq!(keys, iso.led_ids.len());
}

#[test]
fn iso_multi_layouts_select_keyboard_layout_and_led_count() {
    for id in [3, 4, 5, 7, 8, 11, 12, 15, 18, 19, 20, 23, 25] {
        assert!(is_iso_layout(id), "{id}");
    }
    for id in [-1, 0, 2, 6, 17, 21, 24, 26] {
        assert!(!is_iso_layout(id), "{id}");
    }
    let azoth = kb(KeyboardModel::AzothX);
    assert_eq!(
        azoth.layout(17, None),
        keyboard_layout::layout("Azoth").unwrap()
    );
    assert_eq!(
        azoth.layout(4, None),
        keyboard_layout::layout("AzothISO").unwrap()
    );
    assert_eq!(
        azoth.layout(4, Some("Falchion")),
        keyboard_layout::layout("Falchion").unwrap()
    );
    // ForcedLayoutName 不存在时回落 StrixScopeII
    assert_eq!(
        azoth.layout(4, Some("Missing")),
        keyboard_layout::layout("StrixScopeII").unwrap()
    );
    assert_eq!(
        kb(KeyboardModel::TufK1).layout(3, None),
        keyboard_layout::layout("StrixScopeII").unwrap()
    );
    assert_eq!(kb(KeyboardModel::ClaymoreIi).layout_led_count(-1, None), 91);
    assert_eq!(kb(KeyboardModel::ClaymoreIi).layout_led_count(5, None), 93);
    assert_eq!(kb(KeyboardModel::Azoth).layout_led_count(-1, None), 81);
}

// ---- 415/416/421 Azoth ShowAmoledScreen / SetOledTime / SetOledClock ----

fn at(hour: u8, minute: u8, second: u8, millisecond: u16) -> OledDateTime {
    OledDateTime {
        year: 2026,
        month: 12,
        day: 21,
        hour,
        minute,
        second,
        millisecond,
    }
}

#[test]
fn amoled_screen_packets_only_on_extreme_models() {
    for model in [
        KeyboardModel::AzothExtreme,
        KeyboardModel::AzothExtremeSe,
        KeyboardModel::AzothExtremeOmni,
        KeyboardModel::AzothExtremeSeOmni,
    ] {
        assert!(kb(model).is_amoled(), "{model:?}");
    }
    let extreme = kb(KeyboardModel::AzothExtreme);
    assert_eq!(
        extreme.amoled_screen_packets(1, true),
        Some(vec![
            vec![0, 0x6a, 0, 0, 0, 1, 1],
            vec![0, 0x6a, 1, 0, 0, 1]
        ])
    );
    assert_eq!(
        kb(KeyboardModel::AzothExtremeOmni).amoled_screen_packets(0, false),
        Some(vec![vec![2, 0x6a, 1, 0, 0, 0]])
    );
    for model in [
        KeyboardModel::Azoth,
        KeyboardModel::AzothOmni,
        KeyboardModel::AzothX,
        KeyboardModel::Falchion,
    ] {
        assert!(!kb(model).is_amoled());
        assert_eq!(kb(model).amoled_screen_packets(1, true), None);
    }
    // SetOledAnimation：61 包后 AMOLED 型号补发 ShowAmoledScreen(0)
    assert_eq!(
        extreme.oled_animation_plan(2),
        Some(([0, 0x61, 0, 0, 0, 2], vec![vec![0, 0x6a, 1, 0, 0, 0]]))
    );
    assert_eq!(
        kb(KeyboardModel::Azoth).oled_animation_plan(5),
        Some(([0, 0x61, 0, 0, 0, 5], vec![]))
    );
    assert_eq!(extreme.oled_animation_plan(6), None);
    assert_eq!(kb(KeyboardModel::Falchion).oled_animation_plan(0), None);
}

#[test]
fn oled_time_packet_encodes_year_and_twelve_hour_format() {
    let azoth = kb(KeyboardModel::Azoth);
    // 24 小时制：fmt 0，小时不变；年份 2026 = 0x07EA
    assert_eq!(
        azoth.oled_time_packet(at(13, 5, 0, 0), "HH:mm"),
        Some([0, 0x63, 0, 0, 0, 0, 0xea, 0x07, 12, 21, 13, 5])
    );
    let twelve = |hour| {
        azoth
            .oled_time_packet(at(hour, 0, 0, 0), "h:mm tt")
            .unwrap()
    };
    assert_eq!(twelve(0)[5..], [1, 0xea, 0x07, 12, 21, 0, 0]);
    assert_eq!(twelve(11)[5..], [1, 0xea, 0x07, 12, 21, 11, 0]);
    assert_eq!(twelve(12)[5..], [2, 0xea, 0x07, 12, 21, 12, 0]);
    assert_eq!(twelve(13)[5..], [2, 0xea, 0x07, 12, 21, 1, 0]);
    assert_eq!(twelve(23)[5..], [2, 0xea, 0x07, 12, 21, 11, 0]);
    // 只检查大写 'H'
    assert_eq!(
        azoth.oled_time_packet(at(15, 0, 0, 0), "hh:mm").unwrap()[5],
        2
    );
    assert_eq!(
        kb(KeyboardModel::AzothOmni)
            .oled_time_packet(at(1, 2, 0, 0), "H:mm")
            .unwrap()[0],
        2
    );
    assert_eq!(
        kb(KeyboardModel::StrixScopeIi).oled_time_packet(at(1, 2, 0, 0), "H:mm"),
        None
    );
}

#[test]
fn oled_clock_plan_writes_config_then_time_then_amoled_screen() {
    assert_eq!(next_minute_delay_ms(0, 0), 60500);
    assert_eq!(next_minute_delay_ms(59, 999), 501);
    let azoth = kb(KeyboardModel::Azoth);
    assert_eq!(
        azoth.oled_clock_plan(false, at(9, 30, 10, 0), "HH:mm"),
        Some(OledClockPlan {
            config: ("keyboard_oled_clock_Azoth".to_owned(), 0),
            packets: vec![],
            timer_delay_ms: None,
        })
    );
    assert_eq!(
        azoth.oled_clock_plan(true, at(9, 30, 10, 250), "HH:mm"),
        Some(OledClockPlan {
            config: ("keyboard_oled_clock_Azoth".to_owned(), 1),
            packets: vec![vec![0, 0x63, 0, 0, 0, 0, 0xea, 7, 12, 21, 9, 30]],
            timer_delay_ms: Some(50250),
        })
    );
    let se = kb(KeyboardModel::AzothExtremeSe);
    let plan = se
        .oled_clock_plan(true, at(18, 0, 59, 500), "h:mm tt")
        .unwrap();
    assert_eq!(plan.config.0, "keyboard_oled_clock_AzothExtremeSE");
    assert_eq!(
        plan.packets,
        vec![
            vec![0, 0x63, 0, 0, 0, 2, 0xea, 7, 12, 21, 6, 0],
            vec![0, 0x6a, 0, 0, 0, 1, 1],
            vec![0, 0x6a, 1, 0, 0, 1],
        ]
    );
    assert_eq!(plan.timer_delay_ms, Some(1000));
    assert_eq!(
        azoth.oled_clock_tick(at(10, 1, 0, 500), "HH:mm"),
        Some(([0, 0x63, 0, 0, 0, 0, 0xea, 7, 12, 21, 10, 1], 60000))
    );
    assert_eq!(
        kb(KeyboardModel::TufK3).oled_clock_plan(true, at(0, 0, 0, 0), ""),
        None
    );
}

// ---- 14 SetupOled ----

#[test]
fn setup_oled_items_and_selection_actions() {
    let azoth = kb(KeyboardModel::Azoth);
    let items = azoth.oled_mode_items().unwrap();
    assert_eq!(items.len(), 8);
    assert_eq!(items[0], OledModeItem::Off);
    assert_eq!(items[1], OledModeItem::Animation(1));
    assert_eq!(items[6], OledModeItem::Animation(6));
    assert_eq!(items[7], OledModeItem::Clock);
    assert_eq!(kb(KeyboardModel::Falchion).oled_mode_items(), None);

    assert_eq!(azoth.oled_mode_selection(0, true, true), Some(vec![]));
    assert_eq!(azoth.oled_mode_selection(-1, false, true), Some(vec![]));
    assert_eq!(
        azoth.oled_mode_selection(0, false, true),
        Some(vec![
            OledAction::SetClock(false),
            OledAction::SetEnabled(false)
        ])
    );
    assert_eq!(
        azoth.oled_mode_selection(1, false, false),
        Some(vec![
            OledAction::SetEnabled(true),
            OledAction::SetClock(false),
            OledAction::SetAnimation(0)
        ])
    );
    assert_eq!(
        azoth.oled_mode_selection(6, false, true),
        Some(vec![
            OledAction::SetClock(false),
            OledAction::SetAnimation(5)
        ])
    );
    assert_eq!(
        azoth.oled_mode_selection(7, false, true),
        Some(vec![OledAction::SetClock(true)])
    );
    assert_eq!(
        kb(KeyboardModel::TufK1).oled_mode_selection(1, false, true),
        None
    );
    // OledEnabled = Get(switch, -1) != 0
    assert!(Keyboard::oled_enabled_from_config(None));
    assert!(Keyboard::oled_enabled_from_config(Some(1)));
    assert!(!Keyboard::oled_enabled_from_config(Some(0)));
    assert_eq!(
        kb(KeyboardModel::AzothExtremeSeOmni).oled_config_key("switch"),
        Some("keyboard_oled_switch_AzothExtremeSEOmni".to_owned())
    );
    assert_eq!(kb(KeyboardModel::Falchion).oled_config_key("switch"), None);
}

// ---- 19 ButtonResetBindings_Click / ResetAllBindings ----

#[test]
fn reset_all_bindings_remaps_tracked_keys_in_layout_order_then_saves() {
    let azoth = kb(KeyboardModel::Azoth);
    let rows = &azoth.layout(-1, None).rows;
    // 0xB7 不在 Azoth 布局，0 无法生成包
    let tracked = |code: u16| match code {
        0x1f => 0x20,
        0x6e => 0xc201,
        0xb7 => 1,
        0 => 5,
        _ => 0,
    };
    let plan = azoth.reset_all_bindings_plan(2, rows, tracked);
    assert_eq!(
        plan.resets,
        vec![
            BindingReset {
                code: 0x6e,
                packet: vec![0, 0x51, 0x20, 0x6e, 0, 0x6e, 0],
                config_key: "kb_Azoth_p2_bind_006E".to_owned(),
            },
            BindingReset {
                code: 0x1f,
                packet: vec![0, 0x51, 0x20, 0x1f, 0, 0x1f, 0],
                config_key: "kb_Azoth_p2_bind_001F".to_owned(),
            },
        ]
    );
    assert_eq!(plan.save, [0, 0x50, 0x55]);
    // 没有记录时只发送 SaveLighting
    let omni = kb(KeyboardModel::StrixScope96WirelessOmni);
    let empty = omni.reset_all_bindings_plan(0, &omni.layout(-1, None).rows, |_| 0);
    assert!(empty.resets.is_empty());
    assert_eq!(empty.save, [2, 0x50, 0x55]);
    // 重复键名只复位一次（Strix15 的 Lightbar 代码为 0，Space 去重）
    let strix15 = &keyboard_layout::layout("Strix15").unwrap().rows;
    let plan = azoth.reset_all_bindings_plan(0, strix15, |_| 1);
    let mut codes: Vec<u16> = plan.resets.iter().map(|r| r.code).collect();
    let before = codes.len();
    codes.dedup();
    assert_eq!(codes.len(), before);
    assert!(!codes.contains(&0));
    assert_eq!(azoth.binding_config_key(1, 0xc200), "kb_Azoth_p1_bind_C200");
}

// ---- 20 ApplySettings / SliderBrightness_MouseUp / SyncFromLaptopAura ----

#[test]
fn stored_lighting_keys_defaults_and_store_order() {
    let k = kb(KeyboardModel::StrixScopeIiRx);
    assert_eq!(k.type_name(), "StrixScopeIIRX");
    assert_eq!(k.config_key(3, "mode"), "kb_StrixScopeIIRX_p3_mode");
    assert_eq!(
        kb(KeyboardModel::TufK3GenIiMikuTg).type_name(),
        "TUFK3GenIIMikuTG"
    );
    assert_eq!(
        kb(KeyboardModel::FalchionRxLowProfileOmni).profile_config_key(),
        "keyboard_profile_FalchionRXLowProfileOmni"
    );
    let settings = LightingSettings {
        mode: KeyboardLightingMode::StarryNight,
        color: Rgb::RED,
        color2: Rgb::BLACK,
        color3: Rgb { r: 1, g: 2, b: 3 },
        speed: AuraSpeed::Fast,
        brightness: 75,
    };
    assert_eq!(
        k.store_lighting_config(1, &settings),
        vec![
            ("kb_StrixScopeIIRX_p1_mode".to_owned(), 6),
            ("kb_StrixScopeIIRX_p1_color".to_owned(), -65536),
            ("kb_StrixScopeIIRX_p1_color2".to_owned(), -16777216),
            ("kb_StrixScopeIIRX_p1_color3".to_owned(), -16711165),
            ("kb_StrixScopeIIRX_p1_speed".to_owned(), 2),
            ("kb_StrixScopeIIRX_p1_brightness".to_owned(), 75),
        ]
    );
    // 无配置：HasStoredLighting false，StoredMode 取当前 Mode，其余为 C# 缺省值
    let empty = k.stored_lighting(0, |_| None, KeyboardLightingMode::Wave);
    assert_eq!(
        empty,
        StoredLighting {
            has_stored: false,
            mode: Some(KeyboardLightingMode::Wave),
            color: Rgb::RED,
            color2: Rgb::BLACK,
            color3: Rgb::BLACK,
            speed: AuraSpeed::Normal,
            brightness: 100,
        }
    );
    // 存回的配置能读回同样的值
    let config = k.store_lighting_config(1, &settings);
    let get = |name: &str| config.iter().find(|(key, _)| key == name).map(|(_, v)| *v);
    let stored = k.stored_lighting(1, get, KeyboardLightingMode::Static);
    assert!(stored.has_stored);
    assert_eq!(stored.mode, Some(KeyboardLightingMode::StarryNight));
    assert_eq!(stored.color3, settings.color3);
    assert_eq!(stored.speed, AuraSpeed::Fast);
    // 未定义模式值与按 byte 截断
    let raw = |mode: i32| move |name: &str| name.ends_with("_mode").then_some(mode);
    assert_eq!(
        k.stored_lighting(0, raw(20), KeyboardLightingMode::Static)
            .mode,
        None
    );
    assert_eq!(
        k.stored_lighting(0, raw(256), KeyboardLightingMode::Wave)
            .mode,
        Some(KeyboardLightingMode::Static)
    );
    assert!(
        !k.stored_lighting(0, raw(-1), KeyboardLightingMode::Static)
            .has_stored
    );
    assert_eq!(AuraSpeed::from_config(-1), AuraSpeed::Normal);
    assert_eq!(AuraSpeed::from_config(0), AuraSpeed::Slow);
    assert_eq!(AuraSpeed::from_config(3), AuraSpeed::Normal);
    assert_eq!(Rgb::from_argb(-1), WHITE);
    assert_eq!(
        Rgb::from_argb(0x0012_3456),
        Rgb {
            r: 0x12,
            g: 0x34,
            b: 0x56
        }
    );
}

#[test]
fn apply_stored_lighting_dispatches_direct_and_skips_without_storage() {
    let k = kb(KeyboardModel::Azoth);
    let ids = &k.layout(-1, None).led_ids;
    let none = k.stored_lighting(0, |_| None, KeyboardLightingMode::Static);
    assert_eq!(
        k.apply_stored_lighting_packets(&none, &[], ids),
        Some(vec![])
    );
    let direct = StoredLighting {
        has_stored: true,
        mode: Some(KeyboardLightingMode::Direct),
        ..none
    };
    let colors = [Rgb::RED, WHITE];
    assert_eq!(
        k.apply_stored_lighting_packets(&direct, &colors, ids),
        Some(vec![vec![
            0, 0xc0, 0x81, 2, 0, 0, 255, 0, 0, 8, 255, 255, 255
        ]])
    );
    let wave = StoredLighting {
        mode: Some(KeyboardLightingMode::Wave),
        ..direct
    };
    assert_eq!(
        k.apply_stored_lighting_packets(&wave, &[], ids)
            .unwrap()
            .len(),
        3
    );
    let undefined = StoredLighting {
        mode: None,
        ..direct
    };
    assert_eq!(k.apply_stored_lighting_packets(&undefined, &[], ids), None);
}

#[test]
fn sync_from_laptop_aura_maps_modes_and_uses_raw_config_defaults() {
    for (aura, mode) in [
        (-1, KeyboardLightingMode::Static),
        (0, KeyboardLightingMode::Static),
        (1, KeyboardLightingMode::Breathing),
        (2, KeyboardLightingMode::ColorCycle),
        (3, KeyboardLightingMode::Wave),
        (4, KeyboardLightingMode::StarryNight),
        (5, KeyboardLightingMode::RainDrop),
        (6, KeyboardLightingMode::Reactive),
        (7, KeyboardLightingMode::Static),
        (8, KeyboardLightingMode::Ripple),
        (20, KeyboardLightingMode::Static),
    ] {
        assert_eq!(map_aura_mode(aura), mode, "{aura}");
    }
    let k = kb(KeyboardModel::StrixFlareIi);
    // 全部缺省 -1：Static，Color.FromArgb(-1) 为白色，速度按 Normal
    let defaults = LaptopAuraConfig::from_config(|_| None);
    assert_eq!(
        defaults,
        LaptopAuraConfig {
            mode: -1,
            speed: -1,
            color: -1,
            color2: -1
        }
    );
    let plan = k.sync_from_laptop_aura_plan(defaults, 60, Rgb::RED);
    assert_eq!(
        plan.lighting,
        vec![vec![
            0, 0x51, 0x2c, 0, 0, 30, 60, 0, 0, 2, 255, 255, 255, 255, 255, 255, 0, 0, 0
        ]]
    );
    assert!(plan.save_requires_lighting_ack);
    assert_eq!(plan.save, [0, 0x50, 0x55]);
    assert!(plan.config.is_empty());
    // Star：双色 + 背景色取 StoredColor3
    let star = LaptopAuraConfig {
        mode: 4,
        speed: 0,
        color: 0x00ff_0000,
        color2: 0x0000_ff00,
    };
    assert_eq!(
        k.sync_from_laptop_aura_plan(star, 100, Rgb { r: 7, g: 8, b: 9 })
            .lighting,
        vec![vec![
            0, 0x51, 0x2c, 6, 0, 255, 100, 16, 0, 2, 255, 0, 0, 0, 255, 0, 7, 8, 9
        ]]
    );
    // Rainbow 在分块型号上走 ApplyChunked
    let rainbow = LaptopAuraConfig { mode: 3, ..star };
    assert_eq!(
        kb(KeyboardModel::StrixScopeIi)
            .sync_from_laptop_aura_plan(rainbow, 40, Rgb::BLACK)
            .lighting,
        vec![
            chunk(0, 4, 2, Some((255, 40))),
            chunk(0, 4, 1, None),
            chunk(0, 4, 0, None)
        ]
    );
}

#[test]
fn apply_settings_and_slider_plans_follow_sync_and_loading_guards() {
    let k = kb(KeyboardModel::Falchion);
    let ids = &k.layout(-1, None).led_ids;
    let settings = LightingSettings {
        mode: KeyboardLightingMode::Breathing,
        color: Rgb { r: 1, g: 2, b: 3 },
        color2: Rgb { r: 4, g: 5, b: 6 },
        color3: Rgb::BLACK,
        speed: AuraSpeed::Slow,
        brightness: 90,
    };
    assert_eq!(
        k.apply_settings_plan(0, true, false, &settings, &[], ids),
        None
    );
    assert_eq!(
        k.apply_settings_plan(0, false, true, &settings, &[], ids),
        None
    );
    let plan = k
        .apply_settings_plan(4, false, false, &settings, &[], ids)
        .unwrap();
    assert_eq!(plan.config, k.store_lighting_config(4, &settings));
    assert_eq!(
        plan.lighting,
        vec![vec![
            0, 0x51, 0x2c, 1, 0, 255, 90, 16, 0, 2, 1, 2, 3, 4, 5, 6, 0, 0, 0
        ]]
    );
    assert!(!plan.save_requires_lighting_ack);
    let aura = LaptopAuraConfig {
        mode: 1,
        speed: 2,
        color: 0x0010_2030,
        color2: 0,
    };
    assert_eq!(
        k.slider_brightness_plan(0, true, false, &settings, &[], ids, aura),
        None
    );
    assert_eq!(
        k.slider_brightness_plan(4, false, false, &settings, &[], ids, aura),
        Some(plan)
    );
    let synced = k
        .slider_brightness_plan(4, false, true, &settings, &[], ids, aura)
        .unwrap();
    assert_eq!(synced.config, k.store_lighting_config(4, &settings));
    assert_eq!(
        synced.lighting,
        vec![vec![
            0, 0x51, 0x2c, 1, 0, 10, 90, 0, 0, 2, 0x10, 0x20, 0x30, 0, 0, 0, 0, 0, 0
        ]]
    );
    assert!(synced.save_requires_lighting_ack);
}

// ---- 模型覆盖与 C# 对齐（Falchion.cs / ClaymoreII.cs / TUFK3.cs） ----

#[test]
fn model_overrides_match_csharp_classes() {
    // AuraSpeedByte 只在 ClaymoreII 与 TUFK3 系列覆盖
    for model in [
        KeyboardModel::Falchion,
        KeyboardModel::FalchionWireless,
        KeyboardModel::StrixFlareIi,
        KeyboardModel::StrixScopeRx,
        KeyboardModel::Azoth,
    ] {
        assert_eq!(kb(model).aura_speed_byte(AuraSpeed::Slow), 255, "{model:?}");
        assert_eq!(kb(model).aura_speed_byte(AuraSpeed::Normal), 30);
        assert_eq!(kb(model).aura_speed_byte(AuraSpeed::Fast), 10);
    }
    for model in [
        KeyboardModel::ClaymoreIi,
        KeyboardModel::TufK3,
        KeyboardModel::Tx98,
    ] {
        assert_eq!(kb(model).aura_speed_byte(AuraSpeed::Slow), 12);
        assert_eq!(kb(model).aura_speed_byte(AuraSpeed::Fast), 4);
    }
    for model in [
        KeyboardModel::TufK1,
        KeyboardModel::TufK3,
        KeyboardModel::TufK3GenIiMiku,
    ] {
        assert!(!kb(model).uses_chunked_wave(), "{model:?}");
    }
    // FalchionRXLowProfileOmni 构造时 reportId = 0x02，并继承 Falchion.ParseBattery
    let lp = kb(KeyboardModel::FalchionRxLowProfileOmni);
    assert_eq!(lp.report_id, 2);
    assert_eq!(lp.battery_request(), Some([2, 0x12, 0x01]));
    let mut response = vec![0; 12];
    response[1..3].copy_from_slice(&[0x12, 1]);
    response[6] = 7;
    response[11] = 77;
    assert_eq!(lp.parse_battery(&response).unwrap().battery, 77);
    assert_eq!(
        kb(KeyboardModel::Azoth)
            .parse_battery(&response)
            .unwrap()
            .battery,
        7
    );
    // BuildAuraPacket 亮度只限上界
    let packet = kb(KeyboardModel::Azoth).build_aura_packet(
        KeyboardLightingMode::Static,
        WHITE,
        Rgb::BLACK,
        Rgb::BLACK,
        AuraSpeed::Normal,
        -1,
    );
    assert_eq!(packet[6], 255);
    assert_eq!(KeyboardLightingMode::from_byte(10), None);
    assert_eq!(
        KeyboardLightingMode::from_byte(15),
        Some(KeyboardLightingMode::Direct)
    );
}
