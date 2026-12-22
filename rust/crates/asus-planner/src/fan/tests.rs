use super::*;

fn options() -> FanOptions<'static> {
    FanOptions {
        apply: true,
        force: false,
        apply_power: false,
        base: 2,
        curves: [&[20; 16], &[40; 16], &[60; 16]],
        scale: 50,
        mid: true,
        xgm_curve: None,
        xgm_hid: None,
        xg_connected: false,
        hysteresis_supported: true,
        hysteresis: (2, 3),
    }
}

#[test]
fn fan_fallback_rereads_unscaled_inputs_and_requires_both_results() {
    let model = ModelIdentity::new("FX507Z", "");
    let mut feedback = Feedback::default();
    let planned = auto(&model, options(), feedback);
    assert_eq!(planned.outcome, Outcome::AwaitCurves);
    assert_eq!(planned.acpi.len(), 3);
    assert_eq!(&planned.acpi[0].args[12..], &[10; 8]);
    assert_eq!(&planned.acpi[2].args[12..], &[30; 8]);
    feedback.curve = [Some(1), Some(0)];
    let plans = auto(&model, options(), feedback);
    assert_eq!(plans.outcome, Outcome::AwaitRanges);
    assert_eq!(plans.acpi[3].args, [0x22, 0, 0x11, 0, 51, 51]);
    assert_eq!(plans.acpi[4].args, [0x23, 0, 0x11, 0, 102, 102]);
    feedback.range = [Some(1), Some(1)];
    let plans = auto(&model, options(), feedback);
    assert_eq!(plans.outcome, Outcome::RangeOnly);
    assert_eq!(
        &plans.acpi[5].args[4..],
        &[2, 3, 0, 0, 2, 3, 0, 0, 2, 3, 0, 0, 0, 0, 0, 0]
    );
    feedback.range = [Some(0), Some(1)];
    let plans = auto(&model, options(), feedback);
    assert_eq!(plans.outcome, Outcome::Reset);
    assert_eq!(plans.acpi[5].args, [0x75, 0, 0x12, 0, 2, 0, 0, 0]);
    assert_eq!(plans.acpi[6].args[0], 0x34);
    assert_eq!(
        plans.after_one_second[0].args,
        [0xa0, 0, 0x12, 0, 80, 0, 0, 0]
    );
    assert_eq!(
        plans.after_one_second[1].args,
        [0xa3, 0, 0x12, 0, 80, 0, 0, 0]
    );
}

#[test]
fn invalid_curves_are_local_failures_and_hysteresis_is_gated() {
    let model = ModelIdentity::new("GA401QM", "");
    let yes = Feedback {
        curve: [Some(1); 2],
        range: [Some(1); 2],
    };
    let mut o = options();
    o.hysteresis_supported = false;
    assert_eq!(auto(&model, o, yes).acpi.len(), 3);
    o.hysteresis_supported = true;
    o.hysteresis = (1, 0);
    o.mid = false;
    assert_eq!(auto(&model, o, yes).outcome, Outcome::CustomCurves);
    assert_eq!(auto(&model, o, yes).acpi.len(), 2);
    o.curves = [&[], &[0; 16], &[]];
    let failed = auto(&model, o, yes);
    assert_eq!(failed.outcome, Outcome::Reset);
    assert_eq!(failed.acpi.len(), 1);
}

#[test]
fn xg_hid_reset_and_acpi_workaround_have_independent_gates() {
    let device = xgm::Device::first(&[xgm::Interface {
        vendor: 0xb05,
        product: 0x1970,
        can_open: true,
        max_feature: 300,
    }]);
    let model = ModelIdentity::new("GA401QM", "");
    let yes = Feedback {
        curve: [Some(1); 2],
        ..Default::default()
    };
    let mut o = FanOptions {
        apply: false,
        xgm_hid: device,
        xgm_curve: Some(&[1; 16]),
        ..options()
    };
    let disabled = auto(&model, o, yes);
    assert!(disabled.acpi.is_empty());
    assert_eq!(disabled.xgm.unwrap()[2], 2);
    o.force = true;
    let forced = auto(&model, o, yes);
    assert_eq!(forced.xgm.unwrap()[2], 1);
    assert!(forced.after_one_second.is_empty());
    o.xgm_hid = None;
    o.xg_connected = true;
    assert_eq!(auto(&model, o, yes).after_one_second.len(), 2);
    o.apply_power = true;
    assert!(auto(&model, o, yes).after_one_second.is_empty());
}

#[test]
fn calibration_finishes_after_fifteen_consecutive_unchanged_peaks() {
    let start = calibration_start(50);
    assert_eq!(start.requests.len(), 4);
    assert_eq!(
        &start.requests[3].args[4..],
        &[
            20, 30, 40, 50, 60, 70, 80, 90, 50, 50, 50, 50, 50, 50, 50, 50
        ]
    );
    let mut state = start.state;
    for _ in 0..14 {
        let CalibrationStep::SampleAgainInOneSecond(next) = state.observe([0, 0, -1]) else {
            panic!()
        };
        state = next;
    }
    for i in 0..15 {
        let CalibrationStep::SampleAgainInOneSecond(next) = state.observe([30, 103, 104]) else {
            panic!()
        };
        assert_eq!(next.unchanged, i);
        state = next;
    }
    assert_eq!(
        state.observe([26, 102, 0]),
        CalibrationStep::FinishAndReapply([None, Some(103), None])
    );
}

#[test]
fn model_specific_ranges_and_display_rounding() {
    let r = ranges(
        &ModelIdentity::new("GA401IHR", ""),
        [None, Some(105), Some(-1)],
    );
    assert_eq!(r[0].max, 78);
    assert_eq!(
        r[1],
        Range {
            min: 18,
            max: 58,
            corrected: true
        }
    );
    assert_eq!(
        ranges(&ModelIdentity::new("GA401QM", ""), [None; 3])[0].max,
        71
    );
    assert_eq!(
        ranges(&ModelIdentity::new("GU605", ""), [None; 3])[2],
        Range {
            min: 22,
            max: 92,
            corrected: false
        }
    );
    assert_eq!(format_fan(1, 8, false).unwrap().text, "12%");
    assert_eq!(format_fan(0, 0, false).unwrap().text, "NaN%");
    assert_eq!(
        format_fan(104, 58, true).unwrap(),
        Reading {
            text: "10400RPM".into(),
            new_max: Some(104)
        }
    );
    assert_eq!(
        format_fan(105, 58, false).unwrap(),
        Reading {
            text: "100%".into(),
            new_max: None
        }
    );
    assert_eq!(format_fan(-1, 58, true), None);
    assert_eq!(
        default_curve(2, false),
        [30, 49, 59, 66, 71, 80, 90, 100, 0, 0, 3, 12, 20, 28, 34, 41]
    );
    assert_eq!(default_curve(1, true)[15], 95);
    assert_eq!(default_curve(4, false)[15], 69);
}

#[test]
fn profile_selection_uses_firmware_only_for_reset_or_invalid_saved_curves() {
    let saved = [20, 30, 40, 50, 60, 70, 80, 90, 1, 2, 3, 4, 5, 6, 7, 8];
    assert_eq!(
        select_profile_curve(&saved, Some(&[0; 16]), [9; 16], false, false),
        saved
    );
    let firmware = [20, 20, 20, 40, 60, 70, 80, 90, 1, 2, 3, 4, 5, 6, 7, 8];
    let selected = select_profile_curve(&[0; 16], Some(&firmware), [9; 16], false, false);
    assert_eq!(&selected[..4], &[20, 26, 32, 40]);
    assert_eq!(&selected[8..], &firmware[8..]);
    assert_eq!(
        select_profile_curve(&[0; 15], None, [9; 16], false, false),
        [9, 15, 21, 27, 33, 39, 45, 51, 9, 9, 9, 9, 9, 9, 9, 9]
    );
}

#[test]
fn curve_adjustments_clamp_and_keep_points_monotonic() {
    let mut curve = [
        30, 40, 50, 60, 70, 80, 90, 100, 10, 20, 30, 40, 50, 60, 70, 80,
    ];
    assert!(adjust_curve_point(&mut curve, 3, 50, 80, true));
    assert_eq!(curve[3], 69);
    assert_eq!(curve[11], 100);
    assert!(curve[..7].windows(2).all(|pair| pair[0] <= pair[1]));
    assert!(curve[8..].windows(2).all(|pair| pair[0] <= pair[1]));
    adjust_all(&mut curve, -100, -100);
    assert_eq!(&curve[..8], &[20; 8]);
    assert_eq!(&curve[8..], &[0; 8]);
    assert!(!adjust_curve_point(&mut curve, 8, 1, 1, false));
}

#[test]
fn power_limits_clamp_and_keep_slider_relationships() {
    let bounds = PowerLimitBounds {
        total_min: 5,
        total_max: 150,
        cpu_min: 5,
        cpu_max: 150,
        cross_min: 0,
        cross_max: 40,
        gpu_cpu_min: 0,
        gpu_cpu_max: 10,
        cpu_temp_min: 75,
        cpu_temp_max: 97,
        gpu_cpu_step: 5,
    };
    let initial = clamp_power_limits(
        PowerLimits {
            total: 0,
            slow: 151,
            cpu: 151,
            fast: -1,
            cross: 41,
            gpu_cpu: -1,
            cpu_temp: 100,
        },
        bounds,
    );
    assert_eq!(
        initial,
        PowerLimits {
            total: 5,
            slow: 150,
            cpu: 150,
            fast: 5,
            cross: 40,
            gpu_cpu: 0,
            cpu_temp: 97,
        }
    );

    let total = adjust_power_limit(initial, PowerLimitField::Total, 100, bounds);
    assert_eq!(total.total, 100);
    assert_eq!(total.slow, 150);
    assert_eq!(total.fast, 100);
    assert_eq!(total.cpu, 100);

    let slow = adjust_power_limit(total, PowerLimitField::Slow, 80, bounds);
    assert_eq!(slow.total, 80);
    assert_eq!(slow.slow, 80);
    assert_eq!(slow.fast, 100);

    let fast = adjust_power_limit(slow, PowerLimitField::Fast, 60, bounds);
    assert_eq!(fast.total, 60);
    assert_eq!(fast.slow, 60);
    assert_eq!(fast.fast, 60);
    assert_eq!(snap_gpu_cpu_limit(9, bounds.gpu_cpu_step), 5);
}

#[test]
fn fan_presence_keeps_middle_and_xg_mobile_gates_independent() {
    assert_eq!(
        fan_presence_plan(&[0; 16], false, false, false),
        FanPresence {
            mid: false,
            xgm: false,
            chart_count: 2
        }
    );
    assert_eq!(
        fan_presence_plan(&[1; 16], false, false, true),
        FanPresence {
            mid: true,
            xgm: true,
            chart_count: 4
        }
    );
    assert_eq!(
        fan_presence_plan(&[0; 15], true, true, false).chart_count,
        4
    );
}

#[test]
fn hysteresis_settings_keep_firmware_fallback_and_visibility_gate() {
    assert_eq!(
        hysteresis_settings(0, 4, -1, -1, 1, 5),
        Some(HysteresisSettings { up: 3, down: 4 })
    );
    assert_eq!(
        hysteresis_settings(2, 2, 0, 9, 1, 5),
        Some(HysteresisSettings { up: 1, down: 5 })
    );
    assert_eq!(hysteresis_settings(-1, 2, 3, 3, 1, 5), None);
}

#[test]
fn power_visibility_preserves_all_amd_and_vendor_specific_labels() {
    let all_amd = power_visibility(true, true, true, true, true, false, true);
    assert_eq!(
        all_amd,
        PowerVisibility {
            total: true,
            cpu: true,
            slow: false,
            fast: false,
            cross: true,
            gpu_cpu: false,
            cpu_temp: true,
            apply_power: true,
            total_label: "Platform (CPU + GPU)",
            slow_label: "sPPT (CPU long boost)",
            fast_label: "fPPT (CPU short boost)",
            cpu_label: "CPU",
        }
    );
    let amd = power_visibility(true, false, false, true, false, true, false);
    assert!(amd.slow && amd.fast && amd.apply_power);
    assert_eq!(amd.total_label, "SPL (CPU sustained)");
    let intel = power_visibility(false, false, false, false, false, false, false);
    assert!(!intel.total && !intel.slow && !intel.fast && !intel.apply_power);
    assert_eq!(intel.total_label, "PL1 (CPU sustained)");
}

#[test]
fn chart_y_label_preserves_off_rpm_rounding_and_percentage_modes() {
    assert_eq!(chart_y_label(0, 800, 4_800, true, " RPM"), "OFF");
    assert_eq!(chart_y_label(50, 800, 4_800, true, " RPM"), "280000 RPM");
    assert_eq!(chart_y_label(70, 800, 4_800, false, " RPM"), "70%");
}

#[test]
fn overlay_fan_rpm_multiplies_without_filtering() {
    assert_eq!(overlay_fan_rpm(32), 3_200);
    assert_eq!(overlay_fan_rpm(0), 0);
    assert_eq!(overlay_fan_rpm(-1), -100);
    assert_eq!(overlay_fan_rpm(i32::MAX), i32::MAX);
}
