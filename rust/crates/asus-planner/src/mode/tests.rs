use super::*;

#[test]
fn charger_bit_and_profile_keys_include_unknown_and_shared_ac() {
    assert_eq!(source(Line::Offline, Some(2)), Source::Battery);
    for mode in [None, Some(-1), Some(0), Some(1), Some(3)] {
        assert_eq!(source(Line::Online, mode), Source::Barrel);
    }
    for mode in [2, 4, 6] {
        assert_eq!(source(Line::Online, Some(mode)), Source::UsbC);
        assert_eq!(
            performance_key(Line::Online, Some(mode), true),
            "performance_2"
        );
        assert_eq!(
            performance_key(Line::Online, Some(mode), false),
            "performance_1"
        );
    }
    assert_eq!(performance_key(Line::Unknown, None, true), "performance_0");
    assert_eq!(
        performance_key(Line::Unknown, None, false),
        "performance_255"
    );
}

#[test]
fn custom_slots_preserve_order_skip_missing_and_guard_full_speed() {
    let mut profiles = Profiles::default();
    profiles.custom.extend([(3, 1), (4, -1), (19, 0), (20, 1)]);
    assert_eq!(profiles.slots(), [2, 0, 1, 3, 19]);
    assert_eq!(profiles.next(2, true), 19);
    assert_eq!(profiles.next(19, false), 2);
    assert_eq!(profiles.next(7, true), 19);
    assert_eq!(profiles.next(7, false), 2);
    assert_eq!(profiles.full_speed_slot(-1), None);
    assert_eq!(profiles.full_speed_slot(0x20000), None);
    assert_eq!(profiles.full_speed_slot(0x40001), Some(4));
    profiles.custom.insert(18, 3);
    assert_eq!(profiles.full_speed_slot(0x40000), None);
    profiles.custom.extend((3..20).map(|i| (i, 2)));
    assert_eq!(profiles.full_speed_slot(0x40000), None);
}

#[test]
fn shutdown_and_sleep_use_different_guards_and_status() {
    let fx = ModelIdentity::new("FX507Z", "");
    assert_eq!(reset_request(&fx, false, false, 2).unwrap().args[4], 0);
    assert!(reset_request(&fx, true, false, 2).is_none());
    let gu = ModelIdentity::new("GU605MV", "");
    assert_eq!(reset_request(&gu, true, false, 2).unwrap().args[4], 2);
    assert!(reset_request(&gu, false, false, 2).is_none());
    assert_eq!(reset_request(&gu, false, true, 2).unwrap().args[4], 0);
}

#[test]
fn usbc_has_its_own_slot_only_when_enabled() {
    let usbc = Some(2);
    assert_eq!(performance_slot(Line::Offline, usbc, true), 0);
    assert_eq!(performance_slot(Line::Online, usbc, true), 2);
    assert_eq!(performance_slot(Line::Online, usbc, false), 1);
    assert_eq!(performance_slot(Line::Online, Some(3), true), 1);
    assert_eq!(performance_slot(Line::Unknown, None, false), 1);
    assert_eq!(performance_slot(Line::Unknown, None, true), 0);
}
