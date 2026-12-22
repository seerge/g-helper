//! `app/Gpu/IntelVram.cs` covers FindKey, Init and SetIndex.
//! `app/Pawn/IntelMsr.cs` covers ReadMsr, Initialize and GetPackagePower.
//! Includes parameter, value decoding and sampling state. System-memory queries, registry access and driver access are excluded.

use super::pawn::{ExecuteRequest, fixed_request};

pub const DISPLAY_CLASS: &str =
    r"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}";
pub const DEDICATED_SEGMENT_SIZE: &str = "DedicatedSegmentSize";
pub const MSR_RAPL_POWER_UNIT: u32 = 0x606;
pub const MSR_PKG_ENERGY_STATUS: u32 = 0x611;

pub fn find_vram_key<'a>(
    adapters: impl IntoIterator<Item = (&'a str, Option<&'a str>)>,
) -> Option<String> {
    adapters.into_iter().find_map(|(name, description)| {
        (name.trim().parse::<i32>().is_ok()
            && description.is_some_and(|value| value.to_ascii_lowercase().contains("intel")))
        .then(|| format!(r"{DISPLAY_CLASS}\{name}\GMM"))
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VramSettings {
    pub sizes_gib: Vec<i32>,
    pub index: usize,
}

pub fn vram_settings(
    key_found: bool,
    physical_kib: Option<i64>,
    dedicated_mib: Option<i32>,
) -> Option<VramSettings> {
    if !key_found {
        return None;
    }
    let max = physical_kib.map_or(4, |kib| (kib >> 21) as i32);
    let sizes_gib: Vec<_> = (0..16)
        .map(|i| 1 << i)
        .take_while(|&size| size <= max)
        .collect();
    let index = sizes_gib
        .iter()
        .position(|&size| size == dedicated_mib.unwrap_or(0) / 1024)
        .map_or(0, |index| index + 1);
    Some(VramSettings { sizes_gib, index })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SegmentChange {
    DeleteValue,
    SetDwordMib(i32),
}

pub fn vram_segment_change(
    key_found: bool,
    settings: &VramSettings,
    index: i32,
) -> Option<SegmentChange> {
    if !key_found {
        return None;
    }
    if index < 1 {
        return Some(SegmentChange::DeleteValue);
    }
    settings
        .sizes_gib
        .get(index as usize - 1)
        .and_then(|size| size.checked_mul(1024))
        .map(SegmentChange::SetDwordMib)
}

pub fn read_msr_request(msr: u32) -> ExecuteRequest {
    fixed_request("ioctl_read_msr", &[u64::from(msr)], 1)
}

pub fn rapl_energy_unit(raw_unit: u64) -> f64 {
    1.0 / (1_u64 << ((raw_unit >> 8) & 0x1f)) as f64
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PackagePower {
    joules_per_count: f64,
    last_energy: u32,
    last_tick: i64,
}

impl PackagePower {
    pub fn new(raw_unit: u64) -> Self {
        Self {
            joules_per_count: rapl_energy_unit(raw_unit),
            last_energy: 0,
            last_tick: 0,
        }
    }

    pub fn sample(&mut self, raw_energy: Option<u64>, tick_ms: i64) -> Option<f32> {
        let energy = raw_energy? as u32;
        if self.last_tick == 0 {
            self.last_energy = energy;
            self.last_tick = tick_ms;
            return None;
        }
        let seconds = tick_ms.wrapping_sub(self.last_tick) as f64 / 1000.0;
        if seconds < 0.05 {
            return None;
        }
        let joules = f64::from(energy.wrapping_sub(self.last_energy)) * self.joules_per_count;
        self.last_energy = energy;
        self.last_tick = tick_ms;
        Some((joules / seconds) as f32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn intel_key_and_vram_defaults_and_index_bounds() {
        let key = find_vram_key([
            ("foo", Some("Intel")),
            ("0001", Some("AMD")),
            ("0002", Some("INTEL UHD")),
            ("0003", Some("Intel")),
        ]);
        assert_eq!(
            key.as_deref(),
            Some(
                r"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}\0002\GMM"
            )
        );
        assert_eq!(vram_settings(false, None, None), None);
        let fallback = vram_settings(true, None, Some(2050)).unwrap();
        assert_eq!(
            fallback,
            VramSettings {
                sizes_gib: vec![1, 2, 4],
                index: 2
            }
        );
        assert_eq!(
            vram_segment_change(true, &fallback, -1),
            Some(SegmentChange::DeleteValue)
        );
        assert_eq!(
            vram_segment_change(true, &fallback, 3),
            Some(SegmentChange::SetDwordMib(4096))
        );
        assert_eq!(vram_segment_change(true, &fallback, 4), None);
        assert_eq!(
            vram_settings(true, Some(16 << 20), Some(3072)),
            Some(VramSettings {
                sizes_gib: vec![1, 2, 4, 8],
                index: 0
            })
        );
        assert_eq!(
            vram_settings(true, Some((1 << 21) - 1), None)
                .unwrap()
                .sizes_gib,
            Vec::<i32>::new()
        );
    }

    #[test]
    fn rapl_wraps_and_retains_baseline_after_missing_or_early_samples() {
        let request = read_msr_request(MSR_RAPL_POWER_UNIT);
        assert_eq!(&request.input[32..], &[0x06, 6, 0, 0, 0, 0, 0, 0]);
        assert_eq!(MSR_PKG_ENERGY_STATUS, 0x611);
        assert_eq!(rapl_energy_unit(0xffff_0200), 0.25);
        let mut power = PackagePower::new(0x200);
        assert_eq!(power.sample(Some(0x2_ffff_fff8), 100), None);
        assert_eq!(power.sample(Some(6), 149), None);
        assert_eq!(power.sample(None, 150), None);
        assert_eq!(power.sample(Some(12), 150), Some(100.0));
        assert_eq!(power.sample(Some(32), 250), Some(50.0));
        let mut zero_tick = PackagePower::new(0);
        assert_eq!(zero_tick.sample(Some(1), 0), None);
        assert_eq!(zero_tick.sample(Some(3), 100), None);
        assert_eq!(zero_tick.sample(Some(5), 150), Some(40.0));
    }
}
