//! `Extra.cs` 中可以脱离 WinForms、配置存储和实际设备调用的纯选择逻辑。

use asus_acpi::{AcpiWriteRequest, apu_memory_request, cores_request, vram_memory_request};

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AcpiApplyStep {
    Request(AcpiWriteRequest),
    /// `AppConfig.Set(key, value)`：VRAM 路径在请求后保存所选值，
    /// 供 `InitVramMem` 在固件读回 0 时回退。
    SaveConfig {
        key: &'static str,
        value: i32,
    },
    RebootAfterSeconds(u8),
}

pub fn acpi_apu_apply_plan(
    memory_index: usize,
    vram_options: &[i32],
) -> Option<Vec<AcpiApplyStep>> {
    if vram_options.is_empty() {
        return Some(vec![
            AcpiApplyStep::Request(apu_memory_request(memory_index)?),
            AcpiApplyStep::RebootAfterSeconds(1),
        ]);
    }
    let value = *vram_options.get(memory_index)?;
    Some(vec![
        AcpiApplyStep::Request(vram_memory_request(value)),
        AcpiApplyStep::SaveConfig {
            key: "vram_mem",
            value,
        },
        AcpiApplyStep::RebootAfterSeconds(1),
    ])
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VramMenu {
    pub labels: Vec<String>,
    pub selected_index: usize,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum VramMenuSource {
    Acpi {
        options: Vec<i32>,
        unit_mb: i32,
        current: i32,
        saved: i32,
    },
    Intel {
        sizes_gb: Vec<i32>,
        selected_index: usize,
    },
}

fn vram_gib_label(value_mb: i32) -> String {
    let value = f64::from(value_mb) / 1024.0;
    let mut label = format!("{value:.1}");
    if label.ends_with(".0") {
        label.truncate(label.len() - 2);
    }
    format!("{label}G")
}

/// Preserve `InitVramMem`'s source priority, labels and selection fallback.
/// The caller supplies the already-observed ACPI, Intel or Ally values.
pub fn vram_menu(source: VramMenuSource) -> Option<VramMenu> {
    match source {
        VramMenuSource::Acpi {
            options,
            unit_mb,
            current,
            saved,
        } if !options.is_empty() => {
            let current = if current != 0 { current } else { saved };
            let labels = options
                .iter()
                .map(|option| {
                    if *option == 0 {
                        String::from("Auto")
                    } else {
                        vram_gib_label(option.saturating_mul(unit_mb))
                    }
                })
                .collect();
            let selected_index = options
                .iter()
                .position(|option| *option == current)
                .unwrap_or(0);
            Some(VramMenu {
                labels,
                selected_index,
            })
        }
        VramMenuSource::Intel {
            sizes_gb,
            selected_index,
        } => {
            let mut labels = Vec::with_capacity(sizes_gb.len() + 1);
            labels.push(String::from("Auto"));
            labels.extend(sizes_gb.into_iter().map(|size| format!("{size}G")));
            Some(VramMenu {
                labels,
                selected_index,
            })
        }
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CoreLimits {
    pub e_min: i32,
    pub p_min: i32,
    pub e_max: i32,
    pub p_max: i32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CoreObservation {
    pub current_e: i32,
    pub current_p: i32,
    pub max_e: i32,
    pub max_p: i32,
    pub observed_min_e: i32,
    pub observed_min_p: i32,
    pub default_min_e: i32,
    pub default_min_p: i32,
    pub force_eight_e_cores: bool,
}

/// Normalizes the ACPI core bounds used by `InitCores` before the UI builds
/// its two selection lists. The current core counts are returned separately
/// so the caller can clamp the selected indices to the normalized ranges.
pub fn normalize_core_limits(observation: CoreObservation) -> Option<(CoreLimits, (i32, i32))> {
    let CoreObservation {
        current_e,
        current_p,
        mut max_e,
        mut max_p,
        observed_min_e,
        observed_min_p,
        default_min_e,
        default_min_p,
        force_eight_e_cores,
    } = observation;
    if [current_e, current_p, max_e, max_p]
        .into_iter()
        .any(|value| value < 0)
    {
        return None;
    }
    if max_e == 0 {
        max_e = 8;
    }
    if max_p == 0 {
        max_p = 6;
    }
    if force_eight_e_cores {
        max_e = max_e.max(8);
    }
    max_e = max_e.max(4);
    let min_e = if observed_min_p >= 1 {
        observed_min_e.min(max_e)
    } else {
        default_min_e
    };
    let min_p = if observed_min_p >= 1 {
        observed_min_p.min(max_p)
    } else {
        default_min_p
    };
    Some((
        CoreLimits {
            e_min: min_e,
            p_min: min_p,
            e_max: max_e,
            p_max: max_p,
        },
        (current_e, current_p),
    ))
}

pub fn core_selection(limits: CoreLimits, e_index: usize, p_index: usize) -> Option<(i32, i32)> {
    let e_index = i32::try_from(e_index).ok()?;
    let p_index = i32::try_from(p_index).ok()?;
    let e_cores = limits.e_min.checked_add(e_index)?;
    let p_cores = limits.p_min.checked_add(p_index)?;
    (e_cores <= limits.e_max && p_cores <= limits.p_max).then_some((e_cores, p_cores))
}

pub fn core_apply_plan(
    limits: CoreLimits,
    e_index: usize,
    p_index: usize,
) -> Option<Vec<AcpiApplyStep>> {
    let (e_cores, p_cores) = core_selection(limits, e_index, p_index)?;
    Some(vec![
        AcpiApplyStep::Request(cores_request(e_cores, p_cores)?),
        AcpiApplyStep::RebootAfterSeconds(1),
    ])
}

/// `Extra` 构造时的开机音效复选框：读数小于 0 时隐藏；读数小于 0 或超过
/// `u16::MAX` 时改用配置 `boot_sound`（缺失为 0）；值为 1 才勾选。
/// 返回 (visible, checked)。
pub fn boot_sound_checkbox(read: i32, saved: Option<i32>) -> (bool, bool) {
    let value = if read < 0 || read > i32::from(u16::MAX) {
        saved.unwrap_or(0)
    } else {
        read
    };
    (read >= 0, value == 1)
}

/// `Extra` 构造时的状态灯复选框：读数小于 0 时隐藏，大于 0 时勾选。
pub fn status_led_checkbox(read: i32) -> (bool, bool) {
    (read >= 0, read > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn acpi_apu_apply_plan_selects_index_or_vram_request_and_reboot_stage() {
        let index_plan = acpi_apu_apply_plan(2, &[]).unwrap();
        assert!(matches!(index_plan[0], AcpiApplyStep::Request(_)));
        assert_eq!(index_plan[1], AcpiApplyStep::RebootAfterSeconds(1));
        let AcpiApplyStep::Request(request) = &index_plan[0] else {
            panic!("expected ACPI request")
        };
        assert_eq!(request.args[0..4], [0xc1, 0x00, 0x06, 0x00]);
        assert_eq!(request.args[4..], [3, 1, 0, 0]);

        let vram_plan = acpi_apu_apply_plan(1, &[10, 20]).unwrap();
        let AcpiApplyStep::Request(request) = &vram_plan[0] else {
            panic!("expected VRAM request")
        };
        assert_eq!(request.args[0..4], [0xc4, 0x00, 0x06, 0x00]);
        assert_eq!(request.args[4..], [20, 0, 0, 0]);
        assert_eq!(
            vram_plan[1..],
            [
                AcpiApplyStep::SaveConfig {
                    key: "vram_mem",
                    value: 20
                },
                AcpiApplyStep::RebootAfterSeconds(1),
            ]
        );
        assert_eq!(index_plan.len(), 2);
        assert_eq!(acpi_apu_apply_plan(2, &[10, 20]), None);
    }

    #[test]
    fn vram_menu_keeps_source_priority_labels_and_selection_fallback() {
        let acpi = vram_menu(VramMenuSource::Acpi {
            options: vec![0, 8, 12],
            unit_mb: 256,
            current: 0,
            saved: 12,
        })
        .unwrap();
        assert_eq!(acpi.labels, ["Auto", "2G", "3G"]);
        assert_eq!(acpi.selected_index, 2);

        let missing = vram_menu(VramMenuSource::Acpi {
            options: vec![0, 8],
            unit_mb: 256,
            current: 16,
            saved: 0,
        })
        .unwrap();
        assert_eq!(missing.selected_index, 0);

        let intel = vram_menu(VramMenuSource::Intel {
            sizes_gb: vec![4, 8],
            selected_index: 1,
        })
        .unwrap();
        assert_eq!(intel.labels, ["Auto", "4G", "8G"]);
        assert_eq!(intel.selected_index, 1);
    }

    #[test]
    fn core_selection_adds_offsets_and_rejects_over_maximum() {
        let limits = CoreLimits {
            e_min: 2,
            p_min: 4,
            e_max: 6,
            p_max: 8,
        };
        assert_eq!(core_selection(limits, 1, 2), Some((3, 6)));
        assert_eq!(core_selection(limits, 5, 2), None);
    }

    #[test]
    fn core_limit_normalization_keeps_defaults_and_eight_core_override() {
        let (limits, current) = normalize_core_limits(CoreObservation {
            current_e: 4,
            current_p: 6,
            max_e: 0,
            max_p: 0,
            observed_min_e: 1,
            observed_min_p: 0,
            default_min_e: 2,
            default_min_p: 4,
            force_eight_e_cores: true,
        })
        .unwrap();
        assert_eq!(
            limits,
            CoreLimits {
                e_min: 2,
                p_min: 4,
                e_max: 8,
                p_max: 6
            }
        );
        assert_eq!(current, (4, 6));
        let fallback = normalize_core_limits(CoreObservation {
            observed_min_e: -1,
            observed_min_p: -1,
            ..CoreObservation {
                current_e: 4,
                current_p: 6,
                max_e: 8,
                max_p: 6,
                observed_min_e: 1,
                observed_min_p: 1,
                default_min_e: 2,
                default_min_p: 4,
                force_eight_e_cores: false,
            }
        })
        .unwrap();
        assert_eq!(fallback.0.e_min, 2);
        assert_eq!(fallback.0.p_min, 4);
        assert!(
            normalize_core_limits(CoreObservation {
                current_e: -1,
                current_p: 6,
                max_e: 8,
                max_p: 6,
                observed_min_e: 1,
                observed_min_p: 1,
                default_min_e: 2,
                default_min_p: 4,
                force_eight_e_cores: false,
            })
            .is_none()
        );
    }

    #[test]
    fn core_apply_plan_encodes_request_before_reboot_stage() {
        let limits = CoreLimits {
            e_min: 2,
            p_min: 4,
            e_max: 6,
            p_max: 8,
        };
        let plan = core_apply_plan(limits, 1, 2).unwrap();
        let AcpiApplyStep::Request(request) = &plan[0] else {
            panic!("expected core request")
        };
        assert_eq!(request.args[0..4], [0xd2, 0x00, 0x12, 0x00]);
        assert_eq!(request.args[4..], [6, 3, 0, 0]);
        assert_eq!(plan[1], AcpiApplyStep::RebootAfterSeconds(1));
        assert!(core_apply_plan(limits, 5, 2).is_none());
    }

    #[test]
    fn startup_checkboxes_fall_back_to_saved_boot_sound() {
        assert_eq!(boot_sound_checkbox(1, Some(0)), (true, true));
        assert_eq!(boot_sound_checkbox(0, Some(1)), (true, false));
        assert_eq!(boot_sound_checkbox(-1, Some(1)), (false, true));
        assert_eq!(boot_sound_checkbox(-1, None), (false, false));
        assert_eq!(boot_sound_checkbox(65_536, Some(1)), (true, true));
        assert_eq!(boot_sound_checkbox(65_535, Some(1)), (true, false));
        assert_eq!(status_led_checkbox(-1), (false, false));
        assert_eq!(status_led_checkbox(0), (true, false));
        assert_eq!(status_led_checkbox(2), (true, true));
    }
}
