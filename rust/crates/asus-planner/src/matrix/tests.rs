use super::{HidInterface, anime::*, policy, slash};

const SHORT: slash::Slash = slash::Slash {
    interface: slash::Interface::Standard,
    length: slash::Length::Short,
};
const LONG: slash::Slash = slash::Slash {
    interface: slash::Interface::Aura,
    length: slash::Length::Long,
};

fn report<const N: usize>(actual: &[u8; N], prefix: &[u8]) {
    let mut expected = [0; N];
    expected[..prefix.len()].copy_from_slice(prefix);
    assert_eq!(*actual, expected);
}

#[test]
fn feature_interface_priority_and_model_gate() {
    let mut candidates = [
        HidInterface {
            vendor_id: 0x0b05,
            product_id: 0x193b,
            feature_len: Some(128),
            feature_ids: &[0x5e],
        },
        HidInterface {
            vendor_id: 0x0b05,
            product_id: 0x19b6,
            feature_len: Some(127),
            feature_ids: &[0x5d],
        },
        HidInterface {
            vendor_id: 0x0b05,
            product_id: 0x19b6,
            feature_len: Some(640),
            feature_ids: &[0x5e],
        },
    ];
    assert_eq!(slash::detect(&candidates), Some(slash::Interface::Standard));
    candidates[1].feature_len = Some(128);
    assert_eq!(slash::detect(&candidates), Some(slash::Interface::Aura));
    assert_eq!(super::provider_index(&candidates, 0x19b6, 129), Some(2));
    candidates[1].feature_len = None;
    assert_eq!(slash::detect(&candidates[1..]), None);
    assert_eq!(policy::select_device("GA401 ga405", None, &[]), None);
    assert_eq!(
        policy::select_device("GU604VI", Some("g835"), &[]),
        Some(policy::Device::Matrix(Layout::new(Model::Ga402)))
    );
    assert_eq!(policy::select_device("GU604", None, &[]), None);
    assert_eq!(slash::model_length("GU605MI"), Some(slash::Length::Short));
    assert_eq!(slash::model_length("gx651"), Some(slash::Length::Long));
}

#[test]
fn coordinates_model_shapes_and_gaps() {
    let ga401 = Layout::detect("ga401qm", Some(""));
    let ga402 = Layout::detect("GA402", None);
    let gu604 = Layout::detect("GA402", Some("GU604"));
    let strix = Layout::detect("G815", None);
    assert_eq!((ga401.rows, ga401.columns, ga401.led_count), (55, 33, 1245));
    assert_eq!((ga402.rows, ga402.columns, ga402.led_count), (61, 34, 1450));
    assert_eq!((gu604.rows, gu604.columns, gu604.led_count), (92, 39, 1711));
    assert_eq!((strix.rows, strix.columns, strix.led_count), (68, 34, 810));
    let mixed = Layout::detect("", Some("401GU604G635"));
    assert_eq!((mixed.model, mixed.led_start), (Model::Strix, 1));
    assert_eq!(ga401.address(0, 0), None);
    assert_eq!(ga401.address(1, 0), Some(1));
    assert_eq!(ga401.address(32, 0), Some(32));
    assert_eq!(ga401.address(0, 1), Some(34));
    assert_eq!(ga401.address(1, 2), Some(69));
    assert_eq!(ga401.address(1, 6), Some(204));
    assert_eq!(ga402.address(0, 11), Some(374));
    assert_eq!(ga402.address(1, 12), Some(408));
    assert_eq!(ga402.address(0, 12), None);
    assert_eq!(gu604.address(0, 1), Some(38));
    assert_eq!(gu604.address(1, 10), Some(385));
    assert_eq!(strix.address(1, 1), None);
    assert_eq!(strix.address(1, 2), Some(3));
    assert_eq!(strix.address(1, -1), None);
    assert_eq!(strix.address(33, 68), None);
    assert_eq!(planar(0, 1, 0, 0), (-1, 1));
    assert_eq!(planar(0, 3, 0, 0), (-1, 3));
    assert_eq!(planar(2, 3, 4, 1), (2, 8));
    assert_eq!(ga401.text_origin(), (10, 47));
    assert_eq!(strix.text_origin(), (9, 24));
}

#[test]
fn matrix_reports_exact_lengths_offsets_and_padding() {
    let layouts = [
        (Model::Ga401, 410, [1u16, 411, 821, 1231].as_slice(), 15u16),
        (Model::Ga402, 490, [1, 491, 981].as_slice(), 470),
        (Model::Gu604, 630, [1, 631, 1261].as_slice(), 451),
        (Model::Strix, 490, [1, 491].as_slice(), 320),
    ];
    for (model, page_len, starts, last_len) in layouts {
        let mut frame = Frame::new(Layout::new(model));
        frame.set_linear(0, 0x99);
        frame.set_linear(page_len - 1, 0xaa);
        frame.set_linear(page_len, 0xbb);
        frame.set_linear(Layout::new(model).led_count - 1, 0xcc);
        assert!(frame.present(false).is_empty());
        let reports = frame.present(true);
        assert_eq!(reports.len(), starts.len() + 1);
        for (i, &start) in starts.iter().enumerate() {
            let count = if i == starts.len() - 1 {
                last_len
            } else {
                page_len as u16
            };
            let [lo, hi] = start.to_le_bytes();
            let [nlo, nhi] = count.to_le_bytes();
            let mut expected = [0; 640];
            expected[..7].copy_from_slice(&[0x5e, 0xc0, 2, lo, hi, nlo, nhi]);
            if i == 0 {
                expected[7] = 0x99;
                expected[6 + page_len] = 0xaa;
            }
            if i == 1 {
                expected[7] = 0xbb;
            }
            if i == starts.len() - 1 {
                expected[6 + usize::from(count)] = 0xcc;
            }
            assert_eq!(reports[i], expected);
        }
        report(reports.last().unwrap(), &[0x5e, 0xc0, 3]);
    }
    report(&wake(), b"\x5eASUS Tech.Inc.");
    report(&brightness(3), &[0x5e, 0xc0, 4, 3]);
    report(&display_state(false), &[0x5e, 0xc3, 1, 0x80]);
    report(&built_in(true), &[0x5e, 0xc4, 1, 0]);
    report(&animation(3, 2, -1, 1), &[0x5e, 0xc5, 13]);
    let reserved = super::packet::<5>(0x5e, &[1, 2, 3, 4, 5]);
    assert_eq!(reserved, [0x5e, 1, 2, 3, 0]);
}

#[test]
fn rgb_threshold_stagger_diagonal_and_snapshot() {
    assert_eq!(lit_rgb([20; 3], 100, 0), None);
    assert_eq!(lit_rgb([21; 3], 100, 0), Some(21));
    assert_eq!(lit_rgb([20; 3], 100, 3), Some(21));
    assert_eq!(lit_rgb([255; 3], 200, 0), Some(255));
    let mut frame = Frame::new(Layout::new(Model::Ga402));
    frame.set_linear(10, 55);
    frame.apply_rgb(
        &[vec![[20; 3], [99; 3], [21; 3]], vec![[99; 3], [44; 3]]],
        Placement::Planar,
        100,
        0,
    );
    assert_eq!(&frame.pixels()[..4], &[0, 21, 0, 0]);
    assert_eq!(frame.pixels()[10], 0);
    assert_eq!(frame.pixels()[34], 44);
    frame.apply_rgb(
        &[vec![[44; 3], [55; 3]]],
        Placement::Diagonal { dx: 0, dy: 5 },
        100,
        0,
    );
    let snapshot = frame.snapshot();
    assert_eq!(snapshot[1][0], 0);
    assert_eq!(snapshot[2][0], 55);
    assert_eq!(frame.pixels().iter().filter(|&&p| p != 0).count(), 1);
}

#[test]
fn slash_switches_and_custom_reports() {
    let [signature, c2, d1] = LONG.wake();
    report(&signature, b"\x5dASUS Tech.Inc.");
    report(&c2, &[0x5d, 0xc2]);
    report(&d1, &[0x5d, 0xd1, 1, 0, 1]);
    let [a, b] = SHORT.init();
    report(&a, &[0x5e, 0xd7, 0, 0, 1, 0xac]);
    report(&b, &[0x5e, 0xd2, 2, 1, 8, 0xab]);
    report(&SHORT.enabled(false), &[0x5e, 0xd8, 2, 0, 1, 0x80]);
    report(
        &SHORT.options(true, 3, 256),
        &[0x5e, 0xd3, 3, 1, 8, 0xab, 0xff, 1, 1, 6, 255, 0xff, 0],
    );
    report(
        &SHORT.options(false, 1, -1),
        &[0x5e, 0xd3, 3, 1, 8, 0xab, 0xff, 1, 0, 6, 85, 0xff, 255],
    );
    report(&SHORT.power_saving(true, 99), &[0x5e, 0xd5, 0, 0, 3, 0, 99]);
    report(
        &SHORT.power_saving(false, 100),
        &[0x5e, 0xd5, 0, 0, 3, 0x80, 255],
    );
    report(&SHORT.lighting_on_battery(true), &[0x5e, 0xd8, 1, 0, 1, 0]);
    report(
        &SHORT.lighting_on_lid_close(false),
        &[0x5e, 0xd8, 0, 0, 2, 0xa5, 0x80],
    );
    let [a, b] = SHORT.battery_animation(false);
    report(&a, &[0x5e, 0xd2, 2, 1, 8, 0xa3]);
    report(&b, &[0x5e, 0xd3, 3, 1, 8, 0xa3, 2, 0xff, 0, 2, 0xff, 2]);
    let [a, b, c, d] = SHORT.custom(&[1, 2, 3, 4, 5, 6, 7, 8]);
    report(&a, &[0x5e, 0xd2, 2, 1, 8, 0xac]);
    report(
        &b,
        &[0x5e, 0xd3, 3, 1, 8, 0xac, 0xff, 0xff, 1, 5, 0xff, 0xff],
    );
    report(&c, &[0x5e, 0xd4, 0, 0, 1, 0xac]);
    report(&d, &[0x5e, 0xd3, 0, 0, 7, 1, 2, 3, 4, 5, 6, 7]);
    report(
        &LONG.continue_custom(&[1, 2]),
        &[0x5d, 0xd3, 0, 0, 35, 1, 2],
    );
    assert_eq!(slash::parse_custom("0x11-FF-+a"), Some(vec![17, 255, 10]));
    assert_eq!(slash::parse_custom("11--ff"), None);
}

#[test]
fn slash_mode_pool_and_record_fallbacks() {
    let expected = [
        0x10, 0x12, 0x13, 0x1d, 0x1a, 0x19, 0x25, 0x24, 0x26, 0x32, 0x33, 0x34, 0x42, 0x43, 0x44,
        0x06, 0x60, 0x61, 0x62, 0, 0, 0, 0,
    ];
    assert_eq!(
        expected,
        std::array::from_fn(|i| slash::mode_code(i as i32))
    );
    assert_eq!(slash::mode_code(-1), 0);
    report(&LONG.mode_query(), &[0x5d, 0xd2, 3, 0, 12]);
    report(
        &LONG.mode_update(15, None),
        &[
            0x5d, 0xd3, 4, 0, 12, 1, 6, 2, 0x42, 3, 0x13, 4, 0x11, 5, 0x12, 6, 0x13,
        ],
    );
    let mut reply = [0xab; 128];
    assert_eq!(LONG.mode_update(15, Some(reply))[7], 2);
    reply[5] = 1;
    let mut updated = [0xab; 128];
    updated[..7].copy_from_slice(&[0xab, 0xd3, 4, 0xab, 0xab, 1, 6]);
    assert_eq!(LONG.mode_update(15, Some(reply)), updated);
    assert!(!slash::record_flag(None));
    assert!(slash::valid_record(Some([0; 128])).is_none());
    assert!(slash::flag_update(None, true).is_none());
    let mut reply = [0; 128];
    reply[..12].copy_from_slice(&[0x5d, 0xd2, 2, 1, 8, 0xab, 0, 0, 1, 0, 0x19, 0]);
    assert!(slash::record_flag(Some(reply)));
    report(
        &slash::flag_update(Some(reply), false).unwrap(),
        &[0x5d, 0xd3, 3, 1, 8, 0xab, 0, 0, 0, 0, 0x19],
    );
    assert!(slash::record_update(Some(reply), 128, 9).is_none());
}

#[test]
fn slash_battery_and_audio_brackets() {
    assert_eq!(
        slash::percentage_pattern(slash::Length::Short, 2, 50.0),
        Some(vec![0, 0, 0, 85, 170, 170, 170])
    );
    assert_eq!(
        slash::percentage_pattern(slash::Length::Short, 1, 100.0 / 7.0),
        Some(vec![0, 0, 0, 0, 0, 0, 85])
    );
    assert_eq!(
        slash::percentage_pattern(slash::Length::Long, 3, 100.0),
        Some(vec![255; 35])
    );
    assert_eq!(
        slash::percentage_pattern(slash::Length::Short, 3, -0.01),
        None
    );
    report(
        &SHORT.battery_pattern(2, Some(40), Some(80)).unwrap()[3],
        &[0x5e, 0xd3, 0, 0, 7, 0, 0, 0, 85, 170, 170, 170],
    );
    report(
        &SHORT.battery_pattern(3, Some(255), None).unwrap()[3],
        &[0x5e, 0xd3, 0, 0, 7],
    );
    assert!(SHORT.battery_pattern(3, None, Some(0)).is_none());
    report(
        &SHORT.battery_pattern(3, Some(1), Some(0)).unwrap()[3],
        &[0x5e, 0xd3, 0, 0, 7, 255, 255, 255, 255, 255, 255, 255],
    );
    report(
        &SHORT.audio_pattern(1, 100.0 / 7.0, 100.0 / 14.0),
        &[0x5e, 0xd3, 0, 0, 7, 0, 0, 0, 0, 0, 0, 40],
    );
}

#[test]
fn matrix_controller_order_wake_gate_and_preview() {
    use policy::MatrixStep::*;
    let config = policy::MatrixConfig {
        brightness: 3,
        mode: 1,
        ..Default::default()
    };
    let steps = policy::set_matrix(config, true, true);
    let [
        StopTimer,
        StopAudio,
        Report(wake1),
        Report(wake2),
        Report(on),
        Report(level),
        ClearFrames,
        Report(builtin),
        Report(animation),
    ] = steps.as_slice()
    else {
        panic!("unexpected Matrix start: {steps:?}");
    };
    report(wake1, b"\x5eASUS Tech.Inc.");
    report(wake2, b"\x5eASUS Tech.Inc.");
    report(on, &[0x5e, 0xc3, 1, 0]);
    report(level, &[0x5e, 0xc0, 4, 3]);
    report(builtin, &[0x5e, 0xc4, 1, 0]);
    report(animation, &[0x5e, 0xc5, 15]);
    let config = policy::MatrixConfig {
        auto: true,
        mode: policy::CLOCK,
        ..config
    };
    let steps = policy::set_matrix(config, true, true);
    let [
        StopTimer,
        StopAudio,
        Report(wake),
        ClearFrames,
        Report(off1),
        Report(off2),
    ] = steps.as_slice()
    else {
        panic!("unexpected Matrix gate: {steps:?}");
    };
    report(wake, b"\x5eASUS Tech.Inc.");
    report(off1, &[0x5e, 0xc3, 1, 0x80]);
    report(off2, &[0x5e, 0xc3, 1, 0x80]);
    let preview = policy::set_matrix(
        policy::MatrixConfig {
            preview: true,
            ..config
        },
        false,
        true,
    );
    assert!(matches!(
        &preview[5..],
        [StopAudio, ClearFrames, Report(_), ClockTimer(1000)]
    ));
    assert_eq!(
        policy::set_matrix(config, true, false),
        [StopTimer, StopAudio]
    );
    let matrix = Some(policy::Device::Matrix(Layout::new(Model::Ga401)));
    assert!(policy::lid_reapply(matrix, false, true));
    assert!(!policy::lid_reapply(matrix, false, false));
    assert!(!policy::lid_reapply(
        Some(policy::Device::Slash(SHORT)),
        true,
        true
    ));
    assert!(policy::battery_auto_reapply(matrix));
    assert!(
        policy::MatrixConfig {
            auto: true,
            ac_online: true,
            lid_gate: true,
            lid_closed: true,
            ..config
        }
        .gated()
    );
    assert_eq!(
        policy::matrix_tick(policy::PICTURE),
        policy::MatrixTick::NextFrame
    );
    assert_eq!(
        policy::matrix_tick(policy::TEXT),
        policy::MatrixTick::NextFrame
    );
    assert_eq!(
        policy::matrix_tick(policy::CLOCK),
        policy::MatrixTick::Clock
    );
    assert_eq!(policy::matrix_tick(policy::AUDIO), policy::MatrixTick::None);
    assert_eq!(policy::text_timer_ms(true), Some(100));
    assert_eq!(policy::text_timer_ms(false), None);
}

#[test]
fn slash_controller_order_and_dynamic_modes() {
    use policy::SlashStep::*;
    let config = policy::SlashConfig {
        brightness: 1,
        interval: 9,
        ..Default::default()
    };
    let run = |mode, custom| {
        policy::set_slash(
            SHORT,
            policy::SlashConfig {
                mode,
                custom,
                ..config
            },
            false,
            true,
            Default::default(),
        )
    };
    let steps = run(slash::STATIC, Some(""));
    let [
        StopAudio,
        Send(enabled),
        Send(init0),
        Send(init1),
        Send(query),
        Read(read),
        Send(update),
        Send(options),
        Send(save),
    ] = steps.as_slice()
    else {
        panic!("unexpected Slash startup: {steps:?}");
    };
    report(enabled, &[0x5e, 0xd8, 2, 0, 1, 0]);
    report(init0, &[0x5e, 0xd7, 0, 0, 1, 0xac]);
    report(init1, &[0x5e, 0xd2, 2, 1, 8, 0xab]);
    report(query, &[0x5e, 0xd2, 3, 0, 12]);
    report(read, &[0x5e, 0xd2, 3, 0, 12]);
    report(
        update,
        &[
            0x5e, 0xd3, 4, 0, 12, 1, 6, 2, 0x42, 3, 0x13, 4, 0x11, 5, 0x12, 6, 0x13,
        ],
    );
    report(
        options,
        &[0x5e, 0xd3, 3, 1, 8, 0xab, 255, 1, 1, 6, 85, 255, 9],
    );
    report(save, &[0x5e, 0xd4, 0, 0, 1, 0xab]);
    let custom = run(slash::STATIC, Some("00-fF"));
    let Some(Send(payload)) = custom.get(5) else {
        panic!("missing custom payload")
    };
    report(payload, &[0x5e, 0xd3, 0, 0, 7, 0, 255]);
    assert_eq!(run(slash::STATIC, Some("invalid")).len(), 2);
    assert!(matches!(
        &run(slash::BATTERY_LEVEL, None)[2..],
        [StartBatteryTimer(180_000), BatteryTick]
    ));
    assert!(matches!(
        &run(slash::AUDIO_SPECTRUM, None)[2..],
        [
            Send(_),
            Send(_),
            Send(_),
            Send(_),
            StartAudio {
                mode: 22,
                brightness: 1
            }
        ]
    ));
    assert!(matches!(
        &run(slash::DARK, None)[2..],
        [Send(_), Send(_), Send(_), Read(_)]
    ));
    let steps = policy::set_slash(LONG, Default::default(), true, true, Default::default());
    let [StopAudio, Send(_), Send(_), Send(_), Send(disabled)] = steps.as_slice() else {
        panic!("unexpected Slash off sequence");
    };
    report(disabled, &[0x5d, 0xd8, 2, 0, 1, 0x80]);
    assert_eq!(
        policy::set_slash(LONG, config, true, false, Default::default()),
        [StopAudio]
    );
    assert_eq!(
        policy::battery_tick(None, 19, 1, None, None),
        policy::BatteryTick::NoDevice
    );
    assert_eq!(
        policy::battery_tick(Some(SHORT), 0, 1, None, None),
        policy::BatteryTick::StopTimer
    );
    let policy::BatteryTick::Update(reports) =
        policy::battery_tick(Some(SHORT), 19, 1, Some(100), None)
    else {
        panic!("missing battery update")
    };
    report(
        &reports[3],
        &[0x5e, 0xd3, 0, 0, 7, 85, 85, 85, 85, 85, 85, 85],
    );
}

#[test]
fn picture_geometry_delay_and_frame_loop() {
    use policy::PictureStep::*;
    let layout = Layout::new(Model::Ga402);
    let plan = picture_geometry(layout, (102, 61), 100.0, (3, 2), false).unwrap();
    assert_eq!(plan.canvas, (68, 61));
    assert_eq!(plan.rectangle, [-2.0, -2.0, 68.0, 61.0]);
    let square = picture_geometry(layout, (42, 42), 100.0, (3, -2), true).unwrap();
    assert_eq!(square.canvas, (72, 34));
    assert_eq!(square.rectangle, [19.0, 0.0, 34.0, 34.0]);
    assert_eq!(square.placement, Placement::Diagonal { dx: -3, dy: 32 });
    assert_eq!(
        picture_geometry(layout, (42, 41), 100.0, (0, 0), true)
            .unwrap()
            .canvas,
        (72, 45)
    );
    assert_eq!(picture_geometry(layout, (0, 41), 100.0, (0, 0), true), None);
    assert_eq!(
        policy::picture_frame_delay(None, Some(&[4, 0, 0, 0])),
        Some(50)
    );
    assert_eq!(
        policy::picture_frame_delay(Some(3), Some(&[9, 0, 0, 0, 99])),
        Some(90)
    );
    assert_eq!(
        policy::process_picture(2, None, Some(&[1, 0])),
        [
            DisableAnimation,
            ClearFrames,
            Generate(0),
            AddFrame,
            Generate(1),
            AddFrame
        ]
    );
    assert_eq!(
        policy::process_picture(1, None, None),
        [DisableAnimation, ClearFrames, Generate(0), Present]
    );
    let mut frame = Frame::new(layout);
    let mut frames = Frames::default();
    assert_eq!(frames.next_frame(), None);
    frame.set_linear(0, 140);
    frames.add(&frame);
    frame.set_linear(0, 17);
    frames.add(&frame);
    for value in [140, 17, 140] {
        assert_eq!(frames.next_frame().unwrap().pixels()[0], value);
    }
    frames.clear();
    assert_eq!((frames.len(), frames.index()), (0, 0));
}

#[test]
fn text_projection_scroll_phase_and_clock_plans() {
    let layout = Layout::new(Model::Ga402);
    let mut raster = vec![Vec::new(); 40];
    raster[0] = vec![[99; 3]];
    raster[39] = vec![[20; 3], [60; 3]];
    let lines = [
        text_pixels(&raster),
        vec![LitPixel {
            x: 2,
            y: 40,
            value: 22,
        }],
    ];
    assert_eq!(
        lines[0],
        [
            LitPixel {
                x: 0,
                y: 0,
                value: 99
            },
            LitPixel {
                x: 1,
                y: 39,
                value: 60
            }
        ]
    );
    let frame = still_text(layout, lines.clone(), [(0, 0); 2], false, None);
    assert_eq!(frame.snapshot()[3][6], 60);
    assert_eq!(frame.snapshot()[5][6], 22);
    let frame = still_text(layout, lines.clone(), [(0, 0); 2], false, Some((2, 1, 1)));
    assert_eq!(frame.snapshot()[6][7], 22);
    let frame = still_text(layout, lines.clone(), [(0, 0); 2], true, None);
    assert_eq!(frame.snapshot()[5][6], 99);
    assert_eq!(
        hit_test_text(layout, lines.clone(), [(0, 0); 2], false, (6, 5)),
        2
    );
    assert_eq!(
        hit_test_text(layout, [vec![], vec![]], [(0, 0); 2], false, (0, 0)),
        1
    );
    let frames = scroll_text(layout, lines, [3, 4], [(0, 0); 2], true, 80).unwrap();
    assert_eq!((frames.len(), frames.index()), (77, 3));
    assert!(scroll_text(layout, [vec![], vec![]], [3, 4], [(0, 0); 2], false, 4).is_none());
    assert!(
        scroll_text(
            layout,
            [
                vec![LitPixel {
                    x: 0,
                    y: 0,
                    value: 1
                }],
                vec![]
            ],
            [3, 4],
            [(i32::MIN, i32::MAX); 2],
            false,
            0
        )
        .is_none()
    );
    let text =
        text_raster_plan(layout, 1, None, Some(40), Some(8), Some(("L2", Some(20)))).unwrap();
    assert_eq!(
        (
            text.text,
            text.font,
            text.nominal_size,
            text.height,
            text.baseline_y
        ),
        ("Hello!", "Impact", 30, 50, -7.5)
    );
    assert!(text_raster_plan(layout, 2, None, None, None, None).is_none());
    assert_eq!(text_prefix(2), "matrix_text2");
    assert_eq!(policy::clock_time_format(None, 1, true), "HH  mm");
    assert_eq!(policy::clock_date_format(None), "yy.MM.dd");
    assert_eq!(policy::clock_format_result(None, true), Err("HH:mm"));
    assert_eq!(policy::clock_format_result(None, false), Err("yy.MM.dd"));
    assert_eq!(policy::clock_format_result(Some(""), true), Ok(""));
    assert_eq!(
        policy::clock_time_format(Some("H:mm:ss"), 2, false),
        "H:mm:ss"
    );
    assert_eq!(
        policy::clock_lines(Model::Strix, true, false),
        [policy::ClockLine {
            content: policy::ClockContent::Battery,
            size: 13.0,
            bottom: -1.5
        }]
    );
    assert_eq!(
        policy::clock_lines(Model::Ga401, false, true),
        [
            policy::ClockLine {
                content: policy::ClockContent::Time,
                size: 15.0,
                bottom: 6.0
            },
            policy::ClockLine {
                content: policy::ClockContent::Date,
                size: 11.5,
                bottom: 0.0
            },
        ]
    );
    let bounds = [
        LitPixel {
            x: 0,
            y: 10,
            value: 255,
        },
        LitPixel {
            x: 0,
            y: 15,
            value: 255,
        },
    ];
    assert_eq!(
        battery_geometry(20, &bounds, 50.0),
        Some(BatteryGeometry {
            canvas_width: 42,
            outline: [2, 9, 14, 7],
            terminal: [17, 11, 2, 3],
            fill: Some([4, 11, 5, 4]),
            label_x: 22,
        })
    );
    assert!(battery_geometry(20, &bounds[..1], 50.0).is_none());
}

#[test]
fn bars_spectrum_and_audio_timing() {
    use policy::{AudioFrame, AudioState, AudioTarget};
    let layout = Layout::new(Model::Ga402);
    let mut frame = Frame::new(layout);
    frame.draw_bar(5, 4.9);
    let rows = frame.snapshot();
    assert_eq!(&rows[20][10..12], &[255, 255]);
    assert_eq!(&rows[21][10..12], &[41, 0]);
    assert_eq!(&rows[18][10..12], &[255, 255]);
    assert_eq!(rows[24][10], 0);
    let mut strix = Frame::new(Layout::new(Model::Strix));
    strix.draw_bar(1, 1.0);
    assert_eq!(strix.snapshot()[28][1], 8);
    assert_eq!(strix.snapshot()[29][1], 8);
    strix.clear();
    strix.draw_spectrogram_row(0, &[177, 90]);
    assert_eq!(strix.snapshot()[28][0], 177);
    assert_eq!(strix.snapshot()[26][0], 0);
    frame.clear();
    frame.draw_spectrogram_row(0, &[15, 240]);
    assert_eq!(frame.snapshot()[10][0], 240);
    assert_eq!(frame.snapshot()[49][19], 15);
    let mut state = AudioState::default();
    let spectrum = AudioTarget::Slash {
        device: LONG,
        mode: slash::AUDIO_SPECTRUM,
        brightness: 3,
    };
    let mut samples = [0.0; 20];
    samples[..2].fill(0.01);
    assert_eq!(state.sample(29, samples, spectrum), None);
    let Some(AudioFrame::Slash(payload)) = state.sample(30, samples, spectrum) else {
        panic!("missing spectrum")
    };
    report(&payload, &[0x5d, 0xd3, 0, 0, 35, 0, 0, 0, 0, 0, 0, 143]);
    assert_eq!(state.sample(59, samples, spectrum), None);
    let target = AudioTarget::matrix(layout, 1);
    let mut audio = AudioState::default();
    for i in 1..20 {
        assert_eq!(audio.sample(30 * i, samples, target), None);
    }
    let Some(AudioFrame::Matrix(frame)) = audio.sample(600, samples, target) else {
        panic!("missing spectrogram")
    };
    assert_eq!(frame.snapshot()[59][24], 255);
    assert_eq!(audio.sample(849, samples, target), None);
    assert_eq!(audio.sample(850, samples, target), None);
    assert!(audio.sample(879, samples, target).is_some());
    let mut audio = AudioState::default();
    let Some(AudioFrame::Matrix(frame)) =
        audio.sample(30, [0.0004; 20], AudioTarget::matrix(layout, 2))
    else {
        panic!("missing bars")
    };
    assert!(frame.pixels().iter().all(|&p| p == 0));
}
