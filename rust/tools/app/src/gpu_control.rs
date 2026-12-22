//! `GPUModeControl.cs` 里不分显卡厂商的部分：放开显卡的程序库、停止使用独显的程序、
//! 睡眠时不切换，以及显卡找到之后补写的频率。

use crate::control::Control;
use crate::snapshot::Reader;
use crate::{amd_gpu, services};
use asus_acpi::{DeviceId, dsts_external_display_connected, open_read_only};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{OnceLock, PoisonError};
use std::time::{Duration, Instant};

const FREE: u8 = 0;
const REQUESTED: u8 = 1;
const RELEASED: u8 = 2;
/// 等读取线程放开程序库的上限；它可能正在读一轮传感器。
const RELEASE_WAIT: Duration = Duration::from_secs(2);

#[derive(Default)]
pub struct GpuControl {
    /// 找到过独显，NVIDIA 或 AMD（`GpuControl.IsValid`）。
    found: AtomicBool,
    /// 要求读取线程放开显卡的程序库；它们只能由那个线程卸载。
    hold: AtomicU8,
    reader: OnceLock<Sender<()>>,
    /// `GPUModeControl.suspended`。
    pub suspended: AtomicBool,
    /// 找到显卡之后写一次当前模式的频率（`SetGPUClocks`）。
    clocks_due: AtomicBool,
}

impl Control {
    pub fn attach_reader(&self, reader: Sender<()>) {
        let _ = self.gpu.reader.set(reader);
    }

    /// `AppConfig.NoGpu`。
    pub fn no_gpu(&self) -> bool {
        asus_planner::gpu::no_gpu(&self.model, self.is("no_gpu"))
    }

    /// 有可用的独显，不分厂商。
    pub fn gpu_found(&self) -> bool {
        self.gpu.found.load(Ordering::Acquire)
    }

    pub fn note_gpu(&self, reader: &mut Reader) {
        let nvidia = reader.nvidia_loaded();
        let amd = reader.amd_name();
        self.nvidia.store(nvidia, Ordering::Release);
        self.gpu
            .found
            .store(nvidia || amd.is_some(), Ordering::Release);
        // `RecreateGpuControl`：外接的 6850M 要用另一种开启方式。
        if amd.is_some_and(|name| name.contains("6850M")) && !self.is("xgm_special") {
            self.set_option("xgm_special", 1);
        }
        if self.gpu_found() && self.gpu.clocks_due.swap(false, Ordering::AcqRel) {
            self.write_mode_clocks();
        }
    }

    /// `DisposeGpuControl`：切到节能之前放开显卡，读取线程做完才返回。
    /// 之后不再加载，直到 `free_gpu`。
    pub(crate) fn hold_gpu(&self) {
        let Some(reader) = self.gpu.reader.get() else {
            return;
        };
        self.gpu.hold.store(REQUESTED, Ordering::Release);
        let _ = reader.send(());
        let start = Instant::now();
        while self.gpu.hold.load(Ordering::Acquire) != RELEASED && start.elapsed() < RELEASE_WAIT {
            std::thread::sleep(Duration::from_millis(10));
        }
        self.nvidia.store(false, Ordering::Release);
        self.gpu.found.store(false, Ordering::Release);
    }

    pub(crate) fn free_gpu(&self) {
        self.gpu.hold.store(FREE, Ordering::Release);
        if let Some(reader) = self.gpu.reader.get() {
            let _ = reader.send(());
        }
    }

    /// 由读取线程每轮开头调用；返回真时这一轮不能加载显卡的程序库。
    pub fn gpu_held(&self, reader: &mut Reader) -> bool {
        let held = self.gpu.hold.load(Ordering::Acquire) != FREE;
        reader.hold_gpu(held);
        // 刚才还没有要求放开时，留到下一轮再答复：这一轮还没有卸载。
        if held {
            // `hold_gpu` 等不及时，这一轮之前的读取可能又记成有显卡。
            self.nvidia.store(false, Ordering::Release);
            self.gpu.found.store(false, Ordering::Release);
            // 期间已经放开时不改回去。
            let _ = self.gpu.hold.compare_exchange(
                REQUESTED,
                RELEASED,
                Ordering::AcqRel,
                Ordering::Acquire,
            );
        }
        held
    }

    /// `GpuControl.KillGPUApps` 要关的程序：进程号和名称。
    pub fn gpu_programs(&self) -> Vec<(u32, String)> {
        if self.has_clocks() {
            return services::gpu_programs();
        }
        if !self.gpu_found() {
            return Vec::new();
        }
        let names = amd_gpu::programs();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        services::named(&names)
    }

    /// `ButtonStopGPU_Click`：直接结束，与源码相同；关掉了几个写进记录。
    pub fn stop_gpu_programs(&self) -> Result<(), String> {
        let programs = self.gpu_programs();
        services::stop_programs(&programs);
        for (pid, name) in programs {
            crate::journal::write(&format!("GPU app stopped: {name} ({pid})"));
        }
        Ok(())
    }

    /// `IsExternalDisplayConnected`：固件报告的接在独显上的屏幕。
    pub fn gpu_display_connected(&self) -> bool {
        open_read_only()
            .ok()
            .and_then(|backend| {
                asus_acpi::ReadOnlyAcpi::read_dsts(&backend, DeviceId::GPU_DISPLAY_CONNECT).ok()
            })
            .and_then(|bytes| dsts_external_display_connected(&bytes).ok())
            .unwrap_or(false)
    }

    /// `SetGPUEco` 结束后不重新套用模式时只写频率；显卡还没找到就等找到再写。
    pub fn write_clocks_after_eco(&self) {
        if self.gpu_found() {
            self.write_mode_clocks();
        } else if self.gpu_search_wait().is_some() {
            self.gpu.clocks_due.store(true, Ordering::Release);
        }
    }

    /// `SetGPUClocks(false)`：没有设置过或不是 NVIDIA 时没有要写的。
    fn write_mode_clocks(&self) {
        // 等正在套用的模式写完，不与它同时写。
        let _turn = self.applying.lock().unwrap_or_else(PoisonError::into_inner);
        let settings = self.settings();
        let set = settings.clocks.is_some() || settings.clock_limit.is_some();
        if set
            && self.has_clocks()
            && let Err(error) = self
                .gate()
                .and_then(|()| self.write_clocks(&settings, false))
        {
            crate::journal::write(&format!("GPU clocks: {error}"));
        }
    }
}
