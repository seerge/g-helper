use super::{brightness::*, elmb::*, native::*, visual::*, *};

fn observed() -> ScreenObservation<'static> {
    ScreenObservation {
        current_rate: Some(60),
        enumerated_rates: Some(&[60, 240, 120]),
        overdrive_supported: true,
        no_overdrive: false,
        current_overdrive: Some(0),
        miniled_primary_supported: false,
    }
}

fn saved(key: &'static str, value: i32) -> ScreenStep {
    ScreenStep::SaveConfig { key, value }
}

fn acpi(args: [u8; 8]) -> ScreenStep {
    ScreenStep::Acpi(AcpiWriteRequest {
        method_id: 0x5356_4544,
        args: args.into(),
    })
}

#[test]
fn auto_modes_and_refresh_flag() {
    let rates = RefreshRates {
        min_rate: Some(48),
        ..RefreshRates::default()
    };
    assert_eq!(
        auto_screen(false, Some(1), None, rates, PowerLine::Online),
        ScreenSettings {
            frequency: Some(1000),
            overdrive: Some(1),
            miniled: None
        }
    );
    assert_eq!(
        auto_screen(true, Some(0), Some(1), rates, PowerLine::Unknown),
        ScreenSettings {
            frequency: Some(48),
            overdrive: Some(0),
            miniled: None
        }
    );
    assert_eq!(
        auto_screen(false, Some(2), Some(8), rates, PowerLine::Offline),
        ScreenSettings {
            frequency: None,
            overdrive: Some(8),
            miniled: None
        }
    );
    assert_eq!(
        auto_screen(
            true,
            None,
            None,
            RefreshRates::default(),
            PowerLine::Offline
        )
        .frequency,
        Some(60)
    );
    assert_eq!(
        set_auto_refresh(0, true, true),
        AutoRefresh {
            save_screen_auto: 0,
            asus_refresh_flag: Some(0)
        }
    );
    assert_eq!(set_auto_refresh(0, false, true).asus_refresh_flag, None);
    assert_eq!(set_auto_refresh(0, true, false).asus_refresh_flag, None);
    assert_eq!(set_asus_refresh_flag(4, true, true), Some(4));
    assert_eq!(set_auto_refresh(1, true, true).asus_refresh_flag, None);
}

#[test]
fn max_rate_order_and_toggle_failure() {
    let rates = RefreshRates {
        min_rate: None,
        max_rate: Some(0),
        cached_screen_max: Some(165),
    };
    assert_eq!(
        rates.maximum(None),
        MaxRate {
            rate: -1,
            save_screen_max: None
        }
    );
    assert_eq!(
        rates.maximum(Some(&[-1, 0])),
        MaxRate {
            rate: 165,
            save_screen_max: None
        }
    );
    assert_eq!(
        RefreshRates {
            max_rate: Some(144),
            ..rates
        }
        .maximum(None),
        MaxRate {
            rate: 144,
            save_screen_max: None
        }
    );
    assert_eq!(
        toggle_screen_rate(Some(61), rates, Some(&[240])),
        [ScreenStep::RefreshRate(60), ScreenStep::InitScreen]
    );
    assert_eq!(
        toggle_screen_rate(Some(60), rates, Some(&[240, 120])),
        [
            saved("screen_max", 240),
            ScreenStep::RefreshRate(240),
            ScreenStep::InitScreen
        ]
    );
    assert_eq!(
        toggle_screen_rate(Some(60), RefreshRates::default(), Some(&[])),
        [ScreenStep::RefreshRate(-1), ScreenStep::InitScreen]
    );
    assert!(toggle_screen_rate(Some(-1), rates, Some(&[240])).is_empty());
}

#[test]
fn set_screen_orders_refresh_overdrive_and_miniled() {
    let settings = ScreenSettings {
        frequency: Some(1001),
        overdrive: Some(1),
        miniled: Some(2),
    };
    let rates = RefreshRates::default();
    assert_eq!(
        set_screen(settings, observed(), rates),
        [
            saved("screen_max", 240),
            ScreenStep::RefreshRate(240),
            acpi([0x19, 0, 5, 0, 1, 0, 0, 0]),
            acpi([0x2e, 0, 5, 0, 2, 0, 0, 0]),
            ScreenStep::WaitMs(100),
            ScreenStep::InitScreen,
        ]
    );
    let off = ScreenObservation {
        current_rate: None,
        ..observed()
    };
    assert!(set_screen(settings, off, rates).is_empty());
    let no_overdrive = ScreenObservation {
        no_overdrive: true,
        current_overdrive: Some(1),
        miniled_primary_supported: true,
        ..observed()
    };
    assert_eq!(
        set_screen(
            ScreenSettings {
                frequency: Some(60),
                ..settings
            },
            no_overdrive,
            rates
        ),
        [
            acpi([0x19, 0, 5, 0, 0, 0, 0, 0]),
            acpi([0x1e, 0, 5, 0, 2, 0, 0, 0]),
            ScreenStep::InitScreen,
        ]
    );
    assert_eq!(
        set_screen(
            ScreenSettings {
                miniled: None,
                ..settings
            },
            ScreenObservation {
                overdrive_supported: false,
                enumerated_rates: Some(&[]),
                ..observed()
            },
            rates
        ),
        [ScreenStep::InitScreen],
    );
}

#[test]
fn miniled_cycle_saves_even_without_screen() {
    let rates = RefreshRates::default();
    let off = ScreenObservation {
        current_rate: Some(-1),
        ..observed()
    };
    for (primary, secondary, label, value) in [
        (Some(1), Some(2), MiniLedLabel::OneZone, 0),
        (Some(0), Some(1), MiniLedLabel::Multizone, 1),
        (None, Some(1), MiniLedLabel::OneZone, 2),
        (None, Some(2), MiniLedLabel::Multizone, 0),
        (None, None, MiniLedLabel::MultizoneStrong, 1),
    ] {
        assert_eq!(
            toggle_miniled(primary, secondary, off, rates),
            (label, vec![saved("miniled", value)])
        );
    }
    assert_eq!(
        toggle_miniled(Some(1), None, observed(), rates),
        (
            MiniLedLabel::OneZone,
            vec![
                saved("miniled", 0),
                acpi([0x2e, 0, 5, 0, 0, 0, 0, 0]),
                ScreenStep::WaitMs(100),
                ScreenStep::InitScreen,
            ]
        )
    );
    assert!(force_miniled(&ModelIdentity::new("rog g634jyr", ""), None));
    assert!(force_miniled(&ModelIdentity::new("other", ""), Some(1)));
    assert!(!force_miniled(&ModelIdentity::new("other", ""), Some(2)));
}

#[test]
fn miniled_init_uses_separate_hdr_samples_and_init_order() {
    let input = MiniLedInit {
        forced: true,
        hdr_for_miniled: true,
        hdr_for_elmb: false,
        hdr_control: Some(3),
        miniled: Some(2),
        primary_supported: false,
        elmb_supported: true,
        elmb: Some(1),
    };
    assert_eq!(
        init_miniled(input),
        [
            saved("hdr_control", 3),
            acpi([0x71, 0, 5, 0, 3, 0, 0, 0]),
            ScreenStep::Elmb(1),
        ]
    );
    assert_eq!(
        init_miniled(MiniLedInit {
            hdr_for_miniled: false,
            hdr_for_elmb: true,
            ..input
        }),
        [acpi([0x2e, 0, 5, 0, 2, 0, 0, 0]), ScreenStep::WaitMs(100),]
    );
    assert_eq!(
        init_miniled(MiniLedInit {
            forced: false,
            ..input
        }),
        [ScreenStep::Elmb(1)]
    );
    assert!(set_miniled(Some(-1), true).is_empty());
    assert_eq!(init_elmb(true, None, false), None);
    assert_eq!(init_elmb(false, Some(1), false), None);
}

#[test]
fn hdr_fhd_and_optimal_brightness_payloads() {
    assert!(set_hdr_control(None).is_empty());
    assert_eq!(
        toggle_hdr_control(Some(1)),
        [
            saved("hdr_control", 1),
            acpi([0x71, 0, 5, 0, 1, 0, 0, 0]),
            ScreenStep::WaitMs(200),
            ScreenStep::InitScreen,
        ]
    );
    assert_eq!(
        toggle_hdr_control(None)[1],
        acpi([0x71, 0, 5, 0, 0, 0, 0, 0])
    );
    assert!(toggle_fhd(Some(1), false).is_empty());
    assert_eq!(
        toggle_fhd(Some(1), true),
        [
            acpi([0x1c, 0, 5, 0, 0, 0, 0, 0]),
            ScreenStep::RebootAfterSeconds(1),
        ]
    );
    assert_eq!(toggle_fhd(None, true)[0], acpi([0x1c, 0, 5, 0, 1, 0, 0, 0]));
    assert_eq!(init_optimal_brightness(Some(-4), PowerLine::Offline), None);
    assert_eq!(
        set_optimal_brightness(2, PowerLine::Offline),
        [
            saved("optimal_brightness", 2),
            acpi([0x2a, 0, 5, 0, 1, 0, 0, 0]),
        ]
    );
    for power in [PowerLine::Online, PowerLine::Unknown] {
        assert_eq!(
            init_optimal_brightness(Some(2), power),
            Some([
                saved("optimal_brightness", 2),
                acpi([0x2a, 0, 5, 0, 0, 0, 0, 0]),
            ])
        );
    }
    assert_eq!(
        set_optimal_brightness(-2, PowerLine::Online),
        [
            saved("optimal_brightness", -2),
            acpi([0x2a, 0, 5, 0, 0xfe, 0xff, 0xff, 0xff]),
        ]
    );
}

#[test]
fn init_screen_cache_layers_and_status() {
    let input = ScreenInit {
        current_rate: None,
        enumerated_rates: None,
        cached_max_frequency: Some(144),
        screen_auto: Some(2),
        overdrive_supported: true,
        no_overdrive: true,
        overdrive: Some(1),
        miniled1: None,
        miniled2: Some(2),
        color: None,
        fhd: Some(1),
        hdr_control: Some(0),
    };
    let (status, steps) = init_screen(
        input,
        RefreshRates::default(),
        &ModelIdentity::new("GX650", ""),
    );
    assert_eq!(
        status,
        ScreenStatus {
            enabled: false,
            auto: false,
            frequency: -1,
            max_frequency: 144,
            overdrive_setting: false,
            overdrive: 0,
            miniled1: -1,
            miniled2: 2,
            color: ColorStatus {
                hdr: false,
                acm: false
            },
            fhd: 1,
            hdr_control: 0,
        }
    );
    assert_eq!(
        steps,
        [
            saved("miniled", 2),
            saved("frequency", -1),
            saved("overdrive", 0)
        ]
    );
    let input = ScreenInit {
        current_rate: Some(0),
        enumerated_rates: Some(&[60, 120]),
        no_overdrive: false,
        overdrive: None,
        miniled1: Some(0),
        color: Some(ColorStatus {
            hdr: true,
            acm: false,
        }),
        ..input
    };
    let (status, steps) = init_screen(
        input,
        RefreshRates::default(),
        &ModelIdentity::new("GA401QM", ""),
    );
    assert!(status.enabled);
    assert_eq!(
        (status.max_frequency, status.overdrive, status.fhd),
        (120, -1, -1)
    );
    assert_eq!(
        steps,
        [
            saved("screen_max", 120),
            saved("max_frequency", 120),
            saved("miniled", 0),
            saved("frequency", 0),
            saved("overdrive", -1),
        ]
    );
}

#[test]
fn native_path_first_match_and_primary_fallback() {
    let external = Target {
        technology: 5,
        friendly_name: Some("Desk"),
    };
    let named_panel = Target {
        technology: 6,
        friendly_name: Some("Panel"),
    };
    let embedded = Target {
        technology: 11,
        friendly_name: Some("Embedded"),
    };
    let paths = [
        DisplayPath {
            target: None,
            source_name: Some("ignored"),
        },
        DisplayPath {
            target: Some(external),
            source_name: Some(r"\\.\DISPLAY3"),
        },
        DisplayPath {
            target: Some(named_panel),
            source_name: None,
        },
        DisplayPath {
            target: Some(embedded),
            source_name: Some(r"\\.\DISPLAY4\Tail"),
        },
    ];
    assert_eq!(
        find_laptop_screen(&paths, Some("Panel"), Some(r"\\.\DISPLAY1")),
        Some(LaptopScreen {
            save_internal_name: Some("Panel"),
            device_name: Some(r"\\.\DISPLAY1"),
        })
    );
    assert_eq!(
        find_laptop_screen(&paths, None, None),
        Some(LaptopScreen {
            save_internal_name: Some("Embedded"),
            device_name: Some(r"\\.\DISPLAY4"),
        })
    );
    assert_eq!(find_laptop_screen(&paths[..2], None, Some("primary")), None);
    assert!(!is_external_display_connected(
        &[None, Some(named_panel), Some(embedded)],
        Some("Panel")
    ));
    assert!(is_external_display_connected(
        &[Some(external)],
        Some("Panel")
    ));
    assert_eq!(extract_display("abc"), None);
}

#[test]
fn ccd_error_order_and_color_bits() {
    let external = Target {
        technology: 5,
        friendly_name: Some("External"),
    };
    let panel = Target {
        technology: i32::MIN,
        friendly_name: Some("Internal"),
    };
    let hdr = AdvancedColor {
        flags: 0x0a,
        bits_per_channel: 8,
    };
    let acm = AdvancedColor {
        flags: 6,
        bits_per_channel: 10,
    };
    let paths = [
        ColorPath {
            target: Some(external),
            color: None,
        },
        ColorPath {
            target: Some(panel),
            color: Some(hdr),
        },
    ];
    assert_eq!(
        get_hdr_status(ColorPaths::Active(&paths), None),
        Err(ColorLookupError::AdvancedColor)
    );
    assert_eq!(
        get_hdr_status(ColorPaths::Active(&paths[1..]), None),
        Ok(ColorStatus {
            hdr: true,
            acm: false
        })
    );
    assert_eq!(
        get_hdr_status(
            ColorPaths::Active(&[ColorPath {
                target: None,
                color: Some(hdr)
            }]),
            None
        ),
        Err(ColorLookupError::TargetName)
    );
    assert_eq!(
        get_hdr_status(ColorPaths::BufferSizesFailed, None),
        Err(ColorLookupError::BufferSizes)
    );
    assert_eq!(
        get_hdr_status(ColorPaths::QueryFailed, None),
        Ok(ColorStatus {
            hdr: false,
            acm: false
        })
    );
    assert!(!is_hdr(ColorPaths::Active(&paths), None));
    assert_eq!(
        acm.status(),
        ColorStatus {
            hdr: false,
            acm: true
        }
    );
    assert_eq!(
        AdvancedColor {
            bits_per_channel: 8,
            ..acm
        }
        .status(),
        ColorStatus {
            hdr: false,
            acm: false
        }
    );
}

#[test]
fn native_headers_and_devmode_patch_bytes() {
    let id = PathId {
        adapter_low: 0x1234abcd,
        adapter_high: -2,
        id: 0x201,
    };
    assert_eq!(
        DeviceInfo::TargetName.header(id),
        [
            2, 0, 0, 0, 0xa4, 1, 0, 0, 0xcd, 0xab, 0x34, 0x12, 0xfe, 0xff, 0xff, 0xff, 1, 2, 0, 0,
        ]
    );
    assert_eq!(
        DeviceInfo::SourceName.header(id)[..8],
        [1, 0, 0, 0, 84, 0, 0, 0]
    );
    assert_eq!(
        DeviceInfo::AdvancedColor.header(id)[..8],
        [9, 0, 0, 0, 32, 0, 0, 0]
    );
    let mut expected = [0; 156];
    expected[36] = 156;
    let mode = create_devmode();
    assert_eq!(mode, expected);
    let mut returned = mode;
    returned[40] = 0x80;
    returned[120] = 60;
    assert_eq!(get_refresh_rate(Some(&returned)), 60);
    assert_eq!(get_refresh_rate(None), -1);
    assert_eq!(set_refresh_rate(None, 240), None);
    assert_eq!(set_refresh_rate(Some(returned), 60), None);
    expected[40] = 0x80;
    expected[120..124].copy_from_slice(&[0x2c, 1, 0, 0]);
    assert_eq!(set_refresh_rate(Some(returned), 300), Some(expected));
}

#[test]
fn intel_and_nvidia_aux_layouts() {
    let mut init = [0; 36];
    init[..12].copy_from_slice(&[36, 0, 0, 0, 0, 0, 0, 0, 1, 0, 1, 0]);
    assert_eq!(intel_init_args(), init);
    let mut intel = [0; 176];
    intel[..20].copy_from_slice(&[
        176, 0, 0, 0, 0, 0, 0, 0, 2, 0, 0, 0, 1, 0, 0, 0, 0x4c, 4, 0, 0,
    ]);
    intel[36] = 1;
    intel[40] = 0xff;
    assert_eq!(intel_aux_args(511), intel);
    intel[8] = 1;
    intel[40] = 0;
    assert_eq!(intel_aux_args(-2), intel);
    let mut nvidia = [0; 112];
    nvidia[..16].copy_from_slice(&[
        0x70, 0, 3, 0, 0x78, 0x56, 0x34, 0x12, 1, 0, 0, 0, 0x4c, 4, 0, 0,
    ]);
    nvidia[32] = 4;
    assert_eq!(nvidia_aux_args(0x1234_5678, -1), nvidia);
    nvidia[8] = 0;
    nvidia[16] = 4;
    assert_eq!(nvidia_aux_args(0x1234_5678, 260), nvidia);
    assert_eq!(aux_result(0, 255), 255);
    assert_eq!(aux_result(1, 255), -1);
}

#[test]
fn elmb_probe_prefers_intel_and_caches_failure() {
    let uninitialized = Discovery::Uninitialized;
    let intel = Some(Panel::Intel { output_index: 1 });
    let nvidia = Some(Panel::Nvidia {
        display_index: 1,
        display_id: 56,
    });
    assert_eq!(
        select_panel(false, uninitialized, &[0], &[]),
        (uninitialized, None)
    );
    assert_eq!(
        select_panel(true, uninitialized, &[-1, 0, 5], &[(44, 1)]),
        (Discovery::Initialized(intel), intel)
    );
    assert_eq!(
        select_panel(true, uninitialized, &[-1], &[(44, -1), (56, 1)]),
        (Discovery::Initialized(nvidia), nvidia)
    );
    assert_eq!(
        select_panel(true, uninitialized, &[-1], &[]),
        (Discovery::Initialized(None), None)
    );
    assert_eq!(
        select_panel(true, Discovery::Initialized(None), &[0], &[(44, 1)]),
        (Discovery::Initialized(None), None)
    );
    assert!(is_elmb_model(&ModelIdentity::new("g835lwg", "")));
    assert!(!is_elmb_model(&ModelIdentity::new("g835lw", "")));
}

#[test]
fn brightness_wmi_and_oled_boundaries() {
    assert_eq!(get_brightness(&[97, 98]), 97);
    assert_eq!(get_brightness(&[]), 0);
    assert_eq!(set_brightness(-1), [1, -1]);
    assert_eq!(adjust_brightness(&[97, 1], 5), [1, 100]);
    assert_eq!(adjust_brightness(&[1], -2), [1, 0]);
    assert_eq!(adjust_brightness(&[], 3), [1, 3]);
    let input = OledBrightness {
        oled: true,
        save_dimming: true,
        power: PowerLine::Unknown,
        brightness: Some(55),
        brightness_battery: None,
    };
    assert_eq!(input.get(), 100);
    assert_eq!(
        input.set(None, -3),
        Some(DimmingChange {
            key: "brightness_battery",
            brightness: 97,
            restart_timer_ms: 200
        })
    );
    let online = OledBrightness {
        power: PowerLine::Online,
        ..input
    };
    assert_eq!(
        online.init(),
        Some(DimmingChange {
            key: "brightness",
            brightness: 55,
            restart_timer_ms: 200
        })
    );
    assert_eq!(
        OledBrightness {
            brightness_battery: Some(-1),
            ..input
        }
        .init(),
        None
    );
    assert_eq!(
        OledBrightness {
            save_dimming: false,
            ..input
        }
        .init(),
        None
    );
    assert_eq!(
        OledBrightness {
            oled: false,
            ..input
        }
        .set(Some(80), 0),
        None
    );
    assert_eq!(
        [
            dimming_level(0),
            dimming_level(1),
            dimming_level(99),
            dimming_level(100)
        ],
        [40, 40, 99, 100]
    );
    assert!(is_oled(&ModelIdentity::new("gu606", ""), false));
    assert!(is_oled(&ModelIdentity::new("unknown", ""), true));
    assert!(!is_oled(&ModelIdentity::new("GA401QM", ""), false));
}

fn visual_observation() -> VisualObservation {
    VisualObservation {
        force_visual: false,
        color: Ok(ColorStatus {
            hdr: false,
            acm: false,
        }),
        refresh_rate: Some(60),
        administrator: false,
        ereading_profile_exists: false,
    }
}

#[test]
fn visual_config_precedes_output_gates() {
    let model = ModelIdentity::new("GA401", "");
    let opts = VisualOptions {
        mode: 18,
        white_balance: 85,
        ..VisualOptions::default()
    };
    assert_eq!(
        visual_config(opts),
        Some([("visual", 18), ("color_temp", 85)])
    );
    assert_eq!(visual_config(VisualOptions { init: true, ..opts }), None);
    assert_eq!(
        visual_config(VisualOptions {
            mode: 1,
            init: true,
            ..VisualOptions::default()
        }),
        None
    );
    assert_eq!(visual_config(VisualOptions { mode: -1, ..opts }), None);
    let observed = visual_observation();
    assert_eq!(
        set_visual(
            opts,
            VisualObservation {
                color: Ok(ColorStatus {
                    hdr: false,
                    acm: true
                }),
                ..observed
            },
            &model
        ),
        VisualSetting::Skipped
    );
    assert_eq!(
        set_visual(
            opts,
            VisualObservation {
                refresh_rate: None,
                ..observed
            },
            &model
        ),
        VisualSetting::Skipped
    );
    assert_eq!(
        set_visual(
            opts,
            VisualObservation {
                color: Err(ColorLookupError::TargetName),
                ..observed
            },
            &model
        ),
        VisualSetting::ColorLookupFailed(ColorLookupError::TargetName)
    );
    assert_eq!(
        set_visual(
            opts,
            VisualObservation {
                force_visual: true,
                color: Err(ColorLookupError::TargetName),
                refresh_rate: None,
                ..observed
            },
            &model
        ),
        VisualSetting::Apply {
            call: SplendidCall {
                command: 18,
                params: [Some(2), None, None]
            },
            ereading_needs_admin: false,
        }
    );
}

#[test]
fn visual_numeric_parameters_and_duo_precedence() {
    let model = ModelIdentity::new("Zenbook Duo UX840", "");
    for (mode, temp, actual, params, needs_admin) in [
        (1, 50, 1, [Some(0), None, None], false),
        (2, 33, 2, [Some(0), None, None], false),
        (6, 30, 6, [Some(0), Some(30), None], false),
        (17, 80, 17, [Some(0), Some(4), None], false),
        (7, 0, 7, [Some(0), Some(4), None], false),
        (7, 50, 7, [Some(0), Some(0), None], false),
        (7, 100, 7, [Some(0), Some(3), None], false),
        (212, 85, 210, [Some(0), Some(2), Some(85)], true),
        (777, 65, 777, [Some(0), Some(65), None], false),
    ] {
        let opts = VisualOptions {
            mode,
            white_balance: temp,
            ..VisualOptions::default()
        };
        assert_eq!(
            set_visual(opts, visual_observation(), &model),
            VisualSetting::Apply {
                call: SplendidCall {
                    command: actual,
                    params
                },
                ereading_needs_admin: needs_admin,
            }
        );
    }
    assert_eq!(
        set_visual(
            VisualOptions {
                mode: 7,
                white_balance: -2147483598,
                ..VisualOptions::default()
            },
            visual_observation(),
            &model
        ),
        VisualSetting::EyeCareOverflow
    );
    for (command, duo) in [
        (1, Some(101)),
        (2, Some(102)),
        (6, Some(106)),
        (7, Some(107)),
        (9, Some(109)),
        (19, Some(319)),
        (200, Some(201)),
        (210, Some(211)),
        (212, Some(213)),
        (11, Some(311)),
        (13, Some(313)),
        (17, Some(317)),
        (18, Some(318)),
        (21, Some(321)),
        (22, Some(322)),
        (23, Some(323)),
        (24, Some(324)),
        (25, Some(325)),
        (10, None),
        (777, None),
    ] {
        assert_eq!(duo_command(command, true), duo);
        assert_eq!(duo_command(command, false), None);
    }
    let call = SplendidCall {
        command: 210,
        params: [Some(0), Some(2), Some(85)],
    };
    let availability = SplendidAvailability {
        oled: true,
        amd: true,
        amd_oled_optimization: false,
        internal_display: true,
        external_display: true,
        splendid_available: true,
    };
    assert_eq!(
        splendid_calls(call, availability, &model),
        SplendidDispatch::Calls(vec![
            SplendidCall {
                command: 211,
                params: [Some(0), Some(2), Some(85)]
            },
            SplendidCall {
                command: 210,
                params: [Some(0), Some(2), Some(85)]
            },
        ])
    );
    assert_eq!(
        splendid_calls(
            call,
            SplendidAvailability {
                internal_display: false,
                ..availability
            },
            &model
        ),
        SplendidDispatch::InternalOffWithExternal
    );
    assert_eq!(
        splendid_calls(
            call,
            SplendidAvailability {
                amd_oled_optimization: true,
                ..availability
            },
            &model
        ),
        SplendidDispatch::OledPowerOptimization
    );
    assert_eq!(
        splendid_calls(
            call,
            SplendidAvailability {
                splendid_available: false,
                ..availability
            },
            &model
        ),
        SplendidDispatch::Unavailable
    );
    assert_eq!(
        SplendidCall {
            command: 1,
            params: [Some(0), None, None]
        }
        .argument_text()
        .as_bytes(),
        b"1 0  "
    );
    assert_eq!(
        SplendidCall {
            command: 10,
            params: [None; 3]
        }
        .argument_text()
        .as_bytes(),
        b"10   "
    );
}

#[test]
fn gamut_defaults_and_profile_mode_detection() {
    let vivo = ModelIdentity::new("Vivobook", "");
    let rog = ModelIdentity::new("GA401", "");
    assert_eq!(default_visual_mode(&vivo), 1);
    assert_eq!(default_visual_mode(&rog), 11);
    assert_eq!(visual_modes(&vivo)[4], (212, "E-Reading"));
    assert_eq!(visual_modes(&rog)[9], (18, "Disabled"));
    assert_eq!(
        gamut_modes(
            &rog,
            &[
                "foo_DCIP3.icm",
                "sRGB_DisplayP3.icm",
                "tail_sRGB.icm",
                "srgb.icm"
            ]
        ),
        [
            (50, "Gamut: Native"),
            (53, "Gamut: DCIP3"),
            (51, "Gamut: sRGB"),
            (54, "Gamut: DisplayP3"),
        ]
    );
    assert_eq!(gamut_modes(&vivo, &["srgb.icm"]), [(0, "Gamut: Native")]);
    assert!(gamut_modes(&vivo, &[]).is_empty());
    let default = set_gamut(Some(-1), false, &vivo).unwrap();
    assert_eq!(default.saved_gamut, 0);
    assert_eq!(default.call.argument_text().as_bytes(), b"200 0 0 ");
    assert_eq!(init_gamut(None, false, &rog), None);
    assert_eq!(init_gamut(Some(0), false, &rog), None);
    assert_eq!(init_gamut(Some(50), false, &vivo), None);
    assert_eq!(init_gamut(Some(51), true, &rog), None);
    assert_eq!(init_gamut(Some(51), false, &rog).unwrap().saved_gamut, 51);
    assert_eq!(reset_gamut(Some(51), &vivo), Some(0));
    assert_eq!(reset_gamut(Some(50), &rog), None);
    assert!(!visual_enabled(VisualRegistryStatus::MissingKey));
    assert!(visual_enabled(VisualRegistryStatus::MissingValue));
    assert!(!visual_enabled(VisualRegistryStatus::Value(0)));
}

#[test]
fn splendid_outcomes_fallback_retry_and_dimming() {
    let vivo = ModelIdentity::new("Vivobook", "");
    let rog = ModelIdentity::new("GA401", "");
    assert_eq!(
        classify_splendid_output("", &rog),
        SplendidResult::NeedsInit
    );
    assert_eq!(classify_splendid_output("", &vivo), SplendidResult::Done);
    assert_eq!(
        classify_splendid_output("return code: -1; file not exist", &rog),
        SplendidResult::NeedsInit
    );
    assert_eq!(
        classify_splendid_output("Visual is disabled; return code: -1", &rog),
        SplendidResult::Refused
    );
    assert_eq!(
        classify_splendid_output("Visual is disabled", &rog),
        SplendidResult::VisualDisabled
    );
    assert_eq!(SplendidResult::VisualDisabled.active_gv_status(), Some(1));
    let state = RetryState::default();
    let disabled = SplendidCall {
        command: 18,
        params: [Some(2), None, None],
    };
    let retry = setting_followup(
        SettingKind::Visual,
        disabled,
        SplendidResult::VisualDisabled,
        state,
        false,
        &rog,
    );
    assert_eq!(
        retry.calls,
        [
            SplendidCall {
                command: 10,
                params: [None; 3]
            },
            SplendidCall {
                command: 18,
                params: [Some(0), None, None]
            },
        ]
    );
    assert!(!retry.state.init_available);
    assert!(
        setting_followup(
            SettingKind::Visual,
            disabled,
            SplendidResult::NeedsInit,
            retry.state,
            true,
            &rog
        )
        .calls
        .is_empty()
    );
    let fallback = setting_followup(
        SettingKind::Visual,
        disabled,
        SplendidResult::Refused,
        state,
        true,
        &vivo,
    );
    assert_eq!(
        fallback.calls,
        [SplendidCall {
            command: 11,
            params: [Some(0), Some(50), None]
        }]
    );
    assert!(fallback.request_profile_install);
    assert!(!fallback.state.download_available);
    let gamut = SplendidCall {
        command: 200,
        params: [Some(0), Some(3), None],
    };
    let fallback = setting_followup(
        SettingKind::Gamut,
        gamut,
        SplendidResult::Refused,
        fallback.state,
        true,
        &vivo,
    );
    assert_eq!(
        fallback.calls,
        [SplendidCall {
            command: 200,
            params: [Some(0), Some(0), None]
        }]
    );
    assert!(!fallback.request_profile_install);
    let call = dimming_call(25, &vivo);
    assert_eq!(
        call,
        SplendidCall {
            command: 9,
            params: [Some(0), Some(55), None]
        }
    );
    assert_eq!(
        dimming_call(99, &rog),
        SplendidCall {
            command: 19,
            params: [Some(0), Some(99), None]
        }
    );
    let retry = dimming_followup(call, SplendidResult::Refused, state);
    assert_eq!(
        retry.calls,
        [
            SplendidCall {
                command: 10,
                params: [None; 3]
            },
            SplendidCall {
                command: 10,
                params: [Some(4), None, None]
            },
            SplendidCall {
                command: 9,
                params: [Some(0), Some(55), None]
            },
        ]
    );
    assert!(!retry.state.init_available);
    assert!(
        dimming_followup(call, SplendidResult::Done, state)
            .calls
            .is_empty()
    );
}
