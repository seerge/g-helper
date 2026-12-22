//! 对照 G-Helper `Peripherals/Headset` 源码逐字节核对的测试。

use super::*;

const ALL: [HeadsetModel; 8] = ALL_HEADSET_MODELS;

fn lighting(mode: HeadsetLightingMode, brightness: u8, color: Rgb) -> HeadsetLighting {
    HeadsetLighting {
        mode,
        brightness,
        color,
    }
}

const PREVIOUS: HeadsetLighting = HeadsetLighting {
    mode: HeadsetLightingMode::Breathing,
    brightness: 40,
    color: Rgb { r: 9, g: 9, b: 9 },
};

// AsusHeadset.cs:337 / CetraRgb.cs:59 / StrixGo24.cs:80
#[test]
fn exchange_mode_matches_write_for_response_overrides() {
    assert_eq!(
        Headset::new(HeadsetModel::CetraRgb).exchange_mode(),
        HeadsetExchangeMode::WriteOnly
    );
    assert_eq!(
        Headset::new(HeadsetModel::StrixGo24).exchange_mode(),
        HeadsetExchangeMode::SetGetFeature { delay_ms: 35 }
    );
    for model in [
        HeadsetModel::CetraSpeedNova,
        HeadsetModel::Clavis,
        HeadsetModel::DeltaS,
        HeadsetModel::DeltaIi,
        HeadsetModel::DeltaIiKjp,
        HeadsetModel::Pelta,
    ] {
        assert_eq!(
            Headset::new(model).exchange_mode(),
            HeadsetExchangeMode::DrainWriteRead { max_reads: 4 }
        );
    }
}

#[test]
fn cetra_rgb_write_for_response_pads_to_32_and_never_returns_a_response() {
    let cetra = Headset::new(HeadsetModel::CetraRgb);
    let padded = cetra.padded_packet(&[0xcc, 0x50, 0x55]);
    assert_eq!(padded.len(), 32);
    assert_eq!(&padded[..3], &[0xcc, 0x50, 0x55]);
    assert!(padded[3..].iter().all(|byte| *byte == 0));
    let echo = [0xcc, 0x50, 0x55, 0, 0, 1];
    assert_eq!(cetra.exchange_response(&[0xcc, 0x50, 0x55], &[&echo]), None);

    let delta = Headset::new(HeadsetModel::DeltaIi);
    assert_eq!(delta.padded_packet(&[0xcc]).len(), 64);
    assert_eq!(
        delta.exchange_response(&[0xcc, 0x50, 0x55], &[&[0xcc, 0x70, 1], &echo]),
        Some(echo.to_vec())
    );
    assert_eq!(
        delta.exchange_response(&[0xcc, 0x50, 0x55], &[&[0xcc, 0xff, 0xaa]]),
        None
    );
}

// AsusHeadset.cs:464-465
#[test]
fn read_lighting_requests_use_12_13_and_12_03_only_for_base_read_lighting() {
    for model in [
        HeadsetModel::CetraSpeedNova,
        HeadsetModel::Clavis,
        HeadsetModel::DeltaIi,
        HeadsetModel::DeltaIiKjp,
        HeadsetModel::Pelta,
    ] {
        let headset = Headset::new(model);
        assert_eq!(
            headset.lighting_status_request(),
            Some(vec![0xcc, 0x12, 0x13])
        );
        assert_eq!(
            headset.lighting_config_request(),
            Some(vec![0xcc, 0x12, 0x03])
        );
    }
    // CetraRgb/DeltaS 覆写为读 AppConfig，StrixGo24 无 RGB
    for model in [
        HeadsetModel::CetraRgb,
        HeadsetModel::DeltaS,
        HeadsetModel::StrixGo24,
    ] {
        let headset = Headset::new(model);
        assert_eq!(headset.lighting_status_request(), None);
        assert_eq!(headset.lighting_config_request(), None);
        assert_eq!(headset.read_lighting(PREVIOUS, None, None), None);
    }
}

// AsusHeadset.cs:470
#[test]
fn base_parse_lighting_keeps_effect_outside_1_to_5_but_reads_brightness_and_color() {
    let delta = Headset::new(HeadsetModel::DeltaIi);
    for (value, mode) in [
        (1, HeadsetLightingMode::Static),
        (5, HeadsetLightingMode::Rainbow),
    ] {
        assert_eq!(
            delta.parse_lighting(PREVIOUS, &[0, 0, 0, 0, 0, value, 30, 1, 2, 3]),
            Some(lighting(mode, 30, Rgb { r: 1, g: 2, b: 3 }))
        );
    }
    for value in [0, 6, 7, 0xff] {
        assert_eq!(
            delta.parse_lighting(PREVIOUS, &[0, 0, 0, 0, 0, value, 200, 4, 5, 6]),
            Some(lighting(
                HeadsetLightingMode::Breathing,
                100,
                Rgb { r: 4, g: 5, b: 6 }
            ))
        );
    }
}

// Clavis.cs:99
#[test]
fn clavis_parse_lighting_accepts_1_to_6_and_keeps_brightness() {
    let clavis = Headset::new(HeadsetModel::Clavis);
    let mut config = [0u8; 13];
    config[6] = 77;
    config[10..13].copy_from_slice(&[7, 8, 9]);
    config[5] = 6;
    assert_eq!(
        clavis.parse_lighting(PREVIOUS, &config),
        Some(lighting(
            HeadsetLightingMode::MqaIndicator,
            40,
            Rgb { r: 7, g: 8, b: 9 }
        ))
    );
    for value in [0, 7] {
        config[5] = value;
        assert_eq!(
            clavis.parse_lighting(PREVIOUS, &config),
            Some(lighting(
                HeadsetLightingMode::Breathing,
                40,
                Rgb { r: 7, g: 8, b: 9 }
            ))
        );
    }
}

// CetraSpeedNova.cs:53
#[test]
fn speed_nova_parse_lighting_uses_config_6_in_1_to_4() {
    let speed = Headset::new(HeadsetModel::CetraSpeedNova);
    assert_eq!(
        speed.parse_lighting(PREVIOUS, &[0, 0, 0, 0, 0, 1, 4, 1, 2, 3]),
        Some(lighting(
            HeadsetLightingMode::ColorCycle,
            40,
            Rgb { r: 1, g: 2, b: 3 }
        ))
    );
    assert_eq!(
        speed.parse_lighting(PREVIOUS, &[0, 0, 0, 0, 0, 3, 5, 1, 2, 3]),
        Some(lighting(
            HeadsetLightingMode::Breathing,
            40,
            Rgb { r: 1, g: 2, b: 3 }
        ))
    );
}

// AsusHeadset.cs:467-469
#[test]
fn read_lighting_status_byte_zero_means_off_otherwise_effect() {
    let delta = Headset::new(HeadsetModel::DeltaIi);
    let config = [0xcc, 0x12, 0x03, 0, 0, 3, 50, 1, 2, 3];
    let effect = lighting(HeadsetLightingMode::Strobing, 50, Rgb { r: 1, g: 2, b: 3 });
    assert_eq!(
        delta.read_lighting(PREVIOUS, Some(&[0xcc, 0x12, 0x13, 0, 0, 0]), Some(&config)),
        Some(HeadsetLightingRead {
            mode: HeadsetLightingMode::Off,
            effect
        })
    );
    assert_eq!(
        delta.read_lighting(PREVIOUS, Some(&[0xcc, 0x12, 0x13, 0, 0, 1]), Some(&config)),
        Some(HeadsetLightingRead {
            mode: HeadsetLightingMode::Strobing,
            effect
        })
    );
    // status 为 null 时沿用 effect；config 为 null 时不解析
    assert_eq!(
        delta.read_lighting(PREVIOUS, None, None),
        Some(HeadsetLightingRead {
            mode: HeadsetLightingMode::Breathing,
            effect: PREVIOUS
        })
    );
}

// CetraRgb.cs:80 / DeltaS.cs:29
#[test]
fn config_backed_lighting_restores_stored_mode_and_keeps_effect_when_off() {
    let cetra = Headset::new(HeadsetModel::CetraRgb);
    assert_eq!(
        cetra.lighting_config_keys(),
        Some(("headset_mode_CetraRgb", "headset_color_CetraRgb"))
    );
    assert_eq!(
        Headset::new(HeadsetModel::DeltaS).lighting_config_keys(),
        Some(("headset_mode_DeltaS", "headset_color_DeltaS"))
    );
    assert_eq!(
        Headset::new(HeadsetModel::DeltaIi).lighting_config_keys(),
        None
    );
    let previous = HeadsetLightingRead {
        mode: HeadsetLightingMode::Static,
        effect: PREVIOUS,
    };
    assert_eq!(
        cetra.lighting_from_config(previous, 0, Rgb::RED),
        Some(HeadsetLightingRead {
            mode: HeadsetLightingMode::Off,
            effect: lighting(HeadsetLightingMode::Breathing, 40, Rgb::RED)
        })
    );
    assert_eq!(
        cetra.lighting_from_config(previous, 4, Rgb::RED),
        Some(HeadsetLightingRead {
            mode: HeadsetLightingMode::ColorCycle,
            effect: lighting(HeadsetLightingMode::ColorCycle, 40, Rgb::RED)
        })
    );
    assert_eq!(
        Headset::new(HeadsetModel::Pelta).lighting_from_config(previous, 1, Rgb::RED),
        None
    );
}

// AsusHeadset.cs:488-492 + 各型号 ApplyLighting 覆写
#[test]
fn write_lighting_sends_50_55_only_for_models_overriding_apply_lighting() {
    let color = Rgb { r: 1, g: 2, b: 3 };
    for model in [
        HeadsetModel::DeltaIi,
        HeadsetModel::DeltaIiKjp,
        HeadsetModel::Pelta,
    ] {
        assert_eq!(
            Headset::new(model).lighting_apply_plan(HeadsetLightingMode::Strobing, 60, color),
            Some(vec![vec![0xcc, 0x51, 0x28, 0, 0, 3, 60, 1, 2, 3]])
        );
    }
    assert_eq!(
        Headset::new(HeadsetModel::CetraSpeedNova).lighting_apply_plan(
            HeadsetLightingMode::Strobing,
            60,
            color
        ),
        Some(vec![
            vec![0xcc, 0x51, 0x28, 0, 0, 1, 3, 1, 2, 3],
            vec![0xcc, 0x50, 0x55]
        ])
    );
    assert_eq!(
        Headset::new(HeadsetModel::CetraRgb).lighting_apply_plan(
            HeadsetLightingMode::Breathing,
            60,
            color
        ),
        Some(vec![
            vec![0xcc, 0x51, 0x28, 0, 0, 2, 1, 0, 0xff, 0, 1, 2, 3],
            vec![0xcc, 0x50, 0x55]
        ])
    );
    assert_eq!(
        Headset::new(HeadsetModel::StrixGo24).lighting_apply_plan(
            HeadsetLightingMode::Static,
            60,
            color
        ),
        None
    );
}

// CetraRgb.cs:115 / Clavis.cs:126
#[test]
fn cetra_rgb_and_clavis_turn_lighting_off_write_black_static_then_apply() {
    assert_eq!(
        Headset::new(HeadsetModel::CetraRgb).lighting_off_plan(),
        Some(vec![
            vec![0xcc, 0x51, 0x28, 0, 0, 1, 0, 0, 0xff, 0, 0, 0, 0],
            vec![0xcc, 0x50, 0x55]
        ])
    );
    assert_eq!(
        Headset::new(HeadsetModel::Clavis).lighting_off_plan(),
        Some(vec![
            vec![0xcc, 0x51, 0x28, 0, 0, 1, 0, 4, 0, 0, 0, 0, 0],
            vec![0xcc, 0x50, 0x55]
        ])
    );
    assert_eq!(
        Headset::new(HeadsetModel::Pelta).lighting_off_plan(),
        Some(vec![vec![0xcc, 0x51, 0x10, 0, 0, 0]])
    );
    assert_eq!(Headset::new(HeadsetModel::DeltaS).lighting_off_plan(), None);
    assert_eq!(
        Headset::new(HeadsetModel::StrixGo24).lighting_off_plan(),
        None
    );
    // CetraRgb、DeltaS 的 TurnLightingOn 为空
    assert_eq!(
        Headset::new(HeadsetModel::CetraRgb).lighting_toggle_packet(true),
        None
    );
    assert_eq!(
        Headset::new(HeadsetModel::DeltaS).lighting_toggle_packet(true),
        None
    );
}

// DeltaS.cs:132
#[test]
fn delta_s_turn_lighting_off_writes_two_black_static_frames() {
    let plan = delta_s_lighting_off_plan(0xcc);
    let frame = delta_s_lighting_frame(0xcc, HeadsetLightingMode::Static, Some(Rgb::BLACK));
    assert_eq!(frame.len(), 22);
    assert_eq!(plan.len(), 44);
    assert_eq!(&plan[..22], frame.as_slice());
    assert_eq!(&plan[22..], frame.as_slice());
    assert_eq!(
        plan.iter()
            .filter(|step| **step == HeadsetStep::DelayMs(20))
            .count(),
        4
    );
}

// DeltaS.cs:97-119
#[test]
fn delta_s_direct_mode_and_music_enter_exit_follow_register_order() {
    let on = delta_s_direct_mode_packets(0xcc, true);
    assert_eq!(
        on,
        vec![
            vec![0xcc, 0x80, 0, 0xcc, 0, 1, 0, 2, 0x80, 0x20],
            vec![0xcc, 0x80, 0, 0xcc, 0, 1, 1, 1, 1],
            vec![0xcc, 0x80, 0, 0xcc, 0, 1, 0, 2, 0x80, 0x2f],
            vec![0xcc, 0x80, 0, 0xcc, 0, 1, 1, 1, 1],
            vec![0xcc, 0x80, 0, 0xce, 0, 1, 0, 2, 0x80, 0x20],
            vec![0xcc, 0x80, 0, 0xce, 0, 1, 1, 1, 1],
            vec![0xcc, 0x80, 0, 0xce, 0, 1, 0, 2, 0x80, 0x2f],
            vec![0xcc, 0x80, 0, 0xce, 0, 1, 1, 1, 1],
        ]
    );
    let off = delta_s_direct_mode_packets(0xcc, false);
    assert_eq!(off[1], vec![0xcc, 0x80, 0, 0xcc, 0, 1, 1, 1, 0]);
    assert_eq!(off[5], vec![0xcc, 0x80, 0, 0xce, 0, 1, 1, 1, 0]);

    let enter = delta_s_enter_music_packets(0xcc);
    assert_eq!(enter[0], vec![0xcc, 0x60, 0x10, 0, 0, 0]);
    assert_eq!(&enter[1..], on.as_slice());

    let exit = delta_s_exit_music_packets(0xcc);
    assert_eq!(exit.len(), 10);
    assert_eq!(exit[0], vec![0xcc, 0x60, 0x10, 0, 0, 0]);
    assert_eq!(&exit[1..9], off.as_slice());
    assert_eq!(exit[9], vec![0xcc, 0x60, 0x10, 0, 0, 1]);
}

// AsusHeadset.cs:662
#[test]
fn dirac_packet_is_41_05_with_enabled_flag_only_on_speed_nova() {
    let speed = Headset::new(HeadsetModel::CetraSpeedNova);
    assert_eq!(
        speed.dirac_packet(true),
        Some(vec![0xcc, 0x41, 0x05, 0, 0, 1])
    );
    assert_eq!(
        speed.dirac_packet(false),
        Some(vec![0xcc, 0x41, 0x05, 0, 0, 0])
    );
    for model in ALL
        .into_iter()
        .filter(|m| *m != HeadsetModel::CetraSpeedNova)
    {
        assert_eq!(Headset::new(model).dirac_packet(true), None);
    }
}

// AsusHeadset.cs:636-660 / AsusHeadsetSettings.cs:411-440
#[test]
fn voice_prompt_and_anc_packets_assert_exact_bytes() {
    let delta = Headset::new(HeadsetModel::DeltaIi);
    // AsusHeadsetSettings.voicePrompts = { 1, 2, 0 }
    for value in [1, 2, 0] {
        assert_eq!(
            delta.voice_prompt_packet(value),
            Some(vec![0xcc, 0x41, 0x0a, 0, 0, value])
        );
    }
    for model in [
        HeadsetModel::CetraRgb,
        HeadsetModel::Clavis,
        HeadsetModel::DeltaS,
        HeadsetModel::StrixGo24,
    ] {
        assert_eq!(Headset::new(model).voice_prompt_packet(1), None);
    }

    let speed = Headset::new(HeadsetModel::CetraSpeedNova);
    assert_eq!(
        speed.anc_packets(1, true, Some(2)),
        Some(vec![
            vec![0xcc, 0x41, 0x08, 0, 0, 1],
            vec![0xcc, 0x41, 0x0d, 0, 0, 1],
            vec![0xcc, 0x41, 0x0c, 0, 0, 2],
        ])
    );
    assert_eq!(
        speed.anc_packets(1, false, Some(0)),
        Some(vec![
            vec![0xcc, 0x41, 0x08, 0, 0, 1],
            vec![0xcc, 0x41, 0x0d, 0, 0, 0],
            vec![0xcc, 0x41, 0x0c, 0, 0, 0],
        ])
    );
    // AncLevel < 0（None）或 mode != 1 时不重发等级
    assert_eq!(
        speed.anc_packets(1, true, None),
        Some(vec![vec![0xcc, 0x41, 0x08, 0, 0, 1]])
    );
    assert_eq!(
        speed.anc_packets(2, true, Some(1)),
        Some(vec![vec![0xcc, 0x41, 0x08, 0, 0, 2]])
    );
    assert_eq!(delta.anc_packets(1, true, Some(1)), None);
}

// AsusHeadset.cs:686-693
#[test]
fn equalizer_gain_plan_waits_100ms_after_enable_before_the_table() {
    let pelta = Headset::new(HeadsetModel::Pelta);
    let plan = pelta.equalizer_gain_plan(&[12; 10]).unwrap();
    assert_eq!(plan.len(), 13);
    assert_eq!(
        plan[0],
        HeadsetStep::Packet(vec![0xcc, 0x41, 0x03, 0, 0, 1])
    );
    assert_eq!(plan[1], HeadsetStep::DelayMs(100));
    let mut table = vec![0xcc, 0x41, 0x04, 0, 0];
    table.extend([12; 10]);
    assert_eq!(plan[2], HeadsetStep::Packet(table));
    assert_eq!(
        plan[12],
        HeadsetStep::Packet(vec![0xcc, 0x41, 0x06, 0, 0, 9, 12])
    );
    // 空增益表与 C# 一致：仍发启用、等待和空表
    assert_eq!(
        pelta.equalizer_gain_plan(&[]),
        Some(vec![
            HeadsetStep::Packet(vec![0xcc, 0x41, 0x03, 0, 0, 1]),
            HeadsetStep::DelayMs(100),
            HeadsetStep::Packet(vec![0xcc, 0x41, 0x04, 0, 0]),
        ])
    );
    assert_eq!(
        Headset::new(HeadsetModel::Clavis).equalizer_gain_plan(&[1]),
        None
    );
}

// AsusHeadset.cs:710 / Clavis.cs:70 / StrixGo24.cs:42
#[test]
fn read_noise_reduction_41_20_only_for_base_override_models() {
    for model in [
        HeadsetModel::Clavis,
        HeadsetModel::DeltaS,
        HeadsetModel::StrixGo24,
    ] {
        let headset = Headset::new(model);
        assert!(
            !headset
                .audio_read_requests()
                .contains(&vec![headset.report_id, 0x41, 0x20])
        );
        assert_eq!(
            headset.parse_noise_reduction(&[0, 0x41, 0x20, 0, 0, 1, 1]),
            None
        );
    }
    assert_eq!(
        Headset::new(HeadsetModel::Clavis).audio_read_requests(),
        Vec::<Vec<u8>>::new()
    );
    assert_eq!(
        Headset::new(HeadsetModel::StrixGo24).audio_read_requests(),
        Vec::<Vec<u8>>::new()
    );
    for model in [
        HeadsetModel::DeltaIi,
        HeadsetModel::DeltaIiKjp,
        HeadsetModel::Pelta,
    ] {
        assert!(
            Headset::new(model)
                .audio_read_requests()
                .contains(&vec![0xcc, 0x41, 0x20])
        );
    }
    assert!(
        !Headset::new(HeadsetModel::CetraSpeedNova)
            .audio_read_requests()
            .contains(&vec![0xcc, 0x41, 0x20])
    );
}

#[test]
fn config_backed_noise_reduction_matches_override_semantics() {
    let clavis = Headset::new(HeadsetModel::Clavis);
    assert_eq!(
        clavis.noise_reduction_config_key(),
        Some("headset_nc_Clavis")
    );
    assert_eq!(
        clavis.noise_reduction_from_config(-1, 2),
        Some(NoiseReductionState {
            enabled: false,
            level: 0
        })
    );
    assert_eq!(
        clavis.noise_reduction_from_config(2, 0),
        Some(NoiseReductionState {
            enabled: true,
            level: 2
        })
    );
    assert_eq!(clavis.noise_reduction_config_value(true, 1), Some(1));
    assert_eq!(clavis.noise_reduction_config_value(false, 1), Some(-1));
    assert_eq!(
        clavis.microphone_type_config_key(),
        Some("headset_mic_Clavis")
    );
    assert_eq!(clavis.microphone_type_from_config(-1), Some(0));

    let strix = Headset::new(HeadsetModel::StrixGo24);
    assert_eq!(
        strix.noise_reduction_config_key(),
        Some("headset_nc_StrixGo24")
    );
    assert_eq!(
        strix.noise_reduction_from_config(1, 2),
        Some(NoiseReductionState {
            enabled: true,
            level: 2
        })
    );
    assert_eq!(
        strix.noise_reduction_from_config(-1, 2),
        Some(NoiseReductionState {
            enabled: false,
            level: 2
        })
    );
    assert_eq!(strix.noise_reduction_config_value(true, 5), Some(1));
    assert_eq!(strix.microphone_type_from_config(1), None);

    let delta = Headset::new(HeadsetModel::DeltaIi);
    assert_eq!(delta.noise_reduction_config_key(), None);
    assert_eq!(delta.noise_reduction_from_config(1, 0), None);
}

// AsusHeadset.cs:718-722
#[test]
fn base_set_noise_reduction_sends_41_02_and_level_gated_41_10() {
    for model in [HeadsetModel::DeltaIi, HeadsetModel::DeltaIiKjp] {
        assert_eq!(
            Headset::new(model).noise_reduction_packets(true, 2),
            Some(vec![
                vec![0xcc, 0x41, 0x02, 0, 0, 1],
                vec![0xcc, 0x41, 0x10, 0, 0, 2]
            ])
        );
    }
    assert_eq!(
        Headset::new(HeadsetModel::DeltaIi).noise_reduction_packets(false, 1),
        Some(vec![
            vec![0xcc, 0x41, 0x02, 0, 0, 0],
            vec![0xcc, 0x41, 0x10, 0, 0, 1]
        ])
    );
    // Pelta 关闭 HasNoiseReductionLevel
    assert_eq!(
        Headset::new(HeadsetModel::Pelta).noise_reduction_packets(true, 2),
        Some(vec![vec![0xcc, 0x41, 0x02, 0, 0, 1]])
    );
    for model in [HeadsetModel::CetraRgb, HeadsetModel::CetraSpeedNova] {
        assert_eq!(Headset::new(model).noise_reduction_packets(true, 1), None);
    }
}

// Pelta.cs
#[test]
fn pelta_has_fourteen_presets_gain_cap_24_and_sidetone_cap_100() {
    let pelta = Headset::new(HeadsetModel::Pelta);
    let presets = pelta.equalizer_presets();
    assert_eq!(presets.len(), 14);
    let names: Vec<_> = presets.iter().map(|preset| preset.name).collect();
    assert_eq!(
        names,
        [
            "Default",
            "Classic",
            "Hip hop",
            "Jazz",
            "Metal",
            "Rock",
            "Techno",
            "Vocal",
            "Communication",
            "Immersive",
            "Movie",
            "Music",
            "CS2",
            "FPS"
        ]
    );
    assert_eq!(presets[0].gains, &[12; 10]);
    assert_eq!(presets[2].gains, &[11, 16, 17, 13, 12, 12, 12, 12, 16, 16]);
    assert_eq!(presets[8].gains, &[2, 10, 10, 11, 13, 14, 14, 13, 8, 9]);
    assert_eq!(presets[13].gains, &[0, 8, 10, 9, 12, 13, 15, 15, 10, 10]);
    assert_eq!(pelta.max_equalizer_gain(), 24);
    assert_eq!(pelta.custom_preset_default(), [12; 10]);
    assert_eq!(pelta.max_sidetone(), 100);
    assert!(!pelta.capabilities().noise_reduction_level);
    assert_eq!(
        pelta.parse_audio_response(&[0xcc, 0x12, 0x19], &[0xcc, 0x12, 0x19, 0, 0, 150]),
        Some(AudioResponse::SidetoneLevel(100))
    );
    assert_eq!(
        pelta.supported_lighting_modes(),
        &[
            HeadsetLightingMode::Static,
            HeadsetLightingMode::Breathing,
            HeadsetLightingMode::Strobing,
            HeadsetLightingMode::ColorCycle
        ]
    );
}

// StrixGo24.cs:123-129
#[test]
fn strix_go_energy_settings_encode_seconds_little_endian() {
    let strix = Headset::new(HeadsetModel::StrixGo24);
    assert_eq!(
        strix.energy_settings_packet_with_prompt(20, 30, true),
        Some(vec![
            0xff, 0x0a, 0, 0xff, 4, 0x12, 0xf1, 5, 0x52, 0x0b, 0x08, 0x07
        ])
    );
    assert_eq!(
        strix.energy_settings_packet_with_prompt(0, 2, true),
        Some(vec![
            0xff, 0x0a, 0, 0xff, 4, 0x12, 0xf1, 5, 0x52, 0x0b, 0x78, 0x00
        ])
    );
    assert_eq!(
        Headset::new(HeadsetModel::CetraSpeedNova).energy_settings_packet_with_prompt(20, 5, true),
        Some(vec![0xcc, 0x51, 0x37, 0, 0, 5, 20, 1])
    );
    assert_eq!(
        Headset::new(HeadsetModel::Clavis).energy_settings_packet_with_prompt(20, 5, true),
        None
    );
}
