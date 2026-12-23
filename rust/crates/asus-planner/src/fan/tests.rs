use super::*;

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
fn chart_y_label_preserves_off_rpm_rounding_and_percentage_modes() {
    assert_eq!(chart_y_label(0, 800, 4_800, true, " RPM"), "OFF");
    assert_eq!(chart_y_label(50, 800, 4_800, true, " RPM"), "280000 RPM");
    assert_eq!(chart_y_label(70, 800, 4_800, false, " RPM"), "70%");
}
