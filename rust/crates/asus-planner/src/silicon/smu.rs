//! `app/Pawn/RyzenSmu.cs` covers GetFamily, SetCo*, SetThm, SetAllLimits,
//! MailboxRaw, Get*Addrs and GetPowerLimits. This module returns only requests,
//! conditions and parsed results.
//! Locking, clocks, retry delays and driver operations are supplied by the caller environment.

use super::pawn::{ExecuteRequest, fixed_request};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum CpuCodeName {
    Colfax = 0,
    Renoir = 1,
    Picasso = 2,
    Matisse = 3,
    Threadripper = 4,
    CastlePeak = 5,
    RavenRidge = 6,
    RavenRidge2 = 7,
    SummitRidge = 8,
    PinnacleRidge = 9,
    Rembrandt = 10,
    Vermeer = 11,
    Vangogh = 12,
    Cezanne = 13,
    Milan = 14,
    Dali = 15,
    Raphael = 16,
    GraniteRidge = 17,
    Naples = 18,
    FireFlight = 19,
    Rome = 20,
    Chagall = 21,
    Lucienne = 22,
    Phoenix = 23,
    Phoenix2 = 24,
    Mendocino = 25,
    Genoa = 26,
    StormPeak = 27,
    DragonRange = 28,
    Mero = 29,
    HawkPoint = 30,
    StrixPoint = 31,
    StrixHalo = 32,
    KrackanPoint = 33,
    KrackanPoint2 = 34,
    Turin = 35,
    TurinD = 36,
    Bergamo = 37,
    ShimadaPeak = 38,
    Undefined = 0xffff_ffff,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CpuFamily {
    Unknown,
    Zen1Desktop,
    Raven,
    Renoir,
    Matisse,
    Mobile,
    Raphael,
    StrixPoint,
    StrixHalo,
    ShimadaPeak,
}

pub fn cpu_family(code: u32) -> CpuFamily {
    use CpuFamily::*;
    match code {
        0 | 4 | 5 | 8 | 9 => Zen1Desktop,
        2 | 6 | 7 | 15 => Raven,
        1 | 13 | 22 => Renoir,
        3 | 11 => Matisse,
        10 | 12 | 19 | 23 | 24 | 25 | 30 => Mobile,
        16 | 17 | 28 => Raphael,
        31 | 33 | 34 => StrixPoint,
        32 => StrixHalo,
        38 => ShimadaPeak,
        _ => Unknown,
    }
}

/// CanSetTDP, CanSetCoAll and CanSetThm exclude only Undefined. Routing can still fail.
pub fn advertises_tuning(code: u32) -> bool {
    code != CpuCodeName::Undefined as u32
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SmuStatus(pub u32);

impl SmuStatus {
    pub const OK: Self = Self(1);
    pub const FAILED: Self = Self(0xff);
    pub const UNKNOWN_CMD: Self = Self(0xfe);
    pub const REJECTED_PREREQ: Self = Self(0xfd);
    pub const REJECTED_BUSY: Self = Self(0xfc);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mailbox {
    Mp1,
    Psmu,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MailboxAddresses {
    pub command: u32,
    pub response: u32,
    pub argument_base: u32,
}

pub fn mailbox_addresses(family: CpuFamily, mailbox: Mailbox) -> Option<MailboxAddresses> {
    use CpuFamily::*;
    use Mailbox::*;
    let (command, response, argument_base) = match (mailbox, family) {
        (Mp1, Zen1Desktop) => (0x03B10528, 0x03B10564, 0x03B10598),
        (Mp1, Raven | Renoir) => (0x03B10528, 0x03B10564, 0x03B10998),
        (Mp1, Mobile) => (0x03B10528, 0x03B10578, 0x03B10998),
        (Mp1, StrixPoint | StrixHalo) => (0x03B10928, 0x03B10978, 0x03B10998),
        (Mp1, Matisse | Raphael) => (0x03B10530, 0x03B1057C, 0x03B109C4),
        (Psmu, Zen1Desktop) => (0x03B1051C, 0x03B10568, 0x03B10590),
        (Psmu, Matisse | Raphael) => (0x03B10524, 0x03B10570, 0x03B10A40),
        (Psmu, Raven | Renoir | Mobile | StrixPoint | StrixHalo) => {
            (0x03B10A20, 0x03B10A80, 0x03B10A88)
        }
        (Psmu, ShimadaPeak) => (0x03B10924, 0x03B10970, 0x03B10A40),
        _ => return None,
    };
    Some(MailboxAddresses {
        command,
        response,
        argument_base,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SmuCommand {
    pub mailbox: Mailbox,
    pub id: u32,
    pub argument: u32,
}

/// Follow-up commands run after the first command. The policy determines whether their results are used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommandPlan {
    Unsupported,
    Single(SmuCommand),
    OnFailure {
        first: SmuCommand,
        fallback: SmuCommand,
    },
    KeepFirstStatus {
        first: SmuCommand,
        followups: Vec<SmuCommand>,
    },
}

impl CommandPlan {
    pub fn next_after_first(&self, first_status: SmuStatus) -> &[SmuCommand] {
        match self {
            Self::OnFailure { fallback, .. } if first_status != SmuStatus::OK => {
                std::slice::from_ref(fallback)
            }
            Self::KeepFirstStatus { followups, .. } => followups,
            _ => &[],
        }
    }

    pub fn status(&self, first: SmuStatus, fallback: SmuStatus) -> SmuStatus {
        match self {
            Self::Unsupported => SmuStatus::FAILED,
            Self::OnFailure { .. } if first != SmuStatus::OK => fallback,
            _ => first,
        }
    }
}

fn mp1(id: u32, argument: u32) -> SmuCommand {
    SmuCommand {
        mailbox: Mailbox::Mp1,
        id,
        argument,
    }
}
fn psmu(id: u32, argument: u32) -> SmuCommand {
    SmuCommand {
        mailbox: Mailbox::Psmu,
        id,
        argument,
    }
}

pub fn encode_curve(steps: i32) -> u32 {
    0x100000_u32.wrapping_add(steps as u32)
}

pub fn plan_curve_all(family: CpuFamily, steps: i32) -> CommandPlan {
    use CpuFamily::*;
    let arg = encode_curve(steps);
    CommandPlan::Single(match family {
        Renoir => mp1(0x55, arg),
        Mobile | StrixPoint => mp1(0x4C, arg),
        StrixHalo => {
            return CommandPlan::OnFailure {
                first: mp1(0x4C, arg),
                fallback: psmu(0x5D, arg),
            };
        }
        Raphael => psmu(0x07, arg),
        _ => return CommandPlan::Unsupported,
    })
}

pub fn plan_curve_per_core(family: CpuFamily, core: i32, steps: i32) -> CommandPlan {
    use CpuFamily::*;
    let selector = if family == Raphael {
        ((core / 8) << 8) | (core % 8)
    } else {
        core
    };
    let arg = ((selector as u32) << 20) | (steps as u32 & 0xffff);
    CommandPlan::Single(match family {
        Renoir => mp1(0x54, arg),
        Mobile | StrixPoint | StrixHalo => mp1(0x4B, arg),
        Raphael => psmu(0x06, arg),
        _ => return CommandPlan::Unsupported,
    })
}

pub fn plan_curve_gfx(family: CpuFamily, steps: i32) -> CommandPlan {
    use CpuFamily::*;
    let arg = encode_curve(steps);
    CommandPlan::Single(match family {
        Renoir => mp1(0x64, arg),
        Mobile | StrixHalo => psmu(0xB7, arg),
        _ => return CommandPlan::Unsupported,
    })
}

pub fn plan_thermal_limit(family: CpuFamily, celsius: i32) -> CommandPlan {
    use CpuFamily::*;
    let id = match family {
        Raven => 0x1F,
        Renoir | Mobile | StrixPoint | StrixHalo => 0x19,
        Matisse => 0x3E,
        Raphael => 0x3F,
        _ => return CommandPlan::Unsupported,
    };
    CommandPlan::Single(mp1(id, celsius as u32))
}

/// SetAllLimits always attempts STAPM, Fast and Slow in order, including Renoir follow-up PSMU requests.
pub fn plan_power_limits(
    family: CpuFamily,
    stapm_w: i32,
    fast_w: i32,
    slow_w: i32,
) -> [CommandPlan; 3] {
    use CpuFamily::*;
    let ids = match family {
        Raven => [0x1A, 0x1B, 0x1C],
        Renoir | Mobile | StrixPoint | StrixHalo => [0x14, 0x15, 0x16],
        Raphael => [0x4F, 0x3E, 0x5F],
        _ => {
            return [
                CommandPlan::Unsupported,
                CommandPlan::Unsupported,
                CommandPlan::Unsupported,
            ];
        }
    };
    let followups: [&[u32]; 3] = [&[0x31], &[0x32], &[0x33, 0x34]];
    let watts = [stapm_w, fast_w, slow_w];
    std::array::from_fn(|i| {
        let arg = (watts[i] as u32).wrapping_mul(1000);
        let first = mp1(ids[i], arg);
        if family == Renoir {
            CommandPlan::KeepFirstStatus {
                first,
                followups: followups[i].iter().map(|&id| psmu(id, arg)).collect(),
            }
        } else {
            CommandPlan::Single(first)
        }
    })
}

pub fn all_power_limits_ok(statuses: [SmuStatus; 3]) -> bool {
    statuses == [SmuStatus::OK; 3]
}

pub const MAILBOX_TIMEOUT_MS: u64 = 200;
pub const MAILBOX_MUTEX_TIMEOUT_MS: u64 = 5000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PollBackoff {
    Immediate,
    Yield,
    DelayMs(u64),
}

pub fn poll_backoff(spins: u32) -> PollBackoff {
    match spins {
        0..=32 => PollBackoff::Immediate,
        33..=256 => PollBackoff::Yield,
        _ => PollBackoff::DelayMs(1),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PollDecision {
    Continue,
    Ready(SmuStatus),
    Stop(SmuStatus),
}

pub fn mailbox_poll(elapsed_ms: u64, read: Option<u32>, before_command: bool) -> PollDecision {
    if elapsed_ms >= MAILBOX_TIMEOUT_MS || read.is_none() {
        return PollDecision::Stop(if before_command {
            SmuStatus::REJECTED_BUSY
        } else {
            SmuStatus::FAILED
        });
    }
    match read {
        Some(0) => PollDecision::Continue,
        Some(status) => PollDecision::Ready(if before_command {
            SmuStatus::OK
        } else {
            SmuStatus(status)
        }),
        None => unreachable!(),
    }
}

pub fn read_register(address: u32) -> ExecuteRequest {
    fixed_request("ioctl_read_smu_register", &[u64::from(address)], 1)
}

pub fn write_register(address: u32, value: u32) -> ExecuteRequest {
    fixed_request(
        "ioctl_write_smu_register",
        &[u64::from(address), u64::from(value)],
        0,
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MailboxLayout {
    addresses: MailboxAddresses,
    command: u32,
    arguments: [u32; 6],
}

impl MailboxLayout {
    pub fn new(addresses: MailboxAddresses, command: u32, args: &[u32]) -> Option<Self> {
        addresses.argument_base.checked_add(20)?;
        let mut arguments = [0; 6];
        let count = args.len().min(arguments.len());
        arguments[..count].copy_from_slice(&args[..count]);
        Some(Self {
            addresses,
            command,
            arguments,
        })
    }

    pub fn for_command(family: CpuFamily, command: SmuCommand) -> Option<Self> {
        Self::new(
            mailbox_addresses(family, command.mailbox)?,
            command.id,
            &[command.argument],
        )
    }

    /// The same response register is polled first for idle and then for completion.
    pub fn status_request(&self) -> ExecuteRequest {
        read_register(self.addresses.response)
    }

    /// Use these writes in order after idle. Stop when any write fails.
    pub fn writes(&self) -> [ExecuteRequest; 8] {
        std::array::from_fn(|index| match index {
            0 => write_register(self.addresses.response, 0),
            7 => write_register(self.addresses.command, self.command),
            _ => write_register(
                self.addresses.argument_base + (index as u32 - 1) * 4,
                self.arguments[index - 1],
            ),
        })
    }

    /// Read these values in order only after an OK response. Stop when any read fails.
    pub fn response_reads(&self) -> [ExecuteRequest; 6] {
        std::array::from_fn(|i| read_register(self.addresses.argument_base + i as u32 * 4))
    }
}

pub fn identity_requests() -> [ExecuteRequest; 2] {
    [
        fixed_request("ioctl_get_code_name", &[], 1),
        fixed_request("ioctl_get_smu_version", &[], 1),
    ]
}

pub fn decode_identity(cpu: Option<u64>, version: Option<u64>) -> (u32, u32) {
    (
        cpu.map_or(CpuCodeName::Undefined as u32, |word| word as u32),
        version.map_or(0, |word| word as u32),
    )
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PmTableStep {
    Resolve(ExecuteRequest),
    Update {
        request: ExecuteRequest,
        require_success: bool,
    },
    DelayMs(u64),
    Read(ExecuteRequest),
}

/// After Resolve succeeds, always issue two updates. Ignore the first result and stop if the second fails.
pub fn pm_table_steps() -> [PmTableStep; 6] {
    use PmTableStep::*;
    [
        Resolve(fixed_request("ioctl_resolve_pm_table", &[], 2)),
        Update {
            request: fixed_request("ioctl_update_pm_table", &[], 0),
            require_success: false,
        },
        DelayMs(100),
        Update {
            request: fixed_request("ioctl_update_pm_table", &[], 0),
            require_success: true,
        },
        DelayMs(200),
        Read(fixed_request("ioctl_read_pm_table", &[], 64)),
    ]
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PowerLimits {
    pub stapm_w: f32,
    pub fast_w: f32,
    pub slow_w: f32,
    pub tctl_c: f32,
    pub apu_slow_w: Option<f32>,
}

pub fn decode_power_limits(version: u32, bytes: &[u8]) -> Option<PowerLimits> {
    let get = |index: usize| {
        let start = index.checked_mul(4)?;
        let end = start.checked_add(4)?;
        Some(f32::from_le_bytes(bytes.get(start..end)?.try_into().ok()?))
    };
    let stapm_w = get(0)?;
    if stapm_w == 0.0 {
        return None;
    }
    let family = version >> 16;
    let tctl_index = match family {
        0x1E | 0x64 => 22,
        0x54 | 0x62 => 10,
        _ => 16,
    };
    Some(PowerLimits {
        stapm_w,
        fast_w: get(2)?,
        slow_w: get(4)?,
        tctl_c: get(tctl_index)?,
        apu_slow_w: if matches!(family, 0x1E | 0x54) {
            None
        } else {
            Some(get(6)?)
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn family_and_curve_routing() {
        use CpuFamily::*;
        assert_eq!(cpu_family(19), Mobile);
        assert_eq!(cpu_family(28), Raphael);
        assert_eq!(cpu_family(38), ShimadaPeak);
        assert_eq!(cpu_family(39), Unknown);
        assert!(advertises_tuning(39));
        assert!(!advertises_tuning(0xffff_ffff));
        let halo = plan_curve_all(StrixHalo, -40);
        assert_eq!(
            halo,
            CommandPlan::OnFailure {
                first: SmuCommand {
                    mailbox: Mailbox::Mp1,
                    id: 0x4c,
                    argument: 0xfffd8
                },
                fallback: SmuCommand {
                    mailbox: Mailbox::Psmu,
                    id: 0x5d,
                    argument: 0xfffd8
                },
            }
        );
        assert!(halo.next_after_first(SmuStatus::OK).is_empty());
        assert_eq!(halo.next_after_first(SmuStatus::UNKNOWN_CMD)[0].id, 0x5d);
        assert_eq!(
            halo.status(SmuStatus::REJECTED_BUSY, SmuStatus::OK),
            SmuStatus::OK
        );
        assert_eq!(
            plan_curve_per_core(Raphael, 13, -2),
            CommandPlan::Single(SmuCommand {
                mailbox: Mailbox::Psmu,
                id: 6,
                argument: 0x1050_fffe,
            })
        );
        assert_eq!(
            plan_curve_gfx(Mobile, 5),
            CommandPlan::Single(SmuCommand {
                mailbox: Mailbox::Psmu,
                id: 0xb7,
                argument: 0x100005,
            })
        );
        assert_eq!(plan_curve_gfx(StrixPoint, -1), CommandPlan::Unsupported);
        assert_eq!(
            plan_thermal_limit(Matisse, 96),
            CommandPlan::Single(SmuCommand {
                mailbox: Mailbox::Mp1,
                id: 0x3e,
                argument: 96,
            })
        );
    }

    #[test]
    fn all_power_limits_order_and_renoir_side_effect_status() {
        let [stapm, fast, slow] = plan_power_limits(CpuFamily::Renoir, 20, 35, 25);
        assert_eq!(
            stapm,
            CommandPlan::KeepFirstStatus {
                first: SmuCommand {
                    mailbox: Mailbox::Mp1,
                    id: 0x14,
                    argument: 20000
                },
                followups: vec![SmuCommand {
                    mailbox: Mailbox::Psmu,
                    id: 0x31,
                    argument: 20000
                }],
            }
        );
        assert_eq!(fast.next_after_first(SmuStatus::OK)[0].id, 0x32);
        assert_eq!(
            slow.next_after_first(SmuStatus::FAILED),
            &[
                SmuCommand {
                    mailbox: Mailbox::Psmu,
                    id: 0x33,
                    argument: 25000
                },
                SmuCommand {
                    mailbox: Mailbox::Psmu,
                    id: 0x34,
                    argument: 25000
                },
            ]
        );
        assert_eq!(
            slow.status(SmuStatus::FAILED, SmuStatus::OK),
            SmuStatus::FAILED
        );
        assert!(!all_power_limits_ok([
            SmuStatus::OK,
            SmuStatus::FAILED,
            SmuStatus::OK
        ]));
        let [_, _, slow] = plan_power_limits(CpuFamily::Raphael, 0, 0, -1);
        assert_eq!(
            slow,
            CommandPlan::Single(SmuCommand {
                mailbox: Mailbox::Mp1,
                id: 0x5f,
                argument: 0xffff_fc18
            })
        );
    }

    #[test]
    fn mailbox_exact_register_order_and_poll_boundaries() {
        let layout = MailboxLayout::for_command(
            CpuFamily::Mobile,
            SmuCommand {
                mailbox: Mailbox::Mp1,
                id: 0x19,
                argument: 96,
            },
        )
        .unwrap();
        let writes = layout.writes();
        assert_eq!(
            &writes[0].input[32..],
            &[0x78, 5, 0xb1, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]
        );
        assert_eq!(
            &writes[1].input[32..],
            &[0x98, 9, 0xb1, 3, 0, 0, 0, 0, 96, 0, 0, 0, 0, 0, 0, 0]
        );
        assert_eq!(
            &writes[2].input[32..],
            &[0x9c, 9, 0xb1, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]
        );
        assert_eq!(
            &writes[6].input[32..],
            &[0xac, 9, 0xb1, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]
        );
        assert_eq!(
            &writes[7].input[32..],
            &[0x28, 5, 0xb1, 3, 0, 0, 0, 0, 0x19, 0, 0, 0, 0, 0, 0, 0]
        );
        assert_eq!(
            &layout.response_reads()[5].input[32..],
            &[0xac, 9, 0xb1, 3, 0, 0, 0, 0]
        );
        assert_eq!(
            mailbox_addresses(CpuFamily::ShimadaPeak, Mailbox::Mp1),
            None
        );
        assert_eq!(
            mailbox_addresses(CpuFamily::ShimadaPeak, Mailbox::Psmu),
            Some(MailboxAddresses {
                command: 0x03b10924,
                response: 0x03b10970,
                argument_base: 0x03b10a40,
            })
        );
        assert_eq!(poll_backoff(32), PollBackoff::Immediate);
        assert_eq!(poll_backoff(33), PollBackoff::Yield);
        assert_eq!(poll_backoff(256), PollBackoff::Yield);
        assert_eq!(poll_backoff(257), PollBackoff::DelayMs(1));
        assert_eq!(mailbox_poll(199, Some(0), true), PollDecision::Continue);
        assert_eq!(
            mailbox_poll(199, Some(0xff), true),
            PollDecision::Ready(SmuStatus::OK)
        );
        assert_eq!(
            mailbox_poll(200, Some(1), true),
            PollDecision::Stop(SmuStatus::REJECTED_BUSY)
        );
        assert_eq!(
            mailbox_poll(0, None, false),
            PollDecision::Stop(SmuStatus::FAILED)
        );
        assert_eq!(
            mailbox_poll(0, Some(0x42), false),
            PollDecision::Ready(SmuStatus(0x42))
        );
    }

    #[test]
    fn pm_table_order_and_version_fallback() {
        let [resolve, first, before_second, second, before_read, read] = pm_table_steps();
        assert!(matches!(resolve, PmTableStep::Resolve(r) if r.output_bytes == 16));
        assert!(matches!(
            first,
            PmTableStep::Update {
                require_success: false,
                ..
            }
        ));
        assert_eq!(before_second, PmTableStep::DelayMs(100));
        assert!(matches!(
            second,
            PmTableStep::Update {
                require_success: true,
                ..
            }
        ));
        assert_eq!(before_read, PmTableStep::DelayMs(200));
        assert!(matches!(read, PmTableStep::Read(r) if r.output_bytes == 512));
        assert_eq!(
            decode_identity(None, Some(0x1_0000_0041)),
            (0xffff_ffff, 65)
        );
        assert_eq!(identity_requests()[0].output_bytes, 8);
        let mut bytes = [0; 92];
        for (offset, pattern) in [
            (0, [0, 0, 0xb0, 0x41]),
            (8, [0, 0, 0x20, 0x42]),
            (16, [0, 0, 0xf0, 0x41]),
            (24, [0, 0, 0x90, 0x41]),
            (40, [0, 0, 0xc0, 0x42]),
            (64, [0, 0, 0xb4, 0x42]),
            (88, [0, 0, 0xa0, 0x42]),
        ] {
            bytes[offset..offset + 4].copy_from_slice(&pattern);
        }
        assert_eq!(
            decode_power_limits(0xFF_1234, &bytes),
            Some(PowerLimits {
                stapm_w: 22.,
                fast_w: 40.,
                slow_w: 30.,
                tctl_c: 90.,
                apu_slow_w: Some(18.),
            })
        );
        assert_eq!(
            decode_power_limits(0x54_0000, &bytes).unwrap().apu_slow_w,
            None
        );
        assert_eq!(decode_power_limits(0x62_0000, &bytes).unwrap().tctl_c, 96.);
        assert_eq!(decode_power_limits(0x1e_0000, &bytes).unwrap().tctl_c, 80.);
        assert_eq!(decode_power_limits(0x64_0000, &bytes[..91]), None);
        assert_eq!(decode_power_limits(0x37_0000, &[0; 512]), None);
    }
}
