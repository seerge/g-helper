//! app/Mode/PowerNative.cs. All GUIDs and values describe a proposal for the
//! supplied active scheme. There is no registry, Win32 or power-policy backend.

use crate::mode::Source;

pub const SILENT: &str = "961cc777-2547-4f9d-8174-7d86181b8a7a";
pub const BALANCED: &str = "00000000-0000-0000-0000-000000000000";
pub const TURBO: &str = "ded574b5-45a0-4f42-8737-46345c09c238";
pub const BALANCED_PLAN: &str = "381b4222-f694-41f0-9685-ff5bb260df2e";
pub const HIGH_PERFORMANCE: &str = "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c";

pub fn default_mode(base: i32) -> &'static str {
    match base {
        1 => TURBO,
        2 => SILENT,
        3 => HIGH_PERFORMANCE,
        _ => BALANCED,
    }
}

fn is_overlay(value: &str) -> bool {
    matches!(value, SILENT | BALANCED | TURBO)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaverState {
    Registry(i32),
    Missing { system_flag: u8 },
    Error,
}

impl SaverState {
    pub fn enabled(self) -> bool {
        match self {
            Self::Registry(value) => value == 1,
            Self::Missing { system_flag } => system_flag > 0,
            Self::Error => false,
        }
    }
}

pub fn energy_saver_request(enabled: bool) -> (u64, [u8; 4]) {
    (
        0x41c6_013d_a3bc_3075,
        if enabled { 1_i32 } else { 2_i32 }.to_le_bytes(),
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Schemes<'a> {
    pub active: &'a str,
    /// None means the effective overlay query failed.
    pub overlay: Option<&'a str>,
    pub configured: Option<&'a str>,
    pub usb_c: Option<&'a str>,
    pub source: Source,
    pub saver: SaverState,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SchemeStep<'a> {
    /// Untrusted config string. As in new Guid(scheme), parsing must succeed
    /// before considering any later overlay step.
    SelectPlan(&'a str),
    SelectOverlay(&'a str),
}

impl<'a> Schemes<'a> {
    pub fn current(&self) -> Option<&'a str> {
        if self.active == HIGH_PERFORMANCE {
            Some(HIGH_PERFORMANCE)
        } else {
            self.overlay
        }
    }

    pub fn select(&self, requested: &'a str) -> Vec<SchemeStep<'a>> {
        let plan = if requested == HIGH_PERFORMANCE {
            HIGH_PERFORMANCE
        } else if self.source == Source::UsbC {
            self.usb_c.or(self.configured).unwrap_or(BALANCED_PLAN)
        } else {
            self.configured.unwrap_or(BALANCED_PLAN)
        };
        let mut steps = Vec::new();
        if plan != self.active && !is_overlay(plan) {
            steps.push(SchemeStep::SelectPlan(plan));
        }
        if is_overlay(requested) && !self.saver.enabled() && self.overlay != Some(requested) {
            steps.push(SchemeStep::SelectOverlay(requested));
        }
        steps
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Setting {
    Boost,
    Aspm,
    Standby,
    Lid,
    Hibernate,
}

impl Setting {
    /// (subgroup GUID, setting GUID) for the active power scheme.
    pub fn ids(self) -> (&'static str, &'static str) {
        match self {
            Self::Boost => (
                "54533251-82be-4824-96c1-47b60b740d00",
                "be337238-0d82-4146-a960-4f3749d470c7",
            ),
            Self::Aspm => (
                "501a4d13-42af-4429-9fd1-a8218c268e20",
                "ee12f906-d277-404b-b6da-e5fa1a576df5",
            ),
            Self::Standby => (
                "fea3413e-7e05-4911-9a71-700331f1c294",
                "f15576e8-98b7-4186-b944-eafa664402d9",
            ),
            Self::Lid => (
                "4f971e89-eebd-4455-a8de-9e59040e7347",
                "5CA83367-6E45-459F-A27B-476B1D01C936",
            ),
            Self::Hibernate => (
                "238c9fa8-0aad-41ed-83f4-97be242c8f20",
                "9d7815a6-7ee4-497e-8888-515a05f02364",
            ),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IndexStep {
    Ac(Setting, i32),
    Dc(Setting, i32),
    Reactivate,
}

use IndexStep::*;

pub fn boost(current_ac: i32, value: i32) -> Vec<IndexStep> {
    if current_ac == value {
        return vec![];
    }
    vec![
        Ac(Setting::Boost, value),
        Reactivate,
        Dc(Setting::Boost, value),
        Reactivate,
    ]
}

pub fn aspm(active: &str, balanced_only: bool, current_ac: i32, value: i32) -> Vec<IndexStep> {
    if (balanced_only && active != BALANCED_PLAN) || current_ac == value {
        return vec![];
    }
    vec![Ac(Setting::Aspm, value), Reactivate]
}

pub fn standby_key(active: &str) -> String {
    format!(
        r"SYSTEM\CurrentControlSet\Control\Power\User\PowerSchemes\{active}\{}",
        Setting::Standby.ids().1
    )
}

pub fn standby(current: Option<(i32, i32)>, ac: i32, dc: i32) -> Vec<IndexStep> {
    if current == Some((ac, dc)) {
        return vec![];
    }
    vec![
        Ac(Setting::Standby, ac),
        Dc(Setting::Standby, dc),
        Reactivate,
    ]
}

pub fn lid_action(action: i32, ac_only: bool) -> Vec<IndexStep> {
    let mut steps = vec![Ac(Setting::Lid, action), Reactivate];
    if !ac_only {
        steps.extend([Dc(Setting::Lid, action), Reactivate]);
    }
    steps
}

pub fn hibernate_minutes(dc_seconds: i32) -> i32 {
    dc_seconds / 60
}

pub fn hibernate(minutes: i32) -> [IndexStep; 2] {
    [Dc(Setting::Hibernate, minutes.wrapping_mul(60)), Reactivate]
}

#[cfg(test)]
mod tests {
    use super::*;

    const STATE: Schemes<'static> = Schemes {
        active: HIGH_PERFORMANCE,
        overlay: None,
        configured: None,
        usb_c: None,
        source: Source::Barrel,
        saver: SaverState::Error,
    };

    #[test]
    fn plan_precedes_overlay_and_high_performance_short_circuits() {
        use SchemeStep::*;
        assert_eq!(STATE.current(), Some(HIGH_PERFORMANCE));
        assert_eq!(
            STATE.select(default_mode(0)),
            [SelectPlan(BALANCED_PLAN), SelectOverlay(BALANCED)]
        );
        assert!(STATE.select(default_mode(3)).is_empty());
        let usb = Schemes {
            active: BALANCED_PLAN,
            source: Source::UsbC,
            usb_c: Some(HIGH_PERFORMANCE),
            overlay: Some(TURBO),
            ..STATE
        };
        assert_eq!(usb.select(TURBO), [SelectPlan(HIGH_PERFORMANCE)]);
        assert_eq!(
            usb.select(SILENT),
            [SelectPlan(HIGH_PERFORMANCE), SelectOverlay(SILENT)]
        );
        assert_eq!(usb.select("unknown"), [SelectPlan(HIGH_PERFORMANCE)]);
        let saved_overlay = Schemes {
            configured: Some(SILENT),
            ..STATE
        };
        assert_eq!(saved_overlay.select(TURBO), [SelectOverlay(TURBO)]);
    }

    #[test]
    fn saver_registry_fallback_suppresses_overlay_only() {
        for saver in [
            SaverState::Registry(1),
            SaverState::Missing { system_flag: 2 },
        ] {
            assert_eq!(
                Schemes { saver, ..STATE }.select(TURBO),
                [SchemeStep::SelectPlan(BALANCED_PLAN)]
            );
        }
        assert!(!SaverState::Registry(2).enabled());
        assert!(!SaverState::Missing { system_flag: 0 }.enabled());
        assert_eq!(
            energy_saver_request(true),
            (0x41c6013da3bc3075, [1, 0, 0, 0])
        );
        assert_eq!(energy_saver_request(false).1, [2, 0, 0, 0]);
    }

    #[test]
    fn power_indices_preserve_distinct_reactivation_rules() {
        use Setting::*;
        assert!(boost(3, 3).is_empty());
        assert_eq!(
            boost(2, 0),
            [Ac(Boost, 0), Reactivate, Dc(Boost, 0), Reactivate]
        );
        assert!(aspm(HIGH_PERFORMANCE, true, 1, 0).is_empty());
        assert_eq!(aspm(BALANCED_PLAN, true, 1, 0), [Ac(Aspm, 0), Reactivate]);
        assert_eq!(
            standby(Some((1, 1)), 1, 0),
            [Ac(Standby, 1), Dc(Standby, 0), Reactivate]
        );
        assert!(standby(Some((0, 0)), 0, 0).is_empty());
        assert_eq!(standby(None, 0, 0).len(), 3);
        assert!(standby_key("abc").ends_with(r"\abc\f15576e8-98b7-4186-b944-eafa664402d9"));
        assert_eq!(lid_action(3, true), [Ac(Lid, 3), Reactivate]);
        assert_eq!(
            lid_action(0, false),
            [Ac(Lid, 0), Reactivate, Dc(Lid, 0), Reactivate]
        );
        assert_eq!(hibernate_minutes(179), 2);
        assert_eq!(hibernate(3), [Dc(Hibernate, 180), Reactivate]);
    }
}
