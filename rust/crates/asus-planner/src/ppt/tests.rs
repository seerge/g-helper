use super::*;

fn model(name: &str) -> ModelIdentity {
    ModelIdentity::new(name, "")
}

fn set(device: DeviceId, value: i32) -> PptStep {
    PptStep::Set { device, value }
}

#[test]
fn limits_follow_constructor_branch_order() {
    assert_eq!(ppt_limits(&model("GA401QM_GA401QM")), DEFAULT_PPT_LIMITS);
    let g14 = ppt_limits(&model("ROG Zephyrus G14 GA402RJ_GA402RJ"));
    assert_eq!((g14.max_total, g14.default_total), (150, 125));
    let ally = ppt_limits(&model("ROG Ally RC71L_RC71L"));
    assert_eq!((ally.max_total, ally.default_total), (50, 30));
    let hx = ppt_limits(&model("G814JI"));
    assert_eq!(
        (hx.max_total, hx.max_cross_load, hx.max_cpu_temp),
        (175, 125, 103)
    );
    // GU605 同时命中 DynamicBoost20 和 DynamicBoost15（GU605CP），后者在源码中更晚执行。
    assert_eq!(ppt_limits(&model("GU605MI")).max_gpu_boost, 20);
    assert_eq!(ppt_limits(&model("GU605CP")).max_gpu_boost, 15);
    assert_eq!(ppt_limits(&model("GZ301ZE")).max_gpu_boost, 5);
    // GA605 是 CPU light，max_total 被改成 90。
    assert_eq!(ppt_limits(&model("GA605WV")).max_total, 90);
    // GZ302E 先命中 CPU light 的 GZ302，再被 Z1325 的 93 覆盖。
    assert_eq!(ppt_limits(&model("GZ302EA")).max_total, 93);
    let ai_max = ppt_limits(&model("FA401EA"));
    assert_eq!((ai_max.max_total, ai_max.max_cpu), (115, 115));
    assert_eq!(ppt_limits(&model("H7607FV")).max_total, 95);
    assert_eq!(ppt_limits(&model("G533QY_13QY")).max_total, 250);
    assert_eq!(ppt_limits(&model("ROG Flow X13 GV301")).max_total, 75);
}

#[test]
fn cpu_light_short_model_match_is_case_sensitive() {
    assert!(is_cpu_light(&model("FA507XV_FA507XV")));
    assert!(!is_cpu_light(&model("fa507xv_FA507")));
    assert!(is_cpu_light(&model("fa507nv")));
}

fn ctx(all_amd: bool, is_amd: bool, is_admin: bool, launch_as_admin: bool) -> CpuPowerContext {
    CpuPowerContext {
        all_amd,
        is_amd,
        is_admin,
        launch_as_admin,
    }
}

const CONFIG: CpuPowerConfig = CpuPowerConfig {
    limit_total: 60,
    limit_cpu: 40,
    limit_slow: -1,
    limit_fast: 70,
};

#[test]
fn set_power_uses_spl_sppt_and_fast_on_amd() {
    let plan = plan_set_power(
        CONFIG,
        ctx(false, true, false, false),
        DEFAULT_PPT_LIMITS,
        None,
        |_| true,
    );
    assert_eq!(
        plan.steps,
        vec![
            set(DeviceId::PPT_APU_SUSTAINED, 60),
            set(DeviceId::PPT_APU_SLOW, 60),
            set(DeviceId::PPT_APU_FAST, 70),
        ]
    );
    assert_eq!(plan.custom_power, 60);
}

#[test]
fn set_power_all_amd_forces_slow_to_total_and_writes_cpu_limit() {
    let config = CpuPowerConfig {
        limit_slow: 80,
        ..CONFIG
    };
    let plan = plan_set_power(
        config,
        ctx(true, true, false, false),
        DEFAULT_PPT_LIMITS,
        None,
        |_| true,
    );
    assert_eq!(
        plan.steps,
        vec![
            set(DeviceId::PPT_APU_SUSTAINED, 60),
            set(DeviceId::PPT_APU_SLOW, 60),
            set(DeviceId::PPT_CPU, 40),
        ]
    );
    assert_eq!(plan.custom_power, 40);
}

#[test]
fn set_power_without_a0_routes_amd_to_smu_or_elevation() {
    let unsupported = |device: DeviceId| device != DeviceId::PPT_APU_SLOW;
    let ryzen = ryzen_power_step(60, None, Some(70), DEFAULT_PPT_LIMITS);
    assert_eq!(
        ryzen,
        Some(PptStep::RyzenAllLimits {
            total: 60,
            fast: 70,
            slow: 60
        })
    );
    let admin = plan_set_power(
        CONFIG,
        ctx(false, true, true, false),
        DEFAULT_PPT_LIMITS,
        ryzen,
        unsupported,
    );
    assert_eq!(
        admin.steps,
        vec![ryzen.unwrap(), set(DeviceId::PPT_APU_FAST, 70)]
    );
    assert_eq!(admin.custom_power, 0);

    let elevate = plan_set_power(
        CONFIG,
        ctx(false, true, false, true),
        DEFAULT_PPT_LIMITS,
        ryzen,
        unsupported,
    );
    assert_eq!(elevate.steps, vec![PptStep::RunAsAdmin("cpu")]);

    // 非管理员且不提权时，跳过 SMU 但仍写 C1。
    let neither = plan_set_power(
        CONFIG,
        ctx(false, true, false, false),
        DEFAULT_PPT_LIMITS,
        ryzen,
        unsupported,
    );
    assert_eq!(neither.steps, vec![set(DeviceId::PPT_APU_FAST, 70)]);

    // Intel 没有 A0 时什么都不写。
    let intel = plan_set_power(
        CONFIG,
        ctx(false, false, true, true),
        DEFAULT_PPT_LIMITS,
        ryzen,
        unsupported,
    );
    assert!(intel.steps.is_empty());
}

#[test]
fn set_power_rejects_any_out_of_range_limit() {
    let cases = [
        CpuPowerConfig {
            limit_total: 4,
            ..CONFIG
        },
        CpuPowerConfig {
            limit_total: 151,
            ..CONFIG
        },
        CpuPowerConfig {
            limit_cpu: 101,
            ..CONFIG
        },
        CpuPowerConfig {
            limit_fast: -1,
            ..CONFIG
        },
        CpuPowerConfig {
            limit_slow: 151,
            ..CONFIG
        },
    ];
    for config in cases {
        let plan = plan_set_power(
            config,
            ctx(false, true, true, true),
            DEFAULT_PPT_LIMITS,
            None,
            |_| true,
        );
        assert!(plan.steps.is_empty(), "{config:?}");
        assert_eq!(plan.custom_power, 0);
    }
    assert_eq!(ryzen_power_step(151, None, None, DEFAULT_PPT_LIMITS), None);
    assert_eq!(
        ryzen_power_step(30, Some(25), None, DEFAULT_PPT_LIMITS),
        Some(PptStep::RyzenAllLimits {
            total: 30,
            fast: 25,
            slow: 25
        })
    );
}

#[test]
fn smu_limits_default_and_reject_like_set_power() {
    let limits = DEFAULT_PPT_LIMITS;
    let config = |total, slow, fast| CpuPowerConfig {
        limit_total: total,
        limit_cpu: limits.default_cpu,
        limit_slow: slow,
        limit_fast: fast,
    };
    let write = |config| smu_power_limits(config, false, limits);
    // 次序是 STAPM、fast、slow；slow 默认等于 total，fast 默认等于 slow。
    assert_eq!(write(config(30, 40, 60)), Some([30, 60, 40]));
    assert_eq!(write(config(30, 40, -1)), Some([30, 40, 40]));
    assert_eq!(write(config(30, -1, -1)), Some([30, 30, 30]));
    for refused in [(151, 40, 40), (4, 40, 40), (30, 151, 60), (30, 40, 151)] {
        assert_eq!(write(config(refused.0, refused.1, refused.2)), None);
    }
    let cpu = CpuPowerConfig {
        limit_cpu: 101,
        ..config(30, 30, 30)
    };
    assert_eq!(smu_power_limits(cpu, true, limits), None);
}

#[test]
fn the_hidden_fast_slider_is_only_pushed_up() {
    assert_eq!(pushed_fast(None, 80, 30, 40), 80);
    assert_eq!(pushed_fast(Some(40), 80, 30, 35), 40);
    assert_eq!(pushed_fast(Some(40), 80, 30, 55), 55);
}
