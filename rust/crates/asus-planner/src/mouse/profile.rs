//! AsusMouse.cs 的 GMP1 Import/Export、SynchronizeDevice 与设置应用顺序。

use super::{
    DpiSetting, Lighting, LightingPlan, LightingZone, Mouse, MouseModel, ReadSetting, SensorSetting,
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MouseProfile {
    pub lighting: Vec<Lighting>,
    pub low_warning: i32,
    pub power_off: u8,
    pub lift_off: u8,
    pub dpi: Vec<DpiSetting>,
    pub polling: u8,
    pub angle_snapping: bool,
    pub angle_degrees: i16,
    pub debounce: u8,
    pub acceleration: i32,
    pub deceleration: i32,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ProfileAction {
    Hid(Vec<Vec<u8>>),
    Lighting(LightingPlan),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SynchronizePlan {
    pub battery_read: bool,
    pub ready: bool,
    pub dpi_slots: usize,
    pub reads_after_battery: Vec<ReadSetting>,
}

impl MouseProfile {
    pub fn export(&self) -> Vec<u8> {
        let mut blob = b"GMP1".to_vec();
        for light in &self.lighting {
            blob.extend(light.export());
        }
        blob.extend(self.low_warning.to_le_bytes());
        blob.extend([self.power_off, self.lift_off]);
        for dpi in &self.dpi {
            blob.extend(dpi.export());
        }
        blob.extend([self.polling, u8::from(self.angle_snapping)]);
        blob.extend(self.angle_degrees.to_le_bytes());
        blob.push(self.debounce);
        blob.extend(self.acceleration.to_le_bytes());
        blob.extend(self.deceleration.to_le_bytes());
        blob
    }

    /// 上游 Import 校验包含 debounce 的长度，但不消费该字段。
    /// 调用方提供当前 debounce，末尾两个 i32 按上游实际偏移读取。
    #[allow(clippy::chunks_exact_to_as_chunks)]
    pub fn import(
        blob: &[u8],
        lighting_count: usize,
        dpi_count: usize,
        current_debounce: u8,
    ) -> Option<Self> {
        let expected = 23usize
            .checked_add(lighting_count.checked_mul(12)?)?
            .checked_add(dpi_count.checked_mul(8)?)?;
        if blob.len() != expected || !blob.starts_with(b"GMP1") {
            return None;
        }
        let (lights, rest) = blob[4..].split_at(lighting_count * 12);
        let (energy, rest) = rest.split_at(6);
        let (dpi, tail) = rest.split_at(dpi_count * 8);
        Some(Self {
            lighting: lights
                .chunks_exact(12)
                .map(Lighting::import)
                .collect::<Option<_>>()?,
            low_warning: i32::from_le_bytes(energy[..4].try_into().ok()?),
            power_off: energy[4],
            lift_off: energy[5],
            dpi: dpi
                .chunks_exact(8)
                .map(DpiSetting::import)
                .collect::<Option<_>>()?,
            polling: tail[0],
            angle_snapping: tail[1] != 0,
            angle_degrees: i16::from_le_bytes(tail[2..4].try_into().ok()?),
            debounce: current_debounce,
            acceleration: i32::from_le_bytes(tail[4..8].try_into().ok()?),
            deceleration: i32::from_le_bytes(tail[8..12].try_into().ok()?),
        })
    }
}

impl Mouse {
    pub fn import_profile(self, blob: &[u8], debounce: u8) -> Option<MouseProfile> {
        MouseProfile::import(
            blob,
            self.model.lighting_zones().len().max(1),
            self.model.dpi_profile_count(),
            debounce,
        )
    }

    pub fn plan_apply_profile(self, profile: &MouseProfile) -> Vec<ProfileAction> {
        let mut actions = Vec::new();
        if self.model.has_battery()
            && let Some(energy) = self.plan_energy(profile.low_warning, profile.power_off)
        {
            actions.push(ProfileAction::Hid(energy));
        }
        for setting in [
            SensorSetting::Polling(profile.polling),
            SensorSetting::LiftOff(profile.lift_off),
            SensorSetting::AngleSnapping(profile.angle_snapping),
            SensorSetting::AngleDegrees(profile.angle_degrees),
            SensorSetting::Acceleration(profile.acceleration),
            SensorSetting::Deceleration(profile.deceleration),
        ] {
            if let Some(packets) = self.plan_sensor(setting) {
                actions.push(ProfileAction::Hid(packets));
            }
        }
        for (zone, light) in self.model.lighting_zones().iter().zip(&profile.lighting) {
            if let Some(plan) = self.plan_lighting(Some(*light), *zone) {
                actions.push(ProfileAction::Lighting(plan));
            }
        }
        for (i, dpi) in profile
            .dpi
            .iter()
            .take(self.model.dpi_profile_count())
            .enumerate()
        {
            if let Some(packets) = self.plan_dpi_value(Some(*dpi), (i + 1) as u8) {
                actions.push(ProfileAction::Hid(packets));
            }
        }
        actions
    }

    /// battery 和 charging 表示 ReadBattery 后的状态，包括缺响应时保留的旧值。
    pub fn synchronize_after_battery(self, battery: i32, charging: bool) -> SynchronizePlan {
        use ReadSetting::*;
        let m = self.model;
        if matches!(m, MouseModel::StrixArion | MouseModel::BulwarkDock) {
            return SynchronizePlan {
                battery_read: false,
                ready: true,
                dpi_slots: m.dpi_profile_count(),
                reads_after_battery: vec![],
            };
        }
        let ready = !m.has_battery() || battery > 0 || charging;
        let mut reads = Vec::new();
        if ready {
            for read in [
                Profile,
                Dpi,
                DpiColors,
                Polling,
                LiftOff,
                Debounce,
                Acceleration,
            ] {
                if self.read_request(read).is_some() {
                    reads.push(read);
                }
            }
            if m.has_rgb() {
                if self.packed_lighting() {
                    reads.push(Lighting(LightingZone::All));
                } else {
                    reads.extend(m.lighting_zones().iter().copied().map(Lighting));
                }
            }
            for read in [MotionSync, ZoneMode, Bindings(0)] {
                if self.read_request(read).is_some() {
                    reads.push(read);
                }
            }
        }
        SynchronizePlan {
            battery_read: m.has_battery() || m.has_auto_power_off(),
            ready,
            dpi_slots: m.dpi_profile_count(),
            reads_after_battery: reads,
        }
    }
}
