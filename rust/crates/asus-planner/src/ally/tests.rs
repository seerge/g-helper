use super::*;

#[test]
fn binding_decodes_types_and_distinguishes_parse_from_layout_errors() {
    for input in [
        None,
        Some(""),
        Some("ZZ-02"),
        Some("02-100"),
        Some("02-"),
        Some(" 02-98"),
    ] {
        assert_eq!(decode_binding(input), Ok(vec![0, 0]));
    }
    for (input, expected) in [
        ("00-00", [0; 10]),
        ("01-0d-88", [1, 13, 0, 0, 0, 0, 0, 0, 0, 0]),
        ("0x2-+98", [2, 0, 0x98, 0, 0, 0, 0, 0, 0, 0]),
        ("03-05", [3, 0, 0, 0, 5, 0, 0, 0, 0, 0]),
        ("04-04-8C-88-8A-06", [4, 0, 0, 0, 0, 4, 0x8c, 0x88, 0x8a, 6]),
        ("04", [4, 0, 0, 0, 0, 0, 0, 0, 0, 0]),
        ("04-FF-01", [4, 0, 0, 0, 0, 0xff, 1, 0, 0, 0]),
        ("05-19", [5, 0, 0, 0x19, 0, 0, 0, 0, 0, 0]),
        ("FF-07", [0xff, 7, 0, 0, 0, 0, 0, 0, 0, 0]),
    ] {
        assert_eq!(
            decode_binding(Some(input)),
            Ok(expected.to_vec()),
            "{input}"
        );
    }
    assert_eq!(
        decode_binding(Some("02")),
        Err(BindingLayoutError::MissingSecondByte)
    );
    assert_eq!(
        decode_binding(Some("04-05-01-02-03-04-05")),
        Err(BindingLayoutError::ChordTooLong)
    );
    assert_eq!(decode_binding(Some("04-05-01-02-03-04-ZZ")), Ok(vec![0, 0]));
}

#[test]
fn binding_catalog_preserves_protocol_codes_and_source_order() {
    assert_eq!(
        BINDING_GROUP_CODES
            .iter()
            .map(|group| group.len())
            .collect::<Vec<_>>(),
        [2, 19, 5, 21, 17, 10, 12, 45, 17]
    );
    assert_eq!(BINDING_GROUP_CODES[0], ["", "00-00"]);
    assert_eq!(&BINDING_GROUP_CODES[1][16..], ["01-13", "02-8F", "02-8E"]);
    assert_eq!(
        BINDING_GROUP_CODES[2],
        ["03-01", "03-02", "03-03", "03-04", "03-05"]
    );
    assert_eq!(
        &BINDING_GROUP_CODES[3][..3],
        [
            "04-04-8C-88-8A-0C",
            "04-04-8C-88-8A-01",
            "04-04-8C-88-8A-0B"
        ]
    );
    assert_eq!(BINDING_GROUP_CODES[6][8], "02-01");
    assert_eq!(BINDING_GROUP_CODES[8][16], "02-7D");
    assert_eq!(BIND_WIN_H, "04-02-82-33");
}

#[test]
fn binding_defaults_cover_every_zone_and_only_mouse_is_desktop() {
    use BindingZone::*;
    let config = ControllerConfig::default();
    // Each tuple carries the independently transcribed primary prefixes.
    for (zone, gamepad, mouse) in [
        (
            DPadUpDown,
            [[1, 9, 0], [1, 10, 0]],
            [[2, 0, 0x98], [2, 0, 0x99]],
        ),
        (
            DPadLeftRight,
            [[1, 11, 0], [1, 12, 0]],
            [[2, 0, 0x9a], [2, 0, 0x9b]],
        ),
        (
            StickClick,
            [[1, 7, 0], [1, 8, 0]],
            [[2, 0, 0x88], [3, 0, 0]],
        ),
        (Bumper, [[1, 5, 0], [1, 6, 0]], [[2, 0, 0x0d], [3, 0, 0]]),
        (AB, [[1, 1, 0], [1, 2, 0]], [[2, 0, 0x5a], [2, 0, 0x76]]),
        (XY, [[1, 3, 0], [1, 4, 0]], [[2, 0, 0x97], [2, 0, 0x96]]),
        (
            ViewMenu,
            [[1, 0x11, 0], [1, 0x12, 0]],
            [[1, 0x11, 0], [1, 0x12, 0]],
        ),
        (
            M1M2,
            [[2, 0, 0x8e], [2, 0, 0x8f]],
            [[2, 0, 0x8e], [2, 0, 0x8f]],
        ),
        (Trigger, [[1, 13, 0], [1, 14, 0]], [[4, 0, 0], [3, 0, 0]]),
    ] {
        for mode in [
            ControllerMode::GAMEPAD,
            ControllerMode::WASD,
            ControllerMode::AUTO,
            ControllerMode::MOUSE,
        ] {
            let report = binding_report(zone, mode, &config).unwrap().unwrap();
            let expected = if mode == ControllerMode::MOUSE {
                mouse
            } else {
                gamepad
            };
            assert_eq!(&report[5..8], &expected[0], "{zone:?} {mode:?}");
            assert_eq!(&report[27..30], &expected[1], "{zone:?} {mode:?}");
        }
    }

    let mut expected = [0; 50];
    expected[..8].copy_from_slice(&[0x5a, 0xd1, 2, 1, 0x2c, 2, 0, 0x98]);
    expected[16..20].copy_from_slice(&[5, 0, 0, 0x19]);
    expected[27..30].copy_from_slice(&[2, 0, 0x99]);
    expected[38..47].copy_from_slice(&[4, 0, 0, 0, 0, 2, 0x82, 0x23, 0]);
    assert_eq!(
        binding_report(DPadUpDown, ControllerMode::MOUSE, &config),
        Ok(Some(expected))
    );

    let trigger = binding_report(Trigger, ControllerMode::MOUSE, &config)
        .unwrap()
        .unwrap();
    assert_eq!(&trigger[10..13], &[2, 0x88, 0x0d]);
    assert_eq!(trigger[31], 2);
    let xy = binding_report(XY, ControllerMode::GAMEPAD, &config)
        .unwrap()
        .unwrap();
    assert_eq!(&xy[21..26], &[3, 0x82, 0x88, 0x1b, 0]);
    assert_eq!(&xy[43..48], &[4, 0x8c, 0x88, 0x8a, 0x44]);
    let back = binding_report(M1M2, ControllerMode::GAMEPAD, &config)
        .unwrap()
        .unwrap();
    assert_eq!((back[18], back[40]), (0x8e, 0x8f));
}

#[test]
fn binding_empty_pair_skips_but_null_disables_default_without_skipping() {
    let mut config = ControllerConfig::default();
    config.bindings.extend([
        ("bind_a", Some("")),
        ("bind_b", Some("")),
        ("bind2_a", Some("02")),
    ]);
    assert_eq!(
        binding_report(BindingZone::AB, ControllerMode::GAMEPAD, &config),
        Ok(None)
    );

    config.bindings.insert("bind_b", None);
    assert_eq!(
        binding_report(BindingZone::AB, ControllerMode::GAMEPAD, &config),
        Err(ZoneBindingError {
            zone: BindingZone::AB,
            slot: BindingSlot::LeftSecondary,
            error: BindingLayoutError::MissingSecondByte
        })
    );

    config.bindings.insert("bind2_a", Some("03-04"));
    let mut expected = [0; 50];
    expected[..5].copy_from_slice(&[0x5a, 0xd1, 2, 5, 0x2c]);
    expected[16] = 3;
    expected[20] = 4;
    assert_eq!(
        binding_report(BindingZone::AB, ControllerMode::GAMEPAD, &config),
        Ok(Some(expected))
    );
}

#[test]
fn turbo_uses_four_slots_per_zone_in_numeric_order_and_wraps() {
    let mut config = ControllerConfig::default();
    config.integers.extend([
        ("turbo_du", 49),
        ("turbo2_du", 50),
        ("turbo_dd", 149),
        ("turbo2_dd", -51),
        ("turbo_dr", 500),
        ("turbo_ls", 200),
        ("turbo2_rb", 250),
        ("turbo2_a", 300),
        ("turbo_y", 350),
        ("turbo2_mb", 400),
        ("turbo_m2", 450),
        ("turbo2_m2", 500),
        ("turbo_m1", 12_800),
        ("turbo2_m1", 12_850),
        ("turbo_lt", -49),
        ("turbo2_rt", 150),
    ]);
    let mut expected = [0; 64];
    expected[..40].copy_from_slice(&[
        0x5a, 0xd1, 0x0f, 0x20, 0, 1, 2, 255, 0, 0, 10, 0, 4, 0, 0, 0, 0, 0, 0, 5, 0, 6, 0, 0, 0,
        0, 7, 0, 0, 0, 0, 8, 9, 10, 0, 1, 0, 0, 0, 3,
    ]);
    assert_eq!(turbo_report(&config), expected);
}

#[test]
fn deadzones_vibration_and_controller_disable_use_exact_payloads() {
    let mut config = ControllerConfig::default();
    assert_eq!(
        deadzone_reports(&config, false),
        [
            vec![0x5a, 0xd1, 4, 4, 0, 100, 0, 100],
            vec![0x5a, 0xd1, 5, 4, 0, 100, 0, 100],
            vec![0x5a, 0xd1, 6, 2, 100, 100],
        ]
    );
    config.integers.extend([
        ("ls_min", -1),
        ("ls_max", 260),
        ("rs_min", 101),
        ("rs_max", 20),
        ("lt_min", 5),
        ("lt_max", 0),
        ("rt_min", 3),
        ("rt_max", 150),
        ("vibra", 257),
    ]);
    assert_eq!(
        deadzone_reports(&config, true),
        [
            vec![0x5a, 0xd1, 4, 4, 255, 4, 101, 20],
            vec![0x5a, 0xd1, 5, 4, 5, 0, 3, 150],
            vec![0x5a, 0xd1, 6, 2, 1, 1],
            vec![0x5a, 0xd1, 0x1c, 2, 1, 1],
        ]
    );
    assert_eq!(controller_disabled_report(false), [0x5a, 0xd1, 0x0b, 1, 1]);
    assert_eq!(controller_disabled_report(true), [0x5a, 0xd1, 0x0b, 1, 2]);
    assert_eq!(vibration_mode_report(false), [0x5a, 0xd1, 0x1f, 1, 0]);
    assert_eq!(vibration_mode_report(true), [0x5a, 0xd1, 0x1f, 1, 1]);
}

#[test]
fn stick_report_saturates_and_truncates_signed_big_endian_axes() {
    let mut expected = [0; 64];
    expected[..10].copy_from_slice(&[0x5a, 0xd1, 0x15, 1, 4, 0, 0x80, 0, 0x7f, 0xff]);
    assert_eq!(stick_report(1, -2.0, f32::INFINITY), expected);
    expected[..10].copy_from_slice(&[0x5a, 0xd1, 0x15, 0xff, 4, 0, 0x3f, 0xff, 0xc0, 1]);
    assert_eq!(stick_report(-1, 0.5, -0.5), expected);
    assert_eq!(&stick_report(0, -0.99999, -0.0)[6..10], &[0x80, 2, 0, 0]);
}

#[test]
fn discovery_keeps_initial_attempt_and_ten_delayed_retries() {
    let auto = ControllerMode::AUTO;
    assert_eq!(
        discover_controller(ControllerMode::SKIP, &[true]),
        HidDiscovery::Skipped
    );
    assert_eq!(
        discover_controller(auto, &[]),
        HidDiscovery::Pending { next_attempt: 1 }
    );
    assert_eq!(
        discover_controller(auto, &[true, false]),
        HidDiscovery::Found { attempt: 1 }
    );
    assert_eq!(
        discover_controller(auto, &[false, true]),
        HidDiscovery::Found { attempt: 2 }
    );
    assert_eq!(discover_controller(auto, &[false, true]).retry_delays(), 1);
    assert_eq!(
        discover_controller(auto, &[false; 10]),
        HidDiscovery::Pending { next_attempt: 11 }
    );
    assert_eq!(discover_controller(auto, &[false; 10]).retry_delays(), 9);
    let mut observations = [false; 12];
    observations[11] = true;
    assert_eq!(
        discover_controller(auto, &observations),
        HidDiscovery::Missing
    );
    observations[10] = true;
    assert_eq!(
        discover_controller(auto, &observations),
        HidDiscovery::Found { attempt: 11 }
    );
    assert_eq!(discover_controller(auto, &observations).retry_delays(), 10);
    assert_eq!(HID_RETRY_DELAY_MS, 500);
    assert_eq!(TIMER_INTERVAL_MS, 300);
}

#[test]
fn apply_mode_orders_init_zones_turbo_deadzones_and_delayed_disable() {
    let model = ModelIdentity::new("ROG Xbox Ally rc73ya", "");
    let mut config = ControllerConfig::default();
    config
        .integers
        .extend([("controller_disabled", 1), ("vibra_enhanced", 1)]);
    let plan = plan_apply_mode(
        ControllerMode::MOUSE,
        ControllerMode::AUTO,
        true,
        HidDiscovery::Found { attempt: 1 },
        &model,
        &config,
    )
    .unwrap();
    assert_eq!(plan.applied_mode.raw(), 3);
    assert_eq!(plan.binding_error, None);
    assert_eq!(
        &plan.steps[..4],
        &[
            ApplyStep::InitializeInput,
            ApplyStep::Report(vec![0x5a, 0xd1, 0x0b, 1, 1]),
            ApplyStep::ApplyAutomaticBacklight,
            ApplyStep::Report(vec![0x5a, 0xd1, 1, 1, 3]),
        ]
    );
    let zone_ids: Vec<_> = plan.steps[4..13]
        .iter()
        .map(|step| match step {
            ApplyStep::Report(bytes) if bytes.len() == 50 && bytes[..3] == [0x5a, 0xd1, 2] => {
                bytes[3]
            }
            other => panic!("unexpected step: {other:?}"),
        })
        .collect();
    assert_eq!(zone_ids, [8, 1, 2, 3, 4, 5, 6, 7, 9]);
    let mut turbo = vec![0; 64];
    turbo[..4].copy_from_slice(&[0x5a, 0xd1, 0x0f, 0x20]);
    assert_eq!(
        &plan.steps[13..],
        &[
            ApplyStep::Report(turbo),
            ApplyStep::Report(vec![0x5a, 0xd1, 4, 4, 0, 100, 0, 100]),
            ApplyStep::Report(vec![0x5a, 0xd1, 5, 4, 0, 100, 0, 100]),
            ApplyStep::Report(vec![0x5a, 0xd1, 6, 2, 100, 100]),
            ApplyStep::Report(vec![0x5a, 0xd1, 0x1c, 2, 100, 100]),
            ApplyStep::Report(vec![0x5a, 0xd1, 0x1f, 1, 1]),
            ApplyStep::DelayMs(500),
            ApplyStep::Report(vec![0x5a, 0xd1, 0x0b, 1, 2]),
        ]
    );
    assert_eq!(COMMAND_READY, [0x5a, 0xd1, 0x0a, 1]);
}

#[test]
fn apply_mode_handles_skip_absence_plain_ally_and_binding_abort() {
    let model = ModelIdentity::new("RC71L", "");
    let mut config = ControllerConfig::default();
    config
        .integers
        .extend([("controller_disabled", 1), ("vibra_enhanced", 2)]);
    let found = HidDiscovery::Found { attempt: 2 };
    for (requested, discovery) in [
        (ControllerMode::SKIP, found),
        (ControllerMode::AUTO, HidDiscovery::Missing),
        (
            ControllerMode::GAMEPAD,
            HidDiscovery::Pending { next_attempt: 8 },
        ),
    ] {
        assert_eq!(
            plan_apply_mode(
                ControllerMode::MOUSE,
                requested,
                false,
                discovery,
                &model,
                &config
            ),
            None
        );
    }

    let raw_mode = ControllerMode::from_raw(258);
    let plan = plan_apply_mode(
        ControllerMode::MOUSE,
        raw_mode,
        false,
        found,
        &model,
        &config,
    )
    .unwrap();
    assert_eq!(plan.applied_mode.raw(), 258);
    assert_eq!(plan.steps.len(), 14);
    assert_eq!(plan.steps[0], ApplyStep::Report(vec![0x5a, 0xd1, 1, 1, 2]));
    assert_eq!(
        plan.steps[13],
        ApplyStep::Report(vec![0x5a, 0xd1, 6, 2, 100, 100])
    );

    config.bindings.extend([
        ("bind_du", Some("")),
        ("bind_dd", Some("")),
        ("bind2_dl", Some("01")),
    ]);
    let plan = plan_apply_mode(
        ControllerMode::MOUSE,
        ControllerMode::GAMEPAD,
        false,
        found,
        &model,
        &config,
    )
    .unwrap();
    assert_eq!(plan.steps.len(), 2);
    assert_eq!(plan.applied_mode.raw(), 1);
    assert_eq!(
        plan.binding_error,
        Some(ZoneBindingError {
            zone: BindingZone::DPadLeftRight,
            slot: BindingSlot::LeftSecondary,
            error: BindingLayoutError::MissingSecondByte,
        })
    );
}

#[test]
fn init_mode_and_toggles_preserve_raw_mode_and_effect_order() {
    let ally = ModelIdentity::new("ROG ally rc72la", "");
    let ga401 = ModelIdentity::new("GA401QM", "");
    let mut config = ControllerConfig::default();
    assert_eq!(initial_mode(&ally, &config), Some(ControllerMode::AUTO));
    assert_eq!(initial_mode(&ga401, &config), None);
    config.integers.insert("controller_mode", 500);
    assert_eq!(
        initial_mode(&ally, &config).map(ControllerMode::raw),
        Some(500)
    );
    assert!(!is_xbox_ally(&ally));
    assert!(is_xbox_ally(&ModelIdentity::new("rc73xa", "")));

    let mut state = AllyState::default();
    assert_eq!(state.requested_mode().raw(), 0);
    assert_eq!(state.applied_mode().raw(), 3);
    assert_eq!(
        state.set_mode(ControllerMode::SKIP, true),
        [
            SetModeStep::PersistControllerMode(-1),
            SetModeStep::StopFps,
            SetModeStep::ApplyMode {
                requested: ControllerMode::SKIP,
                init: true
            },
            SetModeStep::StartFps,
            SetModeStep::StartTimer,
        ]
    );
    for expected in [0, 1, 3, -1] {
        assert_eq!(
            state.toggle_mode().unwrap()[0],
            SetModeStep::PersistControllerMode(expected)
        );
    }
    for mode in [ControllerMode::WASD, ControllerMode::from_raw(500)] {
        state.set_mode(mode, false);
        assert_eq!(state.toggle_mode(), None);
    }
    assert_eq!(
        state.toggle_mode_hotkey()[0],
        SetModeStep::PersistControllerMode(1)
    );
    state.record_applied_mode(ControllerMode::GAMEPAD);
    assert_eq!(
        state.toggle_mode_hotkey()[0],
        SetModeStep::PersistControllerMode(3)
    );
    assert_eq!(
        toggle_backlight(),
        BacklightAdjustment {
            delta: 4,
            force: true
        }
    );
}

#[test]
fn fps_limit_cycle_keeps_disabled_value_and_applies_to_both_power_sources() {
    let mut state = AllyState::default();
    assert_eq!(state.fps_limit(), -1);
    for expected in [30, 40, 45, 50, 60, 75, 90, 120, 240, 30] {
        assert_eq!(
            state.toggle_fps_limit(),
            FpsLimitRequest {
                ac_fps: expected,
                dc_fps: expected,
                global_settings: 1,
            }
        );
        assert_eq!(state.fps_limit(), expected);
    }
    state.observe_fps_limit(Some(60));
    assert_eq!(state.toggle_fps_limit().ac_fps, 75);
    state.observe_fps_limit(None);
    assert_eq!(state.fps_limit(), -1);
    for inactive in [i32::MIN, -1, 0, 121, 240] {
        assert!(!fps_limit_active(inactive));
    }
    assert!(fps_limit_active(1));
    assert!(fps_limit_active(120));
}

fn sample(fps: f32, power: i32, usage: i32) -> Telemetry {
    Telemetry {
        fps: Some(fps),
        igpu_power_watts: Some(power),
        igpu_usage_percent: Some(usage),
    }
}

#[test]
fn controller_auto_honors_three_ticks_missing_usage_and_strict_threshold() {
    let limits = TdpLimits::default();
    let mut state = AllyState::default();
    assert!(state.poll_fps());
    assert!(!state.poll_igpu_power());
    assert!(!state.poll_igpu_usage(0.0));
    assert!(state.poll_igpu_usage(0.01));
    for usage in [16, 16, 15, 16, 16] {
        assert_eq!(state.tick(sample(30.0, 0, usage), limits).apply_mode, None);
    }
    assert_eq!(
        state.tick(sample(30.0, 0, 16), limits).apply_mode,
        Some(ControllerMode::GAMEPAD)
    );
    assert_eq!(state.applied_mode(), ControllerMode::MOUSE);
    state.record_applied_mode(ControllerMode::GAMEPAD);
    assert_eq!(
        state
            .tick(
                Telemetry {
                    fps: Some(30.0),
                    ..Telemetry::default()
                },
                limits
            )
            .apply_mode,
        None
    );
    assert_eq!(state.tick(sample(0.0, 0, 90), limits).apply_mode, None);
    assert_eq!(
        state.tick(Telemetry::default(), limits).apply_mode,
        Some(ControllerMode::MOUSE)
    );
    state.set_mode(ControllerMode::WASD, false);
    assert!(!state.poll_fps());
    assert!(!state.poll_igpu_usage(60.0));
    assert_eq!(
        state.tick(sample(60.0, 0, 100), limits),
        TickPlan::default()
    );
}

#[test]
fn auto_tdp_uses_cached_limit_and_eight_high_ticks_with_strict_power_check() {
    for (settings, base, expected) in [
        (None, 0, 15),
        (None, 1, 25),
        (Some(0), 2, 10),
        (Some(-1), 7, 15),
        (Some(18), 1, 18),
    ] {
        assert_eq!(
            TdpLimits {
                configured_watts: settings,
                current_base_mode: base
            }
            .max_watts(),
            expected
        );
    }
    let mut state = AllyState::default();
    let limits = TdpLimits::default();
    assert_eq!(
        state.toggle_auto_tdp(),
        AutoTdpToggle {
            enabled: true,
            restore_performance_mode: false
        }
    );
    state.observe_fps_limit(Some(30));
    assert!(state.poll_igpu_power());
    for _ in 0..7 {
        assert_eq!(state.tick(sample(28.0, 14, 0), limits).tdp_change, None);
    }
    assert_eq!(state.cached_tdp(), Some(15));
    assert_eq!(state.tick(sample(28.0, 15, 0), limits).tdp_change, None);
    let change = state.tick(sample(28.0, 14, 0), limits).tdp_change.unwrap();
    assert_eq!(
        (change.watts, change.direction),
        (14, TdpDirection::Decrease)
    );
    assert_eq!(
        change.requests.map(|request| request.envelope()),
        [
            vec![
                0x44, 0x45, 0x56, 0x53, 8, 0, 0, 0, 0xa0, 0, 0x12, 0, 14, 0, 0, 0
            ],
            vec![
                0x44, 0x45, 0x56, 0x53, 8, 0, 0, 0, 0xa3, 0, 0x12, 0, 14, 0, 0, 0
            ],
            vec![
                0x44, 0x45, 0x56, 0x53, 8, 0, 0, 0, 0xc1, 0, 0x12, 0, 14, 0, 0, 0
            ],
        ]
    );
    let change = state
        .tick(
            Telemetry {
                fps: Some(28.0),
                ..Telemetry::default()
            },
            limits,
        )
        .tdp_change
        .unwrap();
    assert_eq!(change.watts, 13);
    assert_eq!(state.tick(sample(26.000002, 0, 0), limits).tdp_change, None);
    let change = state.tick(sample(26.0, 99, 0), limits).tdp_change.unwrap();
    assert_eq!(
        (change.watts, change.direction),
        (14, TdpDirection::Increase)
    );
    assert_eq!(
        state
            .tick(sample(26.0, 0, 0), limits)
            .tdp_change
            .unwrap()
            .watts,
        15
    );
    assert_eq!(state.tick(sample(26.0, 0, 0), limits).tdp_change, None);
    assert_eq!(
        state.toggle_auto_tdp(),
        AutoTdpToggle {
            enabled: false,
            restore_performance_mode: true
        }
    );
    assert_eq!(state.cached_tdp(), None);
}

#[test]
fn auto_tdp_clamps_minimum_before_maximum_and_skips_inactive_limits() {
    let mut state = AllyState::default();
    let limits = TdpLimits {
        configured_watts: Some(6),
        current_base_mode: 1,
    };
    let low_cap = TdpLimits {
        configured_watts: Some(4),
        current_base_mode: 1,
    };
    state.set_mode(ControllerMode::GAMEPAD, false);
    state.toggle_auto_tdp();
    assert!(state.poll_fps());
    for inactive in [None, Some(0), Some(121), Some(240)] {
        state.observe_fps_limit(inactive);
        assert!(!state.poll_igpu_power());
        assert_eq!(state.tick(sample(1.0, 0, 90), limits), TickPlan::default());
        assert_eq!(state.cached_tdp(), None);
    }
    state.observe_fps_limit(Some(120));
    for _ in 0..8 {
        assert_eq!(state.tick(sample(114.0, 0, 90), limits).tdp_change, None);
    }
    assert_eq!(state.cached_tdp(), Some(6));
    let change = state
        .tick(Telemetry::default(), low_cap)
        .tdp_change
        .unwrap();
    assert_eq!(
        (change.watts, change.direction),
        (4, TdpDirection::Increase)
    );

    state.observe_fps_limit(Some(1));
    let change = state.tick(sample(0.0, 0, 90), limits).tdp_change;
    assert_eq!(change, None);
    assert_eq!(state.cached_tdp(), Some(4));
}

#[test]
fn non_init_xbox_mode_applies_vibration_but_ignores_saved_controller_disable() {
    let model = ModelIdentity::new("RC73XA", "");
    let mut config = ControllerConfig::default();
    config
        .integers
        .extend([("controller_disabled", 1), ("vibra_enhanced", 2)]);
    let plan = plan_apply_mode(
        ControllerMode::MOUSE,
        ControllerMode::GAMEPAD,
        false,
        HidDiscovery::Found { attempt: 1 },
        &model,
        &config,
    )
    .unwrap();
    assert_eq!(plan.steps.len(), 16);
    assert_eq!(plan.steps[0], ApplyStep::Report(vec![0x5a, 0xd1, 1, 1, 1]));
    assert_eq!(
        plan.steps[14],
        ApplyStep::Report(vec![0x5a, 0xd1, 0x1c, 2, 100, 100])
    );
    assert_eq!(
        plan.steps[15],
        ApplyStep::Report(vec![0x5a, 0xd1, 0x1f, 1, 0])
    );
}

#[test]
fn timer_can_propose_tdp_and_controller_changes_on_the_same_tick() {
    let mut state = AllyState::default();
    let limits = TdpLimits::default();
    state.toggle_auto_tdp();
    state.observe_fps_limit(Some(120));
    for _ in 0..5 {
        assert_eq!(
            state.tick(sample(114.0, 0, 15), limits),
            TickPlan::default()
        );
    }
    for _ in 0..2 {
        assert_eq!(
            state.tick(sample(114.0, 0, 16), limits),
            TickPlan::default()
        );
    }
    let plan = state.tick(sample(114.0, 0, 16), limits);
    assert_eq!(plan.tdp_change.unwrap().watts, 14);
    assert_eq!(plan.apply_mode, Some(ControllerMode::GAMEPAD));
    assert_eq!(state.applied_mode(), ControllerMode::MOUSE);
}
