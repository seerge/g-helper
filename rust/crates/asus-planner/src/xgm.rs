//! app/USB/XGM.cs reports and Gpu/GPUModeControl.ToggleXGM.
//! Connected HID observations and the ACPI XG state are independent.

use asus_acpi::{AcpiWriteRequest, is_invalid_fan_curve, toggle_xgm_request};

pub type Feature = [u8; 300];
pub const PRODUCTS: [u16; 5] = [0x1970, 0x1a9a, 0x1c28, 0x1c29, 0x1bc1];

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub struct Interface {
    pub vendor: u16,
    pub product: u16,
    pub can_open: bool,
    pub max_feature: usize,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub struct Device(u16);

impl Device {
    pub fn first(interfaces: &[Interface]) -> Option<Self> {
        interfaces
            .iter()
            .find(|d| {
                d.vendor == 0x0b05
                    && PRODUCTS.contains(&d.product)
                    && d.can_open
                    && d.max_feature >= 300
            })
            .map(|d| Self(d.product))
    }

    pub fn product(self) -> u16 {
        self.0
    }

    pub fn feature(self, data: &[u8]) -> Option<Feature> {
        let mut bytes = [0; 300];
        bytes.get_mut(..data.len())?.copy_from_slice(data);
        Some(bytes)
    }

    fn packet(self, data: &[u8]) -> Feature {
        self.feature(data)
            .expect("fixed XGM report must fit in 300 bytes")
    }

    pub fn light(self, enabled: bool) -> [Feature; 2] {
        [
            self.packet(&[0x5e, 0xc5, if enabled { 0x50 } else { 0 }]),
            self.packet(&[0x5e, 0xbd, 0, enabled.into()]),
        ]
    }

    /// Upstream spells the setting xmg_light (not xgm_light).
    pub fn init(self, xmg_light: bool) -> [Feature; 4] {
        let [power, zone] = self.light(xmg_light);
        [
            self.packet(b"^ASUS Tech.Inc."),
            self.packet(&[0x5e, 0xe4, 2]),
            power,
            zone,
        ]
    }

    pub fn brightness(self, value: i32) -> Feature {
        self.packet(&[0x5e, 0xba, 0xc5, 0xc4, value as u8])
    }

    /// Consume Aura.AuraMessage's 17-byte result, replacing the report ID only.
    pub fn light_mode(self, mut aura: [u8; 17]) -> [Feature; 3] {
        aura[0] = 0x5e;
        [
            self.packet(&aura),
            self.packet(&[0x5e, 0xb4]),
            self.packet(&[0x5e, 0xb5]),
        ]
    }

    pub fn shutdown(self) -> Feature {
        self.packet(&[0x5e, 0xe4, 1])
    }
    pub fn reset(self) -> Feature {
        self.packet(&[0x5e, 0xd1, 2])
    }

    pub fn fan(self, curve: &[u8]) -> Option<Feature> {
        if is_invalid_fan_curve(curve) {
            return None;
        }
        let mut packet = self.packet(&[0x5e, 0xd1, 1]);
        packet[3..19].copy_from_slice(curve);
        Some(packet)
    }
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum Disable {
    Silent,
    AwaitingConfirmation,
    Confirmed,
    Declined,
}

#[derive(Debug, Clone, Eq, PartialEq)]
pub enum Step {
    ResetIfConnected,
    StopGpuApps,
    ConfirmDisable,
    Acpi(AcpiWriteRequest),
    InitIfConnected,
    WaitMs(u32),
    Recreate,
    Retry { attempts: u8, delay_seconds: u8 },
    FanIfConnected,
    RefreshGpuMode,
}

/// Reset and GPU app cleanup are requested even before the disable prompt.
/// The vector describes launch order. Background HID tasks can overlap waits.
pub fn toggle(current: i32, special: bool, disable: Disable, apply_fans: bool) -> Vec<Step> {
    use Step::*;
    let request = Acpi(toggle_xgm_request(current, special));
    let mut steps = Vec::new();
    if current == 1 {
        steps.extend([ResetIfConnected, StopGpuApps]);
        match disable {
            Disable::AwaitingConfirmation => {
                steps.push(ConfirmDisable);
                return steps;
            }
            Disable::Declined => {}
            Disable::Confirmed | Disable::Silent => {
                steps.extend([request, WaitMs(15_000)]);
                if disable == Disable::Confirmed {
                    steps.push(Recreate);
                }
            }
        }
    } else {
        steps.extend([
            request,
            InitIfConnected,
            WaitMs(15_000),
            Retry {
                attempts: 6,
                delay_seconds: 5,
            },
        ]);
        if apply_fans {
            steps.push(FanIfConnected);
        }
    }
    steps.push(RefreshGpuMode);
    steps
}

#[cfg(test)]
mod tests {
    use super::*;
    const VALID: Interface = Interface {
        vendor: 0x0b05,
        product: 0x1c29,
        can_open: true,
        max_feature: 300,
    };

    #[test]
    fn first_openable_interface_and_feature_bounds() {
        let invalid = [
            Interface { vendor: 1, ..VALID },
            Interface {
                product: 0x1c2a,
                ..VALID
            },
            Interface {
                can_open: false,
                ..VALID
            },
            Interface {
                max_feature: 299,
                ..VALID
            },
        ];
        assert_eq!(Device::first(&invalid), None);
        for pid in [0x1970, 0x1a9a, 0x1c28, 0x1c29, 0x1bc1] {
            let d = Device::first(&[
                invalid[1],
                Interface {
                    product: pid,
                    ..VALID
                },
                VALID,
            ])
            .unwrap();
            assert_eq!(d.product(), pid);
            assert_eq!(d.feature(&[42; 300]), Some([42; 300]));
            assert_eq!(d.feature(&[42; 301]), None);
        }
    }

    #[test]
    fn setup_light_and_fan_bytes_are_exact_and_zero_padded() {
        let d = Device::first(&[VALID]).unwrap();
        let setup = d.init(true);
        assert_eq!(&setup[0][..15], b"^ASUS Tech.Inc.");
        assert_eq!(&setup[1][..4], &[94, 228, 2, 0]);
        assert_eq!(&setup[2][..4], &[94, 197, 80, 0]);
        assert_eq!(&setup[3][..4], &[94, 189, 0, 1]);
        assert_eq!(d.light(false)[0][2], 0);
        assert_eq!(d.light(false)[1][3], 0);
        assert_eq!(&d.shutdown()[..3], &[94, 228, 1]);
        assert_eq!(&d.reset()[..3], &[94, 209, 2]);
        assert_eq!(&d.brightness(258)[..5], &[94, 186, 197, 196, 2]);
        let mode = d.light_mode([7; 17]);
        assert_eq!(mode[0][0], 94);
        assert_eq!(&mode[0][1..17], &[7; 16]);
        assert_eq!(&mode[1][..2], &[94, 180]);
        assert_eq!(&mode[2][..2], &[94, 181]);
        assert!(d.fan(&[0; 16]).is_none());
        assert!(d.fan(&[1; 15]).is_none());
        let fan = d.fan(&[8; 16]).unwrap();
        assert_eq!(&fan[..3], &[94, 209, 1]);
        assert_eq!(&fan[3..19], &[8; 16]);
        assert!(fan[19..].iter().all(|&v| v == 0));
    }

    #[test]
    fn xg_order_depends_on_confirmation_and_silent_flag() {
        use Step::*;
        assert_eq!(
            toggle(1, true, Disable::AwaitingConfirmation, false),
            [ResetIfConnected, StopGpuApps, ConfirmDisable]
        );
        assert_eq!(
            toggle(1, true, Disable::Declined, false),
            [ResetIfConnected, StopGpuApps, RefreshGpuMode]
        );
        let silent = toggle(1, true, Disable::Silent, false);
        assert!(
            matches!(&silent[..],[ResetIfConnected,StopGpuApps,Acpi(r),WaitMs(15000),RefreshGpuMode] if r.args==[25,0,9,0,0,0,0,0])
        );
        let confirmed = toggle(1, false, Disable::Confirmed, true);
        assert_eq!(&confirmed[3..], &[WaitMs(15000), Recreate, RefreshGpuMode]);
        let enabled = toggle(0, true, Disable::Silent, true);
        assert!(
            matches!(&enabled[..], [Acpi(r),InitIfConnected,WaitMs(15000),Retry{attempts:6,delay_seconds:5},FanIfConnected,RefreshGpuMode] if r.args==[25,0,9,0,1,1,0,0])
        );
    }
}
