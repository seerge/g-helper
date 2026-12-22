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
    assert_eq!(settle_ms(false, -1), Some(2000));
    assert_eq!(settle_ms(false, 2300), Some(2300));
    assert_eq!(settle_ms(true, 5000), None);
    assert!(!auto_due(2999, 0, false));
    assert!(auto_due(0, 3000, false));
    assert!(!auto_due(9999, 0, true));
    assert!(auto_due(10000, 0, true));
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
    assert_eq!(
        profiles.auto(3, -1, true),
        Selection {
            id: 3,
            base: 1,
            previous_base: 1,
            notify: false
        }
    );
    assert_eq!(
        profiles.auto(3, 4, true),
        Selection {
            id: 0,
            base: 0,
            previous_base: 1,
            notify: true
        }
    );
    assert_eq!(profiles.full_speed_slot(-1), None);
    assert_eq!(profiles.full_speed_slot(0x20000), None);
    assert_eq!(profiles.full_speed_slot(0x40001), Some(4));
    profiles.custom.insert(18, 3);
    assert_eq!(profiles.full_speed_slot(0x40000), None);
    profiles.custom.extend((3..20).map(|i| (i, 2)));
    assert_eq!(profiles.full_speed_slot(0x40000), None);
}

#[test]
fn reset_and_status_precede_conditional_vivobook_fallback() {
    let model = ModelIdentity::new("GA403UI", "");
    let mode = Profiles::default().auto(2, 2, true);
    let policy = ApplyOptions {
        previous_custom_watts: 30,
        status_mode: true,
        manual_mode: true,
        ..Default::default()
    };
    let plan = apply(&model, mode, policy);
    let [
        Phase::Device(reset),
        Phase::WaitMs(1500),
        Phase::Device(status),
        Phase::SetMode(request),
        Phase::GpuClocks,
        Phase::WaitMs(100),
        Phase::AutoFans,
        Phase::WaitMs(1000),
        Phase::AutoPower,
    ] = &plan.firmware[..]
    else {
        panic!("unexpected sequence: {plan:?}")
    };
    assert_eq!(reset.args, [0x75, 0, 0x12, 0, 1, 0, 0, 0]);
    assert_eq!(status.args, [0x31, 0, 9, 0, 0, 2]);
    assert_eq!(request.first.args, [0x75, 0, 0x12, 0, 2, 0, 0, 0]);
    assert!(request.fallback(1).is_none());
    assert_eq!(
        request.fallback(0).unwrap().args,
        [0x19, 0, 0x11, 0, 1, 0, 0, 0]
    );
    assert_eq!(request.fallback(-1), request.fallback(0));
    assert_eq!(
        plan.windows,
        [
            Policy::PowerMode(super::super::power::SILENT.into()),
            Policy::BalancedAspm,
            Policy::StandbyNetworking
        ]
    );
    let turbo = apply(&model, Profiles::default().auto(1, 1, false), policy);
    assert!(matches!(&turbo.firmware[0],Phase::Device(r) if r.args[4]==0));
    let changed = apply(&model, Profiles::default().auto(1, 0, true), policy);
    assert!(matches!(&changed.firmware[0],Phase::Device(r) if r.args==[0x31,0,9,0,0,3]));
}

#[test]
fn manual_and_boost_gates_are_independent() {
    let mode = Profiles::default().auto(2, 1, false);
    let options = ApplyOptions {
        apply_power: true,
        performance_supported: true,
        skip_power_mode: true,
        auto_boost: Some(0),
        ..Default::default()
    };
    let plan = apply(&ModelIdentity::new("G733", ""), mode, options);
    let Phase::SetMode(request) = &plan.firmware[0] else {
        panic!("no primary mode")
    };
    assert_eq!(request.first.args, [0x75, 0, 0x12, 0, 4, 0, 0, 0]);
    assert_eq!(request.fallback(0), None);
    assert_eq!(plan.windows, [Policy::Boost(0)]);
    let options = ApplyOptions {
        skip_power_mode: false,
        power_mode: Some("custom"),
        auto_boost: Some(-1),
        aspm: Some(0),
        standby_networking: Some(0),
        ..options
    };
    let plan = apply(&ModelIdentity::new("GA401QM", ""), mode, options);
    assert_eq!(plan.windows, [Policy::PowerMode("custom".into())]);
    assert!(matches!(&plan.firmware[0], Phase::SetMode(m) if m.first.args[4]==1));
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
