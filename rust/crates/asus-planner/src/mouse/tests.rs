use super::*;

#[test]
fn response_classification_preserves_upstream_order() {
    let request = [0, 0x12, 0x07, 0];
    assert_eq!(
        classify_response(&request, &[0, 0xff, 0xaa, 0], 3, ReadStage::Initial),
        ResponseKind::Error
    );
    assert_eq!(
        classify_response(&request, &[0, 0, 0, 0], 3, ReadStage::Initial),
        ResponseKind::Empty
    );
    assert_eq!(
        classify_response(&request, &[0, 0x12, 7, 0], 3, ReadStage::Initial),
        ResponseKind::Matched
    );
    assert_eq!(
        classify_response(&request, &[0, 0x12, 7], 4, ReadStage::Initial),
        ResponseKind::Truncated
    );
    assert_eq!(
        classify_response(&request, &[0, 0x12, 7, 1], 4, ReadStage::DrainUnexpected),
        ResponseKind::Other
    );
}

#[test]
fn battery_uses_model_specific_offsets_and_quarter_steps() {
    let mut packet = vec![0; 16];
    packet[1..3].copy_from_slice(&[0x12, 0x07]);
    packet[5] = 3;
    packet[7] = 2;
    packet[10] = 1;
    let keris = Mouse::new(MouseModel::KerisWireless, false)
        .parse_battery(Some(&packet))
        .unwrap();
    assert_eq!(keris.percent, Some(75));
    assert_eq!(keris.low_warning, Some(50));
    assert_eq!(keris.power_off, Some(0));
    let mut carry = packet.clone();
    carry[7] = 4;
    let carry_state = Mouse::new(MouseModel::StrixCarry, false)
        .parse_battery(Some(&carry))
        .unwrap();
    assert_eq!(carry_state.percent, Some(100));
    assert_eq!(carry_state.power_off, Some(3));
}

#[test]
fn dpi_packets_encode_increment_and_color_layout() {
    let mouse = Mouse::new(MouseModel::TufM3GenII, false);
    assert_eq!(
        mouse
            .plan_dpi_value(
                Some(DpiSetting {
                    dpi: 850,
                    argb: 0xff112233
                }),
                1
            )
            .unwrap()[0],
        vec![0, 0x51, 0x31, 0, 0, 16, 0, 0x11, 0x22, 0x33]
    );
    assert!(
        mouse
            .plan_dpi_value(Some(DpiSetting { dpi: 851, argb: 0 }), 1)
            .is_some()
    );
    assert!(
        mouse
            .plan_dpi_value(Some(DpiSetting { dpi: 99, argb: 0 }), 1)
            .is_none()
    );
    assert!(
        mouse
            .plan_dpi_value(Some(DpiSetting { dpi: 800, argb: 0 }), 0)
            .is_none()
    );
    let mut values = vec![0; 24];
    values[1..4].copy_from_slice(&[0x12, 0x04, 0]);
    assert_eq!(mouse.parse_dpi_values(&values).unwrap()[0], 50);
}

#[test]
fn lighting_fallback_and_model_remap_are_explicit() {
    let mouse = Mouse::new(MouseModel::TufM3, false);
    let plan = mouse
        .plan_lighting(
            Some(Lighting {
                mode: 99,
                brightness: -1,
                ..Lighting::default()
            }),
            LightingZone::Logo,
        )
        .unwrap();
    let LightingPlan::Hid { packets, setting } = plan else {
        panic!()
    };
    assert_eq!(setting.mode, 2);
    assert_eq!(&packets[0][..7], &[0, 0x51, 0x28, 0, 0, 2, 1]);
    let tuf = Mouse::new(MouseModel::TufM3, false);
    let LightingPlan::Hid { packets, .. } = tuf
        .plan_lighting(
            Some(Lighting {
                mode: 4,
                ..Lighting::default()
            }),
            LightingZone::Logo,
        )
        .unwrap()
    else {
        panic!()
    };
    assert_eq!(&packets[0][..6], &[0, 0x51, 0x28, 0, 0, 3]);
}

#[test]
fn binding_groups_and_write_only_slots_follow_model_layout() {
    let mouse = Mouse::new(MouseModel::ChakramX, false);
    assert_eq!(
        mouse.read_request(ReadSetting::Bindings(0)).unwrap().bytes,
        vec![0, 0x12, 5, 0, 0, 0]
    );
    assert_eq!(
        mouse
            .next_binding_read(Some(&[0, 0x12, 5, 0, 0, 0]))
            .unwrap()
            .bytes[3],
        1
    );
    let mut g0 = vec![0; 21];
    g0[1..3].copy_from_slice(&[0x12, 5]);
    g0[5..7].copy_from_slice(&0x01f0u16.to_le_bytes());
    let mut g1 = g0.clone();
    g1[9..11].copy_from_slice(&0x01eau16.to_le_bytes());
    let read = mouse.parse_bindings([0; 16], Some(&g0), Some(&g1), &[None; 16]);
    assert!(read.ready);
    assert_eq!(read.slots[0], 0x01f0);
    assert_eq!(read.slots[10], 0x01ea);
    assert_eq!(
        mouse
            .plan_binding(
                0x1a1a,
                6,
                0x01d0,
                BindingLayer::Normal,
                RapidFire::default()
            )
            .unwrap()
            .config_update,
        Some(("mouse_binding_1A1A_6".into(), 0x01d0))
    );
}

#[test]
fn profile_import_rejects_wrong_magic_length_and_round_trips() {
    let profile = MouseProfile {
        lighting: vec![Lighting::default()],
        low_warning: 10,
        power_off: 3,
        lift_off: 1,
        dpi: vec![DpiSetting::default()],
        polling: 3,
        angle_snapping: true,
        angle_degrees: -2,
        debounce: 2,
        acceleration: 1,
        deceleration: 2,
    };
    let blob = profile.export();
    assert_eq!(blob.len(), 43);
    let imported = MouseProfile::import(&blob, 1, 1, 2).unwrap();
    assert_eq!(imported.lighting, profile.lighting);
    assert_eq!(imported.dpi, profile.dpi);
    assert_eq!((imported.acceleration, imported.deceleration), (258, 512));
    assert!(MouseProfile::import(&blob[..42], 1, 1, 2).is_none());
    let mut bad = blob.clone();
    bad[0] = b'X';
    assert!(MouseProfile::import(&bad, 1, 1, 2).is_none());
}
#[test]
fn response_classification_preserves_error_empty_and_drain_rules() {
    let mouse = Mouse::new(MouseModel::GladiusII, false);
    let request = mouse.read_request(ReadSetting::Profile).unwrap().bytes;
    assert_eq!(
        classify_response(&request, &[0, 0xff, 0xaa, 0], 4, ReadStage::Initial),
        ResponseKind::Error
    );
    assert_eq!(
        classify_response(&request, &[0, 0, 0, 0], 4, ReadStage::Initial),
        ResponseKind::Empty
    );
    let mut matching_response = request.clone();
    matching_response.push(1);
    assert_eq!(
        classify_response(&request, &matching_response, 2, ReadStage::DrainUnexpected),
        ResponseKind::Matched
    );
    assert_eq!(
        classify_response(&request, &[0, 0], 4, ReadStage::Initial),
        ResponseKind::Truncated
    );
}

#[test]
fn model_capabilities_select_report_ids_and_read_packets() {
    let omni = Mouse::new(MouseModel::KerisAceIIOmni, true);
    assert_eq!(omni.report_id, 3);
    assert_eq!(
        omni.read_request(ReadSetting::Profile).unwrap().bytes,
        vec![3, 0x12, 0]
    );
    assert_eq!(omni.save_packet(), vec![3, 0x50, 3]);

    let dock = Mouse::new(MouseModel::BulwarkDock, false);
    assert_eq!(dock.report_id, 0xec);
    assert_eq!(dock.save_packet(), vec![0xec, 0x52]);
}

#[test]
fn dpi_and_lighting_blobs_round_trip_and_respect_boundaries() {
    let dpi = DpiSetting {
        dpi: 1600,
        argb: 0xff12_3456,
    };
    assert_eq!(DpiSetting::import(&dpi.export()), Some(dpi));
    assert!(DpiSetting::import(&[0; 7]).is_none());

    let lighting = Lighting {
        mode: LIGHTING_BREATHING,
        brightness: 17,
        argb: 0xffab_cdef,
        random: true,
        speed: 3,
        direction: 1,
    };
    assert_eq!(Lighting::import(&lighting.export()), Some(lighting));
    assert!(Lighting::import(&[0; 11]).is_none());
}

#[test]
fn dpi_plans_encode_profile_and_save_order() {
    let mouse = Mouse::new(MouseModel::GladiusIIIAimpointOmni, false);
    let packets = mouse
        .plan_dpi_value(
            Some(DpiSetting {
                dpi: 800,
                argb: 0xff11_2233,
            }),
            1,
        )
        .unwrap();
    assert_eq!(
        packets[0],
        vec![3, 0x51, 0x31, 0, 0, 15, 0, 0x11, 0x22, 0x33]
    );
    assert_eq!(packets[1], vec![3, 0x50, 3]);
    assert!(
        mouse
            .plan_dpi_value(Some(DpiSetting::default()), 0)
            .is_none()
    );
}

#[test]
fn polling_and_debounce_boundaries_follow_model_rules() {
    let mouse = Mouse::new(MouseModel::GladiusII, false);
    assert_eq!(debounce_milliseconds(1), 8);
    assert_eq!(debounce_milliseconds(7), 32);
    assert_eq!(debounce_milliseconds(0), 0);
    assert_eq!(
        mouse.parse_polling(&[0, 0x12, 4, 0, 0, 0, 0, 0, 0, 3, 0, 7, 0, 0]),
        Some(PollingState {
            rate: 3,
            angle_snapping: Some(false),
            angle_degrees: None
        })
    );
    let mut debounce = vec![0; 16];
    debounce[1..4].copy_from_slice(&[0x12, 4, 0]);
    debounce[11] = 7;
    debounce[15] = 7;
    assert_eq!(mouse.parse_debounce(&debounce), Some(7));
}

#[test]
fn profile_and_battery_events_only_trigger_on_source_changes() {
    assert!(event_requests_profile_read(&[3, 0x12, 2], 3));
    assert!(!event_requests_profile_read(&[3, 0x12, 1], 3));
    assert!(profile_change_notified((1, 2), (1, 3)));
    assert!(!profile_change_notified((1, 2), (1, 2)));
    let mouse = Mouse::new(MouseModel::GladiusIIIAimpointOmni, false);
    assert_eq!(
        mouse.parse_battery(Some(&[3, 0x12, 7, 0, 0, 80, 0, 0, 0, 0, 1])),
        Some(BatteryState {
            percent: Some(80),
            charging: Some(true),
            ready: Some(true),
            power_off: Some(0),
            low_warning: Some(0),
        })
    );
}

#[test]
fn product_id_lookup_returns_single_wired_and_wireless_models() {
    assert_eq!(MouseModel::models_for_product_id(0x18e5), vec![Chakram]);
    assert_eq!(
        MouseModel::models_for_product_id(0x18e3),
        vec![ChakramWired]
    );
    assert_eq!(MouseModel::models_for_product_id(0x1890), vec![BalteusQi]);
    assert_eq!(MouseModel::models_for_product_id(0x1898), vec![TufM5]);
    assert_eq!(Chakram.vendor_id(), 0x0b05);
    assert!(Chakram.is_wireless());
    assert!(!ChakramWired.is_wireless());
}

#[test]
fn product_id_lookup_preserves_shared_receiver_ambiguity() {
    assert_eq!(
        MouseModel::models_for_product_id(0x1ace),
        vec![
            GladiusIIIAimpointOmni,
            HarpeAceAimLabEditionOmni,
            HarpeAceExtremeOmni,
            HarpeAceMiniOmni,
            KerisAceIIOmni,
            KerisIIOriginOmni,
            KerisIIOriginKjpOmni,
            KerisWirelessAimpointOmni,
            StrixImpactIIIWirelessOmni,
        ]
    );
    // HarpeIIExtremeEdition20 没有自己的构造器，沿用 HarpeIIAceWireless 的 0x1AD0。
    assert_eq!(
        MouseModel::models_for_product_id(0x1ad0),
        vec![HarpeIIAceWireless, HarpeIIExtremeEdition20]
    );
}

#[test]
fn product_id_lookup_rejects_unknown_and_path_based_models() {
    assert_eq!(StrixArion.product_id(), None);
    assert_eq!(StrixArion.endpoint(), None);
    assert!(MouseModel::models_for_product_id(0x0000).is_empty());
    assert!(MouseModel::models_for_product_id(0xffff).is_empty());
    assert!(MouseModel::models_for_product_id(0x1a83).is_empty());
}

#[test]
fn every_hid_model_round_trips_through_product_id_lookup() {
    for model in ALL_MOUSE_MODELS {
        let Some(pid) = model.product_id() else {
            assert_eq!(model, StrixArion);
            continue;
        };
        assert!(MouseModel::models_for_product_id(pid).contains(&model));
        assert!(model.endpoint().is_some());
    }
}

#[test]
fn omni_endpoint_matches_report_id_three() {
    for model in ALL_MOUSE_MODELS {
        let omni_endpoint = model.endpoint() == Some("mi_02&col03");
        assert_eq!(omni_endpoint, Mouse::new(model, false).report_id == 3);
    }
    assert_eq!(Balteus.endpoint(), Some("col02"));
    assert_eq!(Mouse::new(Balteus, false).report_id, 0xee);
    assert_eq!(BulwarkDock.endpoint(), Some("mi_01"));
    assert_eq!(Mouse::new(BulwarkDock, false).report_id, 0xec);
}

#[test]
fn omni_pair_resolution_targets_receiver_product_id() {
    for paired in 0..=u16::MAX {
        if let Some(model) = crate::peripherals::resolve_omni_mouse(paired) {
            assert_eq!(model.product_id(), Some(0x1ace));
        }
    }
}

#[test]
fn display_names_match_source_overrides() {
    assert_eq!(Chakram.display_name(), "ROG Chakram (Wireless)");
    assert_eq!(TufM4WirelessCN.display_name(), "TX GAMING MOUSE (Wireless)");
    assert_eq!(Md200.display_name(), "ASUS Mouse MD200");
    assert_eq!(
        HarpeIIExtremeEdition20.display_name(),
        "HARPE II EXTREME EDITION 20 (Wireless)"
    );
    // 来源中 GladiusII 返回与 GladiusIIOrigin 相同的显示名。
    assert_eq!(GladiusII.display_name(), GladiusIIOrigin.display_name());
    let mut names: Vec<_> = ALL_MOUSE_MODELS
        .into_iter()
        .filter(|model| *model != GladiusII)
        .map(MouseModel::display_name)
        .collect();
    let total = names.len();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), total);
    assert!(names.iter().all(|name| !name.is_empty()));
}

#[test]
fn response_exchange_accepts_match_and_error_and_discards_empty() {
    let mouse = Mouse::new(Chakram, false);
    let request = mouse.read_request(ReadSetting::Battery).unwrap();
    let padded = mouse.padded_packet(request.bytes.clone());
    let matched = [0, 0x12, 0x07, 0, 0, 80];
    let error = [0, 0xff, 0xaa, 0];
    let empty = [0, 0, 0, 0];
    assert_eq!(
        response_exchange_step(&padded, &[&matched], request.match_length),
        ExchangeStep::Accept
    );
    assert_eq!(
        response_exchange_step(&padded, &[&error], request.match_length),
        ExchangeStep::Accept
    );
    assert_eq!(
        response_exchange_step(&padded, &[&empty], request.match_length),
        ExchangeStep::Discard
    );
    assert_eq!(
        response_exchange_step(&padded, &[], request.match_length),
        ExchangeStep::ReadAgain
    );
}

#[test]
fn response_exchange_drains_misaligned_reports_within_limit() {
    let mouse = Mouse::new(Chakram, false);
    let request = mouse.read_request(ReadSetting::Battery).unwrap();
    let padded = mouse.padded_packet(request.bytes.clone());
    let other: &[u8] = &[0, 0x12, 0x04, 0];
    let matched: &[u8] = &[0, 0x12, 0x07, 0];
    // 补读阶段不再检查空包和错误头，只看报文头。
    let empty: &[u8] = &[0, 0, 0, 0];
    assert_eq!(
        response_exchange_step(&padded, &[other], request.match_length),
        ExchangeStep::ReadAgain
    );
    assert_eq!(
        response_exchange_step(&padded, &[other, matched], request.match_length),
        ExchangeStep::Accept
    );
    assert_eq!(
        response_exchange_step(&padded, &[other, empty], request.match_length),
        ExchangeStep::ReadAgain
    );
    let mut drained = vec![other; DRAIN_READ_LIMIT];
    assert_eq!(
        response_exchange_step(&padded, &drained, request.match_length),
        ExchangeStep::ReadAgain
    );
    drained.push(other);
    assert_eq!(
        response_exchange_step(&padded, &drained, request.match_length),
        ExchangeStep::Discard
    );
}

// 以下用例对照 AsusMouse.cs 的 Set*/Get*Packet、Models/*.cs 的覆写，
// 以及 AsusMouseSettings.cs 中各控件事件触发的调用顺序。

fn save(id: u8) -> Vec<u8> {
    vec![id, 0x50, 3]
}

#[test]
fn sensor_acceleration_and_deceleration_follow_range_and_capability() {
    // SliderAcceleration_MouseUp / SliderDeceleration_MouseUp → SetAcceleration / SetDeceleration，
    // 范围 0..=MaxAcceleration()（HarpeAceAimLab.cs 为 9），子命令 0x07 / 0x08。
    let omni = Mouse::new(HarpeAceAimLabEditionOmni, false);
    assert_eq!(
        omni.plan_sensor(SensorSetting::Acceleration(0)),
        Some(vec![vec![3, 0x51, 0x31, 7, 0, 0], save(3)])
    );
    assert_eq!(
        omni.plan_sensor(SensorSetting::Acceleration(9)),
        Some(vec![vec![3, 0x51, 0x31, 7, 0, 9], save(3)])
    );
    assert_eq!(
        omni.plan_sensor(SensorSetting::Deceleration(9)),
        Some(vec![vec![3, 0x51, 0x31, 8, 0, 9], save(3)])
    );
    for value in [-1, 10] {
        assert_eq!(omni.plan_sensor(SensorSetting::Acceleration(value)), None);
        assert_eq!(omni.plan_sensor(SensorSetting::Deceleration(value)), None);
    }
    // 基类 HasAcceleration/HasDeceleration 为 false，MaxAcceleration 为 0。
    let aimpoint = Mouse::new(GladiusIIIAimpoint, false);
    assert_eq!(aimpoint.plan_sensor(SensorSetting::Acceleration(0)), None);
    assert_eq!(aimpoint.plan_sensor(SensorSetting::Deceleration(0)), None);
}

#[test]
fn sensor_debounce_uses_model_subcommand_without_range_check() {
    // SetDebounce 不校验范围，直接写 (byte)debounce。基类子命令 0x05。
    let aimpoint = Mouse::new(GladiusIIIAimpoint, false);
    assert_eq!(
        aimpoint.plan_sensor(SensorSetting::Debounce(7)),
        Some(vec![vec![0, 0x51, 0x31, 5, 0, 7], save(0)])
    );
    assert_eq!(
        aimpoint.plan_sensor(SensorSetting::Debounce(0)),
        Some(vec![vec![0, 0x51, 0x31, 5, 0, 0], save(0)])
    );
    // GladiusII.cs / StrixCarry.cs / StrixImpact.cs / TUFM5.cs / GladiusIIWireless.cs 覆写为 0x03。
    for model in [GladiusII, StrixCarry, StrixImpact, TufM5, GladiusIIWireless] {
        assert_eq!(
            Mouse::new(model, false).plan_sensor(SensorSetting::Debounce(2)),
            Some(vec![vec![0, 0x51, 0x31, 3, 0, 2], save(0)]),
            "{model:?}"
        );
    }
    // HarpeIIAce 未覆写 HasDebounceSetting，基类返回 false。
    assert_eq!(
        Mouse::new(HarpeIIAceWired, false).plan_sensor(SensorSetting::Debounce(2)),
        None
    );
}

#[test]
fn sensor_polling_checks_supported_rates_and_booster() {
    // ComboBoxPollingRate_DropDownClosed → SetPollingRate：CanSetPollingRate 且 IsPollingRateSupported。
    let normal = Mouse::new(GladiusIIIAimpoint, false);
    assert_eq!(
        normal.plan_sensor(SensorSetting::Polling(3)),
        Some(vec![vec![0, 0x51, 0x31, 4, 0, 3], save(0)])
    );
    assert_eq!(normal.plan_sensor(SensorSetting::Polling(4)), None);
    // Booster 时 SupportedPollingrates 返回 BoosterPollingrates（125..8000Hz）。
    let booster = Mouse::new(GladiusIIIAimpoint, true);
    assert_eq!(
        booster.plan_sensor(SensorSetting::Polling(6)),
        Some(vec![vec![0, 0x51, 0x31, 4, 0, 6], save(0)])
    );
    assert_eq!(booster.plan_sensor(SensorSetting::Polling(7)), None);
    // ChakramX 不支持 125Hz。
    assert_eq!(
        Mouse::new(ChakramX, false).plan_sensor(SensorSetting::Polling(0)),
        None
    );
    // 旧型号覆写 GetUpdatePollingRatePacket 为子命令 0x02。
    assert_eq!(
        Mouse::new(TufM5, false).plan_sensor(SensorSetting::Polling(3)),
        Some(vec![vec![0, 0x51, 0x31, 2, 0, 3], save(0)])
    );
    // Balteus / BulwarkDock 的 CanSetPollingRate 为 false。
    for model in [Balteus, BulwarkDock, StrixArion] {
        assert_eq!(
            Mouse::new(model, false).plan_sensor(SensorSetting::Polling(0)),
            None
        );
    }
}

#[test]
fn sensor_angle_snapping_and_adjustment_follow_checkbox_order() {
    // CheckAngleSnapping_CheckedChanged 先 SetAngleSnapping，再 SetAngleAdjustment。
    let harpe = Mouse::new(HarpeAceAimLabEdition, false);
    let snapping = harpe.plan_sensor(SensorSetting::AngleSnapping(true));
    let degrees = harpe.plan_sensor(SensorSetting::AngleDegrees(-30));
    assert_eq!(snapping, Some(vec![vec![0, 0x51, 0x31, 6, 0, 1], save(0)]));
    // (byte)(v & 0xFF), (byte)((v >> 8) & 0xFF)：-30 = 0xFFE2。
    assert_eq!(
        degrees,
        Some(vec![vec![0, 0x51, 0x31, 0x0b, 0, 0xe2, 0xff], save(0)])
    );
    assert_eq!(
        harpe.plan_sensor(SensorSetting::AngleDegrees(30)),
        Some(vec![vec![0, 0x51, 0x31, 0x0b, 0, 30, 0], save(0)])
    );
    assert_eq!(harpe.plan_sensor(SensorSetting::AngleDegrees(-31)), None);
    assert_eq!(harpe.plan_sensor(SensorSetting::AngleDegrees(31)), None);
    // 基类 AngleTuningMin/Max 为 -20..=20。
    let aimpoint = Mouse::new(GladiusIIIAimpoint, false);
    assert!(
        aimpoint
            .plan_sensor(SensorSetting::AngleDegrees(20))
            .is_some()
    );
    assert!(
        aimpoint
            .plan_sensor(SensorSetting::AngleDegrees(-20))
            .is_some()
    );
    assert_eq!(aimpoint.plan_sensor(SensorSetting::AngleDegrees(21)), None);
    assert_eq!(
        aimpoint.plan_sensor(SensorSetting::AngleSnapping(false)),
        Some(vec![vec![0, 0x51, 0x31, 6, 0, 0], save(0)])
    );
    // GladiusII 覆写角度吸附为子命令 0x04，且 HasAngleTuning 为 false。
    let gladius = Mouse::new(GladiusII, false);
    assert_eq!(
        gladius.plan_sensor(SensorSetting::AngleSnapping(true)),
        Some(vec![vec![0, 0x51, 0x31, 4, 0, 1], save(0)])
    );
    assert_eq!(gladius.plan_sensor(SensorSetting::AngleDegrees(0)), None);
    // StrixImpact 的 HasAngleSnapping 为 false。
    assert_eq!(
        Mouse::new(StrixImpact, false).plan_sensor(SensorSetting::AngleSnapping(true)),
        None
    );
}

#[test]
fn sensor_lift_off_uses_model_packet_layout() {
    // 基类 GetUpdateLiftOffDistancePacket：{ id, 51, 35, FF, 00, FF, value }。
    assert_eq!(
        Mouse::new(HarpeIIAceWireless, false).plan_sensor(SensorSetting::LiftOff(1)),
        Some(vec![vec![3, 0x51, 0x35, 0xff, 0, 0xff, 1], save(3)])
    );
    // KerisWireless.cs / ChakramCore.cs / StrixImpactIIWireless.cs 覆写为固定 report ID 0。
    for model in [
        KerisWireless,
        Keris,
        ChakramCore,
        StrixImpactIIWirelessWired,
    ] {
        assert_eq!(
            Mouse::new(model, false).plan_sensor(SensorSetting::LiftOff(1)),
            Some(vec![vec![0, 0x51, 0x35, 0, 0, 1], save(0)]),
            "{model:?}"
        );
    }
    for model in [TufM5, StrixImpact, GladiusIIWireless] {
        assert_eq!(
            Mouse::new(model, false).plan_sensor(SensorSetting::LiftOff(0)),
            None
        );
    }
}

#[test]
fn sensor_motion_sync_rejects_enable_at_8000hz_only() {
    // SetMotionSync：PollingRate == PR8000Hz(6) 且 enabled 时拒绝；关闭不受限。
    let harpe = Mouse::new(HarpeIIAceWired, false);
    assert_eq!(
        harpe.plan_sensor(SensorSetting::MotionSync {
            enabled: true,
            polling: 6
        }),
        None
    );
    assert_eq!(
        harpe.plan_sensor(SensorSetting::MotionSync {
            enabled: false,
            polling: 6
        }),
        Some(vec![vec![0, 0x51, 0x31, 0x12, 0, 0], save(0)])
    );
    assert_eq!(
        harpe.plan_sensor(SensorSetting::MotionSync {
            enabled: true,
            polling: 5
        }),
        Some(vec![vec![0, 0x51, 0x31, 0x12, 0, 1], save(0)])
    );
    assert_eq!(
        Mouse::new(GladiusII, false).plan_sensor(SensorSetting::MotionSync {
            enabled: false,
            polling: 0
        }),
        None
    );
}

#[test]
fn profile_switch_accepts_source_inclusive_upper_bound() {
    // SetProfile 只拒绝 profile > ProfileCount() 或 < 0，因此 ProfileCount() 本身也会写出。
    let gladius = Mouse::new(GladiusII, false);
    assert_eq!(gladius.model.profile_count(), 3);
    assert_eq!(
        gladius.plan_profile(0),
        Some(vec![vec![0, 0x50, 2, 0], save(0)])
    );
    assert_eq!(
        gladius.plan_profile(3),
        Some(vec![vec![0, 0x50, 2, 3], save(0)])
    );
    assert_eq!(gladius.plan_profile(4), None);
    assert_eq!(gladius.plan_profile(-1), None);
    assert_eq!(
        Mouse::new(KerisAceIIOmni, false).plan_profile(1),
        Some(vec![vec![3, 0x50, 2, 1], save(3)])
    );
    // HasProfiles 为 false 的型号直接返回。
    for model in [Balteus, BalteusQi, BulwarkDock, StrixArion] {
        assert_eq!(Mouse::new(model, false).plan_profile(0), None);
    }
}

#[test]
fn energy_settings_follow_model_scaling_and_report_id() {
    // SliderLowBatteryWarning_MouseUp / ComboBoxAutoPowerOff_DropDownClosed → SetEnergySettings。
    // 基类：{ id, 51, 37, 00, 00, powerOff, 00, lowBatteryWarning }。
    assert_eq!(
        Mouse::new(HarpeAceExtremeOmni, false).plan_energy(20, 0xff),
        Some(vec![vec![3, 0x51, 0x37, 0, 0, 0xff, 0, 20], save(3)])
    );
    // KerisWireless.cs / Chakram.cs / PugioII.cs / StrixImpactIIWireless.cs 先除以 25（整数截断）。
    for model in [KerisWireless, ChakramWired, PugioII, StrixImpactIIWireless] {
        let mouse = Mouse::new(model, false);
        assert_eq!(
            mouse.plan_energy(50, 3),
            Some(vec![vec![0, 0x51, 0x37, 0, 0, 3, 0, 2], save(0)]),
            "{model:?}"
        );
        assert_eq!(mouse.plan_energy(74, 3).unwrap()[0][7], 2);
    }
    // StrixCarry.cs 固定 report ID 0、不缩放；它只有 AutoPowerOff，没有 LowBatteryWarning。
    assert_eq!(
        Mouse::new(StrixCarry, false).plan_energy(20, 4),
        Some(vec![vec![0, 0x51, 0x37, 0, 0, 4, 0, 20], save(0)])
    );
    // HasAutoPowerOff 与 HasLowBatteryWarning 都为 false 时不写。
    for model in [Md200, TufM3, GladiusII, BulwarkDock] {
        assert_eq!(Mouse::new(model, false).plan_energy(10, 0), None);
    }
}

#[test]
fn zone_mode_packets_encode_dpi_with_model_increment() {
    // CheckBoxZoneMode_CheckedChanged → SetZoneMode，默认 ZoneModeDPI 1600、PR4000Hz(5)。
    assert_eq!(
        ZoneMode::default(),
        ZoneMode {
            enabled: false,
            polling: 5,
            dpi: 1600
        }
    );
    let wireless = Mouse::new(HarpeIIAceWireless, false);
    // (1600 - 50) / 50 = 31。
    assert_eq!(
        wireless.plan_zone_mode(ZoneMode::default()),
        Some(vec![vec![3, 0x51, 0x44, 0, 0, 0, 5, 31, 0], save(3)])
    );
    // HarpeIIExtremeEdition20 的 DPIIncrements 为 1：65000 → 64999 = 0xFDE7。
    let extreme = Mouse::new(HarpeIIExtremeEdition20, false);
    let state = ZoneMode {
        enabled: true,
        polling: 6,
        dpi: 65_000,
    };
    assert_eq!(
        extreme.plan_zone_mode(state),
        Some(vec![vec![3, 0x51, 0x44, 0, 0, 1, 6, 0xe7, 0xfd], save(3)])
    );
    // UpdateZoneModeDPI / UpdateZoneModePollingRate 只在 ZoneMode 开启时写，且写 enabled=true。
    assert_eq!(
        extreme.update_active_zone_mode(state),
        extreme.plan_zone_mode(state)
    );
    assert_eq!(
        extreme.update_active_zone_mode(ZoneMode {
            enabled: false,
            ..state
        }),
        None
    );
    // HarpeIIAceWired 没有覆写 HasZoneMode。
    let wired = Mouse::new(HarpeIIAceWired, false);
    assert_eq!(wired.plan_zone_mode(state), None);
    assert_eq!(wired.update_active_zone_mode(state), None);
}

#[test]
fn zone_mode_parse_handles_short_packet_and_header() {
    let mouse = Mouse::new(HarpeIIAceWireless, false);
    // (byteL | byteH << 8) * increment + increment：0x03E7 → 1000 * 50。
    assert_eq!(
        mouse.parse_zone_mode(&[3, 0x12, 0x14, 0, 0, 1, 6, 0xe7, 0x03]),
        Some(ZoneMode {
            enabled: true,
            polling: 6,
            dpi: 50_000
        })
    );
    // packet.Length <= 8 时只读 packet[7]。
    assert_eq!(
        mouse.parse_zone_mode(&[3, 0x12, 0x14, 0, 0, 2, 3, 9]),
        Some(ZoneMode {
            enabled: false,
            polling: 3,
            dpi: 500
        })
    );
    // 报文头不符时上游不改状态。
    assert_eq!(
        mouse.parse_zone_mode(&[3, 0x12, 0x04, 0, 0, 1, 6, 1, 0]),
        None
    );
    assert_eq!(
        Mouse::new(HarpeIIAceWired, false).parse_zone_mode(&[0, 0x12, 0x14, 0, 0, 1, 6, 1, 0]),
        None
    );
}

#[test]
fn lift_off_and_motion_sync_parse_with_source_offsets() {
    let mut packet = vec![0; 16];
    packet[1..3].copy_from_slice(&[0x12, 6]);
    packet[5] = 1;
    packet[8] = 0;
    // 基类 ParseLiftOffDistance 读 packet[8]，KerisWireless 等覆写为 packet[5]。
    assert_eq!(
        Mouse::new(HarpeIIAceWired, false).parse_lift_off(&packet),
        Some(0)
    );
    assert_eq!(
        Mouse::new(KerisWireless, false).parse_lift_off(&packet),
        Some(1)
    );
    assert_eq!(
        Mouse::new(ChakramCore, false).parse_lift_off(&packet),
        Some(1)
    );
    // 报文头不符时回退 LiftOffDistance.Low。
    let mut wrong = packet.clone();
    wrong[2] = 7;
    wrong[8] = 1;
    assert_eq!(
        Mouse::new(HarpeIIAceWired, false).parse_lift_off(&wrong),
        Some(0)
    );
    assert_eq!(Mouse::new(TufM5, false).parse_lift_off(&packet), None);

    let harpe = Mouse::new(HarpeIIAceWired, false);
    assert_eq!(harpe.parse_motion_sync(&[0, 0x12, 4, 4, 0, 1]), Some(true));
    assert_eq!(harpe.parse_motion_sync(&[0, 0x12, 4, 4, 0, 2]), Some(false));
    assert_eq!(harpe.parse_motion_sync(&[0, 0x12, 4, 0, 0, 1]), Some(false));
    assert_eq!(
        Mouse::new(GladiusII, false).parse_motion_sync(&[0, 0x12, 4, 4, 0, 1]),
        None
    );
}

fn dpi(dpi: u32, argb: u32) -> Option<DpiSetting> {
    Some(DpiSetting { dpi, argb })
}

#[test]
fn dpi_slot_add_fills_source_defaults_and_resends_all_slots() {
    // ButtonDPI_Click 在 index == CurrentDPIProfileCount 时调用 AddDPIProfile。
    let mouse = Mouse::new(HarpeIIAceWired, false);
    let a = dpi(400, 0xff11_2233);
    let b = dpi(800, 0xff44_5566);
    let change = mouse.add_dpi_slot(2, 1, &[a, b, None, None]).unwrap();
    // 第 3 槽为 1600 / Color.Blue。
    assert_eq!(change.count, 3);
    assert_eq!(change.active, 1);
    assert_eq!(change.slots, vec![a, b, dpi(1600, 0xff00_00ff), None]);
    assert_eq!(
        change.packets,
        vec![
            vec![0, 0x51, 0x31, 10, 0, 3],
            vec![0, 0x51, 0x31, 0, 0, 7, 0, 0x11, 0x22, 0x33],
            vec![0, 0x51, 0x31, 1, 0, 15, 0, 0x44, 0x55, 0x66],
            vec![0, 0x51, 0x31, 2, 0, 31, 0, 0, 0, 0xff],
            save(0),
        ]
    );
    // 第 4 槽即使已有值也被改为 3200 / Color.Green(0x008000)。
    let change = mouse
        .add_dpi_slot(3, 2, &[a, b, dpi(1600, 0xff00_00ff), dpi(999, 0)])
        .unwrap();
    assert_eq!(change.count, 4);
    assert_eq!(change.slots[3], dpi(3200, 0xff00_8000));
    assert_eq!(
        change.packets[4],
        vec![0, 0x51, 0x31, 3, 0, 63, 0, 0, 0x80, 0]
    );
    // CurrentDPIProfileCount >= 4 时直接返回。
    assert_eq!(mouse.add_dpi_slot(4, 1, &[a, b, a, b]), None);
}

#[test]
fn dpi_slot_delete_shifts_non_null_slots_and_clamps_active() {
    let mouse = Mouse::new(HarpeIIAceWired, false);
    let a = dpi(400, 0xff00_0000);
    let b = dpi(800, 0xff00_0000);
    let c = dpi(1600, 0xff00_0000);
    let change = mouse.delete_dpi_slot(0, 3, 3, &[a, b, c, None]).unwrap();
    assert_eq!(change.count, 2);
    // DpiProfile > CurrentDPIProfileCount 时收回到最后一槽。
    assert_eq!(change.active, 2);
    assert_eq!(change.slots, vec![b, c, None, None]);
    assert_eq!(
        change.packets,
        vec![
            vec![0, 0x51, 0x31, 10, 0, 2],
            vec![0, 0x51, 0x31, 0, 0, 15, 0, 0, 0, 0],
            vec![0, 0x51, 0x31, 1, 0, 31, 0, 0, 0, 0],
            save(0),
        ]
    );
    // 上游移位只在 DpiSettings[i + 1] 非空时覆盖，空槽不会把前一槽清空。
    let d = dpi(3200, 0xff00_0000);
    let change = mouse.delete_dpi_slot(1, 4, 1, &[a, b, None, d]).unwrap();
    assert_eq!(change.slots, vec![a, b, d, None]);
    assert_eq!(change.active, 1);
    assert_eq!(change.packets.len(), 5);
    // CurrentDPIProfileCount <= 2 或 index 越界时不处理。
    assert_eq!(mouse.delete_dpi_slot(0, 2, 1, &[a, b, None, None]), None);
    assert_eq!(mouse.delete_dpi_slot(3, 3, 1, &[a, b, c, None]), None);
}

#[test]
fn dpi_count_and_active_profile_follow_source_checks() {
    let mouse = Mouse::new(HarpeIIAceWired, false);
    let slots = [dpi(800, 0xff00_0000), None, dpi(50, 0), dpi(1600, 0)];
    // SetDPIProfileCount 只接受 2..=4；空槽跳过，越界 DPI 的 null 报文经 Array.Resize 成为全零报文。
    assert_eq!(mouse.plan_dpi_count(1, &slots), None);
    assert_eq!(mouse.plan_dpi_count(5, &slots), None);
    assert_eq!(
        mouse.plan_dpi_count(3, &slots),
        Some(vec![
            vec![0, 0x51, 0x31, 10, 0, 3],
            vec![0, 0x51, 0x31, 0, 0, 15, 0, 0, 0, 0],
            vec![],
            save(0),
        ])
    );
    // ButtonDPI_Click 在 index < CurrentDPIProfileCount 时调用 SetDPIProfile(index + 1)。
    assert_eq!(
        mouse.plan_active_dpi(3, 3),
        Some(DpiChange {
            active: 3,
            packets: vec![vec![0, 0x51, 0x31, 9, 0, 3], save(0)],
        })
    );
    assert_eq!(mouse.plan_active_dpi(4, 3), None);
    assert_eq!(mouse.plan_active_dpi(0, 3), None);
    // TUFM3GenII 覆写 GetChangeDPIProfilePacket2 为 profile - 1。
    assert_eq!(
        Mouse::new(TufM3GenII, false)
            .plan_active_dpi(1, 4)
            .unwrap()
            .packets[0],
        vec![0, 0x51, 0x31, 9, 0, 0]
    );
    // CanChangeDPIProfile 为 false 时只记录 DpiProfile，不校验范围也不写。
    assert_eq!(
        Mouse::new(KerisWireless, false).plan_active_dpi(9, 2),
        Some(DpiChange {
            active: 9,
            packets: vec![],
        })
    );
}

#[test]
fn aura_sync_maps_keyboard_mode_and_skips_unsupported() {
    // CheckBoxSyncAura_CheckedChanged 勾选后调用 SyncFromKeyboardAura，写到 LightingZone.All。
    let cached = Lighting {
        mode: 0,
        brightness: 40,
        argb: 0xff10_2030,
        random: false,
        speed: 7,
        direction: 1,
    };
    let harpe = Mouse::new(HarpeIIAceWired, false);
    let Some(LightingPlan::Hid { packets, setting }) = harpe.sync_aura_lighting(
        true,
        Some(cached),
        AuraLighting::Breathing,
        0xff00_ff00,
        AuraAnimationSpeed::Fast,
    ) else {
        panic!()
    };
    // Breathing 支持颜色、不支持速度和方向。
    assert_eq!(setting.argb, 0xff00_ff00);
    assert_eq!(
        packets,
        vec![
            vec![0, 0x51, 0x28, 3, 0, 1, 40, 0, 0xff, 0, 0, 0, 0],
            save(0)
        ]
    );
    // HarpeIIAce 不支持 Rainbow，退回 ColorCycle，ColorCycle 不改颜色。
    let Some(LightingPlan::Hid { packets, .. }) = harpe.sync_aura_lighting(
        true,
        Some(cached),
        AuraLighting::Rainbow,
        0xff00_ff00,
        AuraAnimationSpeed::Slow,
    ) else {
        panic!()
    };
    assert_eq!(
        packets[0],
        vec![0, 0x51, 0x28, 3, 0, 2, 40, 0x10, 0x20, 0x30, 0, 0, 0]
    );
    // Comet 不受支持时直接返回 false。
    assert_eq!(
        harpe.sync_aura_lighting(
            true,
            Some(cached),
            AuraLighting::Comet,
            0,
            AuraAnimationSpeed::Other
        ),
        None
    );
    // 基类支持 Rainbow：带方向与 Slow(0x09) 速度，不改颜色。
    let Some(LightingPlan::Hid { packets, .. }) = Mouse::new(GladiusIIIAimpoint, false)
        .sync_aura_lighting(
            true,
            Some(cached),
            AuraLighting::Rainbow,
            0xff00_ff00,
            AuraAnimationSpeed::Slow,
        )
    else {
        panic!()
    };
    assert_eq!(
        packets[0],
        vec![0, 0x51, 0x28, 3, 0, 3, 40, 0x10, 0x20, 0x30, 1, 0, 9]
    );
    // 其他 Aura 模式映射为 Static，写入键盘颜色。
    let Some(LightingPlan::Hid { packets, .. }) = harpe.sync_aura_lighting(
        true,
        Some(cached),
        AuraLighting::Other,
        0xffaa_bbcc,
        AuraAnimationSpeed::Other,
    ) else {
        panic!()
    };
    assert_eq!(&packets[0][5..10], &[0, 40, 0xaa, 0xbb, 0xcc]);
    // !HasRGB() || !IsDeviceReady 或缓存为空时不写。
    let args = (AuraLighting::Breathing, 0, AuraAnimationSpeed::Other);
    assert_eq!(
        harpe.sync_aura_lighting(false, Some(cached), args.0, args.1, args.2),
        None
    );
    assert_eq!(
        harpe.sync_aura_lighting(true, None, args.0, args.1, args.2),
        None
    );
    assert_eq!(
        Mouse::new(TufM4Air, false).sync_aura_lighting(true, Some(cached), args.0, args.1, args.2),
        None
    );
}

#[test]
fn synchronize_after_battery_lists_reads_in_source_order() {
    use ReadSetting::*;
    // RefreshMouseData → SynchronizeDevice：电池为 0 且未充电时设为未就绪并停止。
    let wireless = Mouse::new(HarpeIIAceWireless, false);
    let asleep = wireless.synchronize_after_battery(0, false);
    assert!(asleep.battery_read);
    assert!(!asleep.ready);
    assert_eq!(asleep.dpi_slots, 4);
    assert!(asleep.reads_after_battery.is_empty());
    // 充电中即使电量为 0 也继续读取。HarpeIIAce 没有 Debounce 与 Acceleration。
    let charging = wireless.synchronize_after_battery(0, true);
    assert!(charging.ready);
    assert_eq!(
        charging.reads_after_battery,
        vec![
            Profile,
            Dpi,
            DpiColors,
            Polling,
            LiftOff,
            Lighting(LightingZone::Scrollwheel),
            MotionSync,
            ZoneMode,
            Bindings(0),
        ]
    );
    assert_eq!(
        wireless
            .synchronize_after_battery(80, false)
            .reads_after_battery,
        charging.reads_after_battery
    );
    // 无电池型号不看电量；GladiusII 的 ReadLightingSetting 覆写为一次读取全部区域。
    let gladius = Mouse::new(GladiusII, false).synchronize_after_battery(-1, false);
    assert!(!gladius.battery_read);
    assert!(gladius.ready);
    assert_eq!(
        gladius.reads_after_battery,
        vec![
            Profile,
            Dpi,
            Polling,
            LiftOff,
            Debounce,
            Lighting(LightingZone::All),
            Bindings(0),
        ]
    );
    // 基类逐区读取；HarpeAceAimLab 还读取 Debounce 与 Acceleration。
    let harpe = Mouse::new(HarpeAceAimLabEdition, false).synchronize_after_battery(50, false);
    assert_eq!(
        harpe.reads_after_battery,
        vec![
            Profile,
            Dpi,
            DpiColors,
            Polling,
            LiftOff,
            Debounce,
            Acceleration,
            Lighting(LightingZone::Scrollwheel),
            Bindings(0),
        ]
    );
    // BulwarkDock.cs / StrixArion.cs 覆写 SynchronizeDevice：只设就绪，不读电池。
    for model in [BulwarkDock, StrixArion] {
        let plan = Mouse::new(model, false).synchronize_after_battery(0, false);
        assert!(!plan.battery_read);
        assert!(plan.ready);
        assert_eq!(plan.dpi_slots, 0);
        assert!(plan.reads_after_battery.is_empty());
    }
}

#[test]
fn apply_profile_follows_import_order_and_skips_invalid_values() {
    // Import 应用顺序：Energy、PollingRate、LiftOff、AngleSnapping、AngleAdjustment、
    // Acceleration、Deceleration、各区灯光、各 DPI 槽。
    let mouse = Mouse::new(HarpeAceAimLabEdition, false);
    let profile = MouseProfile {
        lighting: vec![Lighting::default()],
        low_warning: 20,
        power_off: 3,
        lift_off: 1,
        dpi: vec![
            DpiSetting {
                dpi: 800,
                argb: 0xffff_0000,
            },
            DpiSetting {
                dpi: 50,
                argb: 0xff00_00ff,
            },
            DpiSetting {
                dpi: 36_000,
                argb: 0xff00_ff00,
            },
            DpiSetting {
                dpi: 36_050,
                argb: 0,
            },
        ],
        polling: 3,
        angle_snapping: true,
        angle_degrees: -2,
        debounce: 2,
        acceleration: 4,
        deceleration: 10,
    };
    let hid = |p: Vec<u8>| ProfileAction::Hid(vec![p, save(0)]);
    let actions = mouse.plan_apply_profile(&profile);
    assert_eq!(
        actions,
        vec![
            hid(vec![0, 0x51, 0x37, 0, 0, 3, 0, 20]),
            hid(vec![0, 0x51, 0x31, 4, 0, 3]),
            hid(vec![0, 0x51, 0x35, 0xff, 0, 0xff, 1]),
            hid(vec![0, 0x51, 0x31, 6, 0, 1]),
            hid(vec![0, 0x51, 0x31, 0x0b, 0, 0xfe, 0xff]),
            hid(vec![0, 0x51, 0x31, 7, 0, 4]),
            // Deceleration 10 > MaxDeceleration 9，被 SetDeceleration 拒绝。
            ProfileAction::Lighting(LightingPlan::Hid {
                setting: Lighting::default(),
                packets: vec![
                    vec![0, 0x51, 0x28, 1, 0, 0, 25, 0xff, 0, 0, 0, 0, 0],
                    save(0)
                ],
            }),
            hid(vec![0, 0x51, 0x31, 0, 0, 15, 0, 0xff, 0, 0]),
            hid(vec![0, 0x51, 0x31, 1, 0, 0, 0, 0, 0, 0xff]),
            // (36000 - 50) / 50 = 719 = 0x02CF。
            hid(vec![0, 0x51, 0x31, 2, 0, 0xcf, 0x02, 0, 0xff, 0]),
            // 36050 > MaxDPI 36000，GetUpdateDPIPacket 返回 null，SetDPIForProfile 不写。
        ]
    );
    // 无 RGB、无电池设置的型号跳过对应步骤；不支持的轮询率也跳过。
    let md200 = Mouse::new(Md200, false);
    let md_profile = MouseProfile {
        polling: 3,
        ..profile.clone()
    };
    let actions = md200.plan_apply_profile(&md_profile);
    assert!(
        actions
            .iter()
            .all(|action| matches!(action, ProfileAction::Hid(_)))
    );
    assert!(!actions.contains(&hid(vec![0, 0x51, 0x31, 4, 0, 3])));
}
