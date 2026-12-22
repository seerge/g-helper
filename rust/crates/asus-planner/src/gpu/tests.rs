use super::*;

const ECO: Flags = Flags { eco: 1, mux: 1 };
const STANDARD: Flags = Flags { eco: 0, mux: 1 };
const ULTIMATE: Flags = Flags { eco: 0, mux: 0 };

#[test]
fn init_preserves_unknowns_and_half_state_guards() {
    let model = ModelIdentity::new("FA506", "");
    assert!(init(&model, true, ECO, true, None, 0).is_none());
    assert!(init(&ModelIdentity::new("GZ302", ""), false, ECO, true, None, 0).is_none());
    let unknown = Flags { eco: -1, mux: -1 };
    let unsupported = init(&model, false, unknown, false, Some(false), 10).unwrap();
    assert_eq!(unsupported.mode, Mode::Standard);
    assert_eq!(unsupported.gpu_exists, Some(false));
    assert_eq!(
        init(&model, false, unknown, false, None, 0)
            .unwrap()
            .gpu_exists,
        Some(true)
    );
    let half = init(&model, false, Flags { eco: 1, mux: 0 }, true, None, -1).unwrap();
    assert_eq!(half.mode, Mode::Ultimate);
    assert_eq!(half.eco_boot_fix.unwrap().args, [32, 0, 9, 0, 1, 0, 0, 0]);
    assert_eq!(
        init(&model, false, ECO, false, None, -1)
            .unwrap()
            .eco_boot_fix,
        None
    );
    assert_eq!(used(10, None, 10), Some(false));
    assert_eq!(used(11, None, 10), None);
    assert_eq!(used(11, Some(10), 10), Some(false));
    assert_eq!(used(11, Some(12), 10), Some(true));
}

#[test]
fn recreate_gpu_controller_preserves_probe_and_disposal_order() {
    use GpuControllerKind::*;
    use GpuControllerStep::*;

    assert_eq!(
        recreate_gpu_controller_plan(false, true, false, None),
        [DisposeCurrent, Probe(Nvidia), Activate(Nvidia)]
    );
    assert_eq!(
        recreate_gpu_controller_plan(false, false, true, Some("AMD Radeon 6850M")),
        [
            DisposeCurrent,
            Probe(Nvidia),
            DisposeCandidate(Nvidia),
            Probe(Amd),
            Activate(Amd),
            SetXgmSpecial,
        ]
    );
    assert_eq!(
        recreate_gpu_controller_plan(false, false, false, None),
        [
            DisposeCurrent,
            Probe(Nvidia),
            DisposeCandidate(Nvidia),
            Probe(Amd),
            DisposeCandidate(Amd),
            ClearController,
        ]
    );
}

#[test]
fn recreate_gpu_controller_respects_no_gpu_before_disposal() {
    assert!(recreate_gpu_controller_plan(true, true, true, None).is_empty());
    assert!(
        !recreate_gpu_controller_plan(false, false, true, Some("Radeon"))
            .contains(&GpuControllerStep::SetXgmSpecial)
    );
}

#[test]
fn automatic_power_sources_force_and_confirmation_precedence() {
    let model = ModelIdentity::new("GA503R", "");
    let mut o = AutoOptions {
        automatic: true,
        delay_ms: 1000,
        ..Default::default()
    };
    assert_eq!(
        auto(&model, ECO, Source::UsbC, o),
        Auto::EcoFlag {
            value: 0,
            delay_ms: 1000
        }
    );
    o.optimized_usbc = true;
    assert_eq!(auto(&model, ECO, Source::UsbC, o), Auto::NoChange);
    o.external_display = true;
    assert_eq!(
        auto(&model, STANDARD, Source::UsbC, o),
        Auto::Confirm(Warning::ExternalDisplay)
    );
    o.gpu_in_use = true;
    assert_eq!(
        auto(&model, STANDARD, Source::Battery, o),
        Auto::Confirm(Warning::ActiveGpu)
    );
    o.confirmed = Some(false);
    assert_eq!(auto(&model, STANDARD, Source::Battery, o), Auto::NoChange);
    o.confirmed = Some(true);
    assert!(auto(&model, STANDARD, Source::Battery, o).switched());
    o.xg_connected = true;
    assert_eq!(auto(&model, STANDARD, Source::Battery, o), Auto::NoChange);
    o.optimized = true;
    let ultimate = auto(&model, ULTIMATE, Source::Barrel, o);
    assert_eq!(ultimate, Auto::LeaveUltimate);
    assert!(!ultimate.switched());
    o.suspended = true;
    assert_eq!(auto(&model, ULTIMATE, Source::Barrel, o), Auto::NoChange);
    let mut force = AutoOptions {
        configured_mode: Some(Mode::Eco),
        external_display: true,
        delay_ms: -1,
        ..Default::default()
    };
    assert_eq!(
        auto(&model, STANDARD, Source::Barrel, force),
        Auto::EcoFlag {
            value: 1,
            delay_ms: 0
        }
    );
    force.force_setting = Some(0);
    assert_eq!(
        auto(&model, STANDARD, Source::Barrel, force),
        Auto::NoChange
    );
    force.force_setting = Some(1);
    assert_eq!(
        auto(&model, Flags { eco: -1, mux: 1 }, Source::Battery, force),
        Auto::NoChange
    );
}

#[test]
fn entering_ultimate_always_waits_for_a_fresh_eco_read() {
    use ChangeStep::*;
    let mut action = Change {
        current: Some(Mode::Eco),
        target: Mode::Ultimate,
        auto: 0,
        confirmed: None,
        eco_after_standard: None,
    };
    assert_eq!(
        change(false, ECO, action),
        [RememberAuto(0), ConfirmUltimate(true)]
    );
    action.confirmed = Some(false);
    assert_eq!(change(true, ECO, action), [RememberAuto(0)]);
    action.confirmed = Some(true);
    assert_eq!(
        change(true, Flags { eco: 1, mux: -1 }, action),
        [RememberAuto(0)]
    );
    let waiting = change(true, ECO, action);
    assert!(
        matches!(&waiting[..],[RememberAuto(0),Request(req),WaitMs(500),ReadEco(DeviceId::GPU_ECO_VIVO)] if req.args==[32,1,9,0,0,0,0,0])
    );
    action.eco_after_standard = Some(1);
    assert_eq!(change(true, ECO, action), waiting);
    // Even a previously clear Eco flag must be checked again.
    assert_eq!(
        change(false, STANDARD, action),
        [RememberAuto(0), WaitMs(500), ReadEco(DeviceId::GPU_ECO_ROG)]
    );
    action.eco_after_standard = Some(0);
    let yes = change(true, ECO, action);
    assert!(
        matches!(&yes[4..],[Request(r),RememberMode(Mode::Ultimate),RestartRequired] if r.args==[38,0,9,0,0,0,0,0])
    );
    action.current = Some(Mode::Ultimate);
    assert_eq!(change(false, ULTIMATE, action), [RememberAuto(0)]);
    action.target = Mode::Standard;
    assert!(
        matches!(&change(false,ULTIMATE,action)[..],[RememberAuto(0),Request(r),RememberMode(Mode::Standard),RestartRequired] if r.args==[22,0,9,0,1,0,0,0])
    );
    action.current = Some(Mode::Eco);
    assert_eq!(
        change(false, ECO, action),
        [RememberAuto(0), StartEco(0), RememberMode(Mode::Standard)]
    );
}

#[test]
fn eco_lifecycle_retries_services_and_reapply_are_conditional() {
    use EcoStep::*;
    assert!(capture_nv_boot(true, 1));
    assert!(!capture_nv_boot(false, 1));
    let opts = EcoOptions {
        nv_platform: true,
        mode_reapply: Some(0),
        ..Default::default()
    };
    assert!(
        matches!(&eco(true,0,opts)[..],[WaitForMode(5000),StopGpuApps,DisposeGpu,StopNvService,Request(r),WaitMs(500),RefreshMode,AutoScreen,SetGpuClocksWithoutElevation] if r.args[4]==1)
    );
    let unprivileged = eco(false, 1, opts);
    assert!(!unprivileged.contains(&RestartNvService));
    assert!(!unprivileged.contains(&ClearNvRestartPending));
    let admin = EcoOptions {
        administrator: true,
        nv_restart_pending: true,
        nv_delay_ms: Some(200),
        ..Default::default()
    };
    let standard = eco(false, 1, admin);
    assert_eq!(
        &standard[5..],
        &[
            WaitMs(200),
            RestartNvContainer,
            ClearNvRestartPending,
            RefreshMode,
            WaitMs(1000),
            Recreate {
                attempts: 3,
                delay_seconds: 2,
                only_if_missing: false
            },
            Recreate {
                attempts: 3,
                delay_seconds: 5,
                only_if_missing: true
            },
            CheckError,
            CheckStandardHalfState,
            WaitMs(1000),
            AutoPerformance
        ]
    );
    assert!(
        eco(
            false,
            1,
            EcoOptions {
                nv_platform: true,
                ..admin
            }
        )
        .contains(&RestartNvService)
    );
}

#[test]
fn force_fixes_require_the_exact_models_and_flags() {
    let model = ModelIdentity::new("GU605", "");
    let (req, delay) = standard_half_state(&model, Mode::Standard, false, None, None).unwrap();
    assert_eq!(req.args, [32, 0, 9, 0, 0, 0, 0, 0]);
    assert_eq!(delay, 5000);
    assert!(standard_half_state(&model, Mode::Standard, true, None, None).is_none());
    assert!(standard_half_state(&model, Mode::Standard, false, Some(0), None).is_none());
    assert!(shutdown_standard(&model, None, ECO).is_none());
    let fx = ModelIdentity::new("FX506HC", "");
    assert_eq!(shutdown_standard(&fx, None, ECO).unwrap().args[4], 0);
    assert!(shutdown_standard(&fx, None, ULTIMATE).is_none());
    assert!(shutdown_standard(&fx, Some(0), ECO).is_none());
    assert!(shutdown_standard(&fx, Some(1), STANDARD).is_none());
}
