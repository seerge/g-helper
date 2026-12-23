//! Pure GPU and CPU logic from the fixed G-Helper ddece35f5cb3 source.
//!
//! - `app/Gpu/AMD/AmdGpuControl.cs` and `AmdAdl2.cs` cover PMLog, legacy
//!   readings, VRAM, adapter matching, VariBright, SCE and frame-rate parameters.
//! - `app/Gpu/NVidia/{NvidiaGpuControl,NvidiaSmi,NvmlHelper}.cs` cover monitoring,
//!   caching, clock offsets and limits, and default power values.
//! - `app/Gpu/IntelVram.cs` covers FindKey, Init and SetIndex.
//!   `app/Pawn/IntelMsr.cs` covers RAPL energy and package power.
//! - `app/Pawn/{PawnIOWrapper,CpuInfo,RyzenSmu}.cs` cover Execute, CPU detection,
//!   mailbox routing, command routing and PM tables.
//!
//! States and requests describe caller-provided observations and subsequent
//! decisions. The scope excludes drivers, system calls, registry access,
//! processes, UI, asynchronous execution and firmware binaries. Mode switching
//! belongs to other modules.

#![forbid(unsafe_code)]

pub mod amd;
pub mod intel;
pub mod nvapi;
pub mod nvidia;
pub mod pawn;
pub mod smu;
