//! Model and capability policy. This crate is pure logic and has no Windows API.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ModelIdentity {
    pub model: String,
    pub bios: String,
}

impl ModelIdentity {
    pub fn new(model: impl Into<String>, bios: impl Into<String>) -> Self {
        Self {
            model: model.into(),
            bios: bios.into(),
        }
    }

    /// Port of upstream `AppConfig.ContainsModel`, using ASCII case-insensitive
    /// matching for the model strings exposed by Windows firmware.
    pub fn contains_model(&self, needle: &str) -> bool {
        self.model
            .to_ascii_lowercase()
            .contains(&needle.to_ascii_lowercase())
    }

    /// Port of the source predicates used to select endpoint families and UI
    /// branches. These flags describe source coverage only; they do not grant
    /// hardware write permission.
    pub fn is_ally(&self) -> bool {
        self.contains_model("RC7")
    }

    pub fn is_tuf(&self) -> bool {
        self.contains_model("TUF")
            || self.contains_model("TX Gaming")
            || self.contains_model("TX Air")
    }

    pub fn is_vivo_zen_pro(&self) -> bool {
        self.contains_model("Vivobook")
            || self.contains_model("Zenbook")
            || self.contains_model("ProArt")
            || self.contains_model("EXPERTBOOK")
            || self.contains_model(" V16")
            || self.contains_model("ASUSLaptop")
    }

    pub fn is_duo(&self) -> bool {
        self.contains_model("Duo")
            || self.contains_model("GX550")
            || self.contains_model("GX551")
            || self.contains_model("GX650")
            || self.contains_model("UX840")
            || self.contains_model("UX482")
    }

    pub fn is_g14_amd(&self) -> bool {
        self.contains_model("GA402R")
    }

    pub fn is_amd_igpu(&self) -> bool {
        self.contains_model("GV301RA")
            || self.contains_model("GV302XA")
            || self.contains_model("GZ302")
            || self.is_only_ai_max()
            || self.is_ally()
    }

    /// Port of upstream `AppConfig.IsASUS`.
    pub fn is_asus(&self) -> bool {
        ["ROG", "TUF", "Vivobook", "Zenbook"]
            .iter()
            .any(|name| self.contains_model(name))
    }

    pub fn is_only_ai_max(&self) -> bool {
        self.contains_model("FA401EA") || self.contains_model("HN7306EA")
    }

    pub fn no_aura(&self) -> bool {
        (self.contains_model("GA401I") && !self.contains_model("GA401IHR"))
            || self.contains_model("GA502IU")
            || self.contains_model("HN7306")
            || self.contains_model("H760")
            || self.contains_model("H740")
            || self.contains_model("M6500X")
    }

    fn contains_any(&self, needles: &[&str]) -> bool {
        needles.iter().any(|needle| self.contains_model(needle))
    }

    /// `IsWhite`：键盘只有白光。
    pub fn is_white(&self) -> bool {
        self.contains_any(&[
            "GA401", "FX517Z", "FX516P", "X13", "GZ301VIC", "FA617N", "FA617X",
        ]) || self.no_aura()
    }

    /// `IsSleepBacklight`：睡眠时键盘自己能亮灯。
    pub fn is_sleep_backlight(&self) -> bool {
        self.contains_any(&["FA617", "FX507", "FA507", "FA401"])
    }

    pub fn is_strix(&self) -> bool {
        self.contains_any(&["Strix", "Scar", "G703G"])
    }

    pub fn is_slash(&self) -> bool {
        self.contains_any(&[
            "GA403", "GU605", "GA605", "GA405", "GU405", "GU606", "GX651",
        ])
    }

    pub fn is_proart(&self) -> bool {
        self.contains_model("ProArt")
    }

    /// `IsBacklightZones`：键盘以外的灯区可以单独开关。
    pub fn has_backlight_zones(&self) -> bool {
        self.is_strix() || self.is_z13()
    }

    /// `IsLampArray`。
    pub fn is_lamp_array(&self) -> bool {
        self.contains_any(&[
            "G614", "G615", "G634", "G635", "G814", "G815", "G834", "G835",
        ]) || self.is_slash()
    }

    /// `IsDynamicLightingOnly`：只能经 Windows 动态照明控制。
    pub fn dynamic_lighting_only(&self) -> bool {
        self.contains_any(&["S560", "M540", "UX760"])
    }

    pub fn no_direct_rgb(&self) -> bool {
        self.contains_any(&["GA503", "GU502"]) || self.is_slash()
    }

    pub fn is_strix_numpad(&self) -> bool {
        self.contains_model("G713R")
    }

    pub fn is_strix_flipped(&self) -> bool {
        self.contains_model("G513")
    }

    pub fn is_z13(&self) -> bool {
        self.contains_model("Z13")
    }

    pub fn is_s17(&self) -> bool {
        self.contains_model("S17")
    }

    /// `IsNoBacklightSave`。
    pub fn no_backlight_save(&self) -> bool {
        self.contains_model("FA401K")
    }

    /// `IsManualModeRequired` 的机型部分：套用功耗时要用手动模式。
    pub fn needs_manual_mode(&self) -> bool {
        self.contains_model("G733")
    }

    /// `IsAlwaysUltimate`：没有 MUX，屏幕一直由独显输出。
    pub fn is_always_ultimate(&self) -> bool {
        self.contains_any(&["FA507NUR", "FA506NCR", "FA507NVR"])
    }

    /// `IsResetRequired`：取消功耗后要先换一次模式。
    pub fn needs_mode_reset(&self) -> bool {
        self.contains_any(&["GA403UI", "GA403UU", "GA403UV", "FA507XV"])
    }

    /// `IsFanRequired`：写功耗之前要先写曲线。
    pub fn needs_fans_for_power(&self) -> bool {
        self.contains_any(&[
            "GA402X", "GU604", "G513", "G713R", "G713P", "GU605", "GA605", "G634J", "G834J",
            "G614J", "G814J", "FX507V", "FX507Z", "FX608", "FA608P", "G614F", "G614R", "G733",
            "H7606",
        ])
    }

    /// `IsPowerRequired`：写曲线之后要补写功耗。
    pub fn needs_power_for_fans(&self) -> bool {
        self.contains_any(&["GU605M", "FX507", "FX517", "FX707"])
    }

    /// `IsVivoZenbook`: like `is_vivo_zen_pro`, without ProArt.
    pub fn is_vivo_zenbook(&self) -> bool {
        ["Vivobook", "Zenbook", "EXPERTBOOK", " V16", "ASUSLaptop"]
            .iter()
            .any(|name| self.contains_model(name))
    }

    pub fn is_hardware_fn_lock(&self) -> bool {
        self.is_vivo_zen_pro() || self.contains_model("GZ302EA")
    }

    pub fn is_inverted_fn_lock(&self) -> bool {
        self.is_tuf()
            || ["M140", "S550", "K650", "P540"]
                .iter()
                .any(|name| self.contains_model(name))
    }

    /// F2 to F4 are volume and microphone keys on keyboards without M keys.
    pub fn no_m_keys(&self) -> bool {
        (self.is_z13() && !self.contains_model("GZ301VIC"))
            || ["FX706", "FA706", "FA506", "FX506", "Duo", "FX505"]
                .iter()
                .any(|name| self.contains_model(name))
    }

    /// The keyboard itself puts the machine to sleep and toggles airplane mode.
    pub fn is_hardware_hotkeys(&self) -> bool {
        self.contains_model("FX506")
    }

    pub fn is_hardware_touchpad_toggle(&self) -> bool {
        self.contains_model("FA507")
    }

    pub fn no_wmi(&self) -> bool {
        ["GL704G", "GM501G", "GX501G"]
            .iter()
            .any(|name| self.contains_model(name))
    }

    /// `IsARCNM`。
    pub fn is_arcnm(&self) -> bool {
        self.contains_model("GZ301VIC")
    }

    pub fn is_fn_numpad(&self) -> bool {
        self.is_tuf() && !self.contains_model("FA401W")
    }

    pub fn is_number_pad(&self) -> bool {
        self.is_strix() || self.is_vivo_zen_pro() || self.is_duo()
    }

    pub fn is_m4_button(&self) -> bool {
        self.is_duo() || self.contains_model("GZ302EA")
    }

    /// `SwappedBrightness`：固件的亮度加减键是反的。
    pub fn swapped_brightness(&self) -> bool {
        self.contains_any(&[
            "FA506IEB", "FA506IH", "FA506IC", "FA506II", "FX506LU", "FX506IC", "FX506LH",
            "FA506IV", "FA706IC", "FA706IH",
        ])
    }

    pub fn is_eco_boot_fix(&self) -> bool {
        self.contains_any(&["G635L", "G615L", "G835L", "G815L", "FA506", "FX608"])
    }

    /// `IsStandardForceFix` 的机型部分。
    pub fn is_standard_force_fix(&self) -> bool {
        self.contains_any(&["GU605", "H7606"])
    }

    pub fn has_tablet_mode(&self) -> bool {
        self.contains_any(&["X16", "X13", "Z13"])
    }

    /// `IsStandardModeFix` 的机型部分。
    pub fn is_standard_mode_fix(&self) -> bool {
        self.contains_any(&["FX506HC", "FA808U"])
    }

    /// `IsShutdownReset` 的机型部分。
    pub fn is_shutdown_reset(&self) -> bool {
        self.contains_model("FX507Z")
    }

    /// `IsForceSetGPUMode` 的机型部分。
    pub fn is_force_set_gpu_mode(&self) -> bool {
        self.contains_model("503")
    }

    pub fn is_intel_hx(&self) -> bool {
        self.contains_any(&[
            "G814", "G614", "G834", "G634", "G835", "G635", "G815", "G615",
        ])
    }

    pub fn has_8_e_cores(&self) -> bool {
        self.contains_any(&["FX507Z", "GU603ZV"])
    }

    pub fn is_no_fnv(&self) -> bool {
        self.contains_any(&["FX507", "FX707"])
    }

    pub fn is_dynamic_lighting(&self) -> bool {
        self.is_slash() || self.is_intel_hx() || self.is_tuf() || self.is_z13()
    }

    /// `IsDynamicLightingInit` 的机型部分。
    pub fn is_dynamic_lighting_init(&self) -> bool {
        self.contains_model("FA608")
    }

    pub fn is_keystone(&self) -> bool {
        self.contains_any(&["G531", "G731", "G532", "G732", "G533", "G733"])
    }

    /// `IsSleepReset` 的机型部分。
    pub fn is_sleep_reset(&self) -> bool {
        self.contains_any(&["GU605MI", "GU605MV", "GU605CR"])
    }

    pub fn media_keys(&self) -> bool {
        (self.contains_model("GA401I") && !self.contains_model("GA401IHR"))
            || self.contains_model("G712L")
            || self.contains_model("GX502L")
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum EvidenceLevel {
    SourceInspection,
    TraceObserved,
    HardwareVerified,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum AccessMode {
    ReadOnly,
    WriteCandidate,
}

#[derive(Clone, Debug, Serialize)]
pub struct ModelProfile {
    pub name: String,
    pub identity: ModelIdentity,
    pub evidence: EvidenceLevel,
    pub access: AccessMode,
    pub notes: Vec<String>,
}

/// Phase one deliberately returns an unknown read-only profile for every device.
/// A profile can only graduate after a recorded trace and real-machine evidence.
pub fn resolve_profile(identity: ModelIdentity) -> ModelProfile {
    ModelProfile {
        name: String::from("unknown-read-only"),
        identity,
        evidence: EvidenceLevel::SourceInspection,
        access: AccessMode::ReadOnly,
        notes: vec![String::from(
            "No model is write-enabled until its endpoint evidence is recorded",
        )],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognises_the_laptop_families() {
        let model = |name| ModelIdentity::new(name, "unknown");
        assert!(model("ROG Zephyrus G14 GA401QM").is_asus());
        assert!(model("ASUS TUF Gaming A15").is_asus());
        assert!(model("Zenbook S 14").is_asus());
        assert!(!model("ProArt P16").is_asus());
    }

    #[test]
    fn sleep_backlight_models() {
        let model = |name| ModelIdentity::new(name, "");
        for name in ["FA617NS", "FX507ZV", "FA507XI", "FA401WV"] {
            assert!(model(name).is_sleep_backlight(), "{name}");
        }
        assert!(!model("GA401QM").is_sleep_backlight());
    }

    #[test]
    fn unknown_models_are_read_only() {
        let profile = resolve_profile(ModelIdentity::new("GU605", "unknown"));
        assert_eq!(profile.access, AccessMode::ReadOnly);
        assert_eq!(profile.evidence, EvidenceLevel::SourceInspection);
    }

    #[test]
    fn identity_is_preserved_verbatim() {
        let identity = ModelIdentity::new("ROG Zephyrus G14_GA401", "BIOS.123");
        let profile = resolve_profile(identity.clone());
        assert_eq!(profile.identity, identity);
    }

    #[test]
    fn source_model_predicates_are_case_insensitive() {
        let g14 = ModelIdentity::new("ROG Zephyrus G14 ga401qm_ga401qm", "416");
        assert!(!g14.is_ally());
        assert!(!g14.is_tuf());
        assert!(!g14.is_vivo_zen_pro());
        assert!(!g14.is_g14_amd());
        assert!(!g14.no_aura());
        assert!(!g14.media_keys());

        let ally = ModelIdentity::new("ROG Ally RC71L", "unknown");
        assert!(ally.is_ally());

        let zenbook = ModelIdentity::new("ASUS Vivobook V16", "unknown");
        assert!(zenbook.is_vivo_zen_pro());

        let amd_g14 = ModelIdentity::new("GA402RE", "unknown");
        assert!(amd_g14.is_g14_amd());

        let amd_igpu = ModelIdentity::new("GV301RA", "unknown");
        assert!(amd_igpu.is_amd_igpu());
        assert!(!amd_igpu.is_only_ai_max());
        assert!(ModelIdentity::new("FA401EA", "unknown").is_only_ai_max());
    }

    #[test]
    fn function_key_rules_match_the_source_lists() {
        let model = |name: &str| ModelIdentity::new(name, "unknown");
        let g14 = model("ROG Zephyrus G14 GA401QM_GA401QM");
        assert!(!g14.is_hardware_fn_lock() && !g14.is_inverted_fn_lock() && !g14.no_m_keys());
        assert!(!g14.is_vivo_zenbook() && !g14.no_wmi() && !g14.is_hardware_hotkeys());
        let tuf = model("ASUS TUF Gaming F15 FX506LH");
        assert!(tuf.no_m_keys() && tuf.is_hardware_hotkeys() && tuf.is_inverted_fn_lock());
        assert!(!tuf.is_hardware_fn_lock());
        assert!(model("ASUS TUF Gaming A15 FA507NU").is_hardware_touchpad_toggle());
        let vivobook = model("Vivobook_ASUSLaptop S5504");
        assert!(vivobook.is_hardware_fn_lock() && vivobook.is_vivo_zenbook());
        let proart = model("ProArt PX13 HN7306");
        assert!(proart.is_hardware_fn_lock() && !proart.is_vivo_zenbook());
        assert!(model("ROG Flow Z13 GZ301ZE").no_m_keys());
        assert!(!model("ROG Flow Z13 GZ301VIC").no_m_keys());
        assert!(model("ROG GM501GS").no_wmi());
    }

    #[test]
    fn ga401i_special_case_matches_upstream_exception() {
        assert!(ModelIdentity::new("GA401I", "unknown").no_aura());
        assert!(!ModelIdentity::new("GA401IHR", "unknown").no_aura());
    }
}
