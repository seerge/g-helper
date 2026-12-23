//! `EtwFpsMonitor`：订阅 Windows 图形内核的 Present 事件，算前台程序的帧率。
//!
//! 需要管理员权限。Windows 10 的图形内核没有 Present_Info，改数 DXGI 的 Present 和内核的翻页。

use crate::dynamic_lighting::windows_build;
use crate::overlay_data::{flush_due, frame_rate};
use crate::snapshot::wide;
use std::collections::VecDeque;
use std::ptr::{null, null_mut};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{LazyLock, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::Duration;
use windows_sys::Win32::System::Diagnostics::Etw::{
    CONTROLTRACE_HANDLE, CloseTrace, ControlTraceW, ENABLE_TRACE_PARAMETERS,
    ENABLE_TRACE_PARAMETERS_VERSION_2, EVENT_CONTROL_CODE_DISABLE_PROVIDER,
    EVENT_CONTROL_CODE_ENABLE_PROVIDER, EVENT_FILTER_DESCRIPTOR, EVENT_FILTER_TYPE_EVENT_ID,
    EVENT_RECORD, EVENT_TRACE_CONTROL_FLUSH, EVENT_TRACE_CONTROL_STOP, EVENT_TRACE_LOGFILEW,
    EVENT_TRACE_PROPERTIES, EVENT_TRACE_REAL_TIME_MODE, EnableTraceEx2, OpenTraceW,
    PROCESS_TRACE_MODE_EVENT_RECORD, PROCESS_TRACE_MODE_RAW_TIMESTAMP,
    PROCESS_TRACE_MODE_REAL_TIME, PROCESSTRACE_HANDLE, ProcessTrace, StartTraceW,
    TRACE_LEVEL_INFORMATION, WNODE_FLAG_TRACED_GUID,
};
use windows_sys::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows_sys::core::GUID;

const SESSION: &str = "AsusLaptopControlFps";
const DXGKRNL: GUID = GUID::from_u128(0x802ec45a_1e99_4b83_9920_87c98277ba9d);
const DXGI: GUID = GUID::from_u128(0xca11c036_0102_4a2d_a6ad_f03cfed5d3c9);
/// Windows 10 翻页事件的关键字，以及 Flip_Start 的 Task 和 Opcode。
const FLIP_KEYWORD: u64 = 0x0400_0000_0000;
const FLIP: (u16, u8) = (14, 1);
/// `IsWin10`。
static WIN10: LazyLock<bool> = LazyLock::new(|| windows_build() < 22000);

/// 每帧一次的事件：提供者、事件号和关键字。
fn present() -> (&'static GUID, u16, u64) {
    if *WIN10 {
        (&DXGI, 42, 0)
    } else {
        // Present_Info：每种图形 API 都有。
        (&DXGKRNL, 184, 0x0800_0000)
    }
}
/// 一秒的帧，最多到 360 帧。
const WINDOW: usize = 360;
/// `FlushIntervalMs`：内核自己大约每秒才交出一次事件。
const FLUSH_INTERVAL: Duration = Duration::from_millis(200);

struct Frames {
    process: u32,
    times: VecDeque<i64>,
    /// 这个程序有 DXGI 的事件，不再数翻页。
    dxgi: bool,
}

static FRAMES: Mutex<Frames> = Mutex::new(Frames {
    process: 0,
    times: VecDeque::new(),
    dxgi: false,
});

fn frames() -> MutexGuard<'static, Frames> {
    FRAMES.lock().unwrap_or_else(|error| error.into_inner())
}

/// `SampleFps`，连同当前计数和每秒的计数。
fn sample() -> (f64, i64, i64) {
    let (mut now, mut frequency) = (0, 0);
    let mut frames = frames();
    unsafe {
        QueryPerformanceCounter(&mut now);
        QueryPerformanceFrequency(&mut frequency);
    }
    let frequency = frequency.max(1);
    let rate = frame_rate(frames.times.make_contiguous(), now, frequency);
    (rate, now, frequency)
}

/// `_flushTimer`：游戏在渲染时每 200 毫秒让内核交出事件，否则每秒一次。
/// 前台是桌面程序时没有事件可取，一直等到换程序，不占 CPU；`wake` 断开时结束。
fn flush(session: CONTROLTRACE_HANDLE, wake: &Receiver<()>) {
    let mut last = 0;
    loop {
        // 先看目标再等：之后的更换会留在 `wake` 里，不会错过。
        if frames().process == 0 {
            if wake.recv().is_err() {
                return;
            }
            continue;
        }
        match wake.recv_timeout(FLUSH_INTERVAL) {
            Ok(()) => continue,
            Err(RecvTimeoutError::Disconnected) => return,
            Err(RecvTimeoutError::Timeout) => {}
        }
        let (rate, now, frequency) = sample();
        if flush_due(rate, now - last, frequency) {
            last = now;
            control(session, EVENT_TRACE_CONTROL_FLUSH);
        }
    }
}

fn control(session: CONTROLTRACE_HANDLE, code: u32) {
    let mut settings = properties();
    unsafe { ControlTraceW(session, null_mut(), &mut settings.trace, code) };
}

/// 会话属性后面要留出名称的位置。
#[repr(C)]
struct Properties {
    trace: EVENT_TRACE_PROPERTIES,
    name: [u16; 128],
}

fn properties() -> Properties {
    let mut trace = EVENT_TRACE_PROPERTIES::default();
    trace.Wnode.BufferSize = size_of::<Properties>() as u32;
    trace.Wnode.Flags = WNODE_FLAG_TRACED_GUID;
    trace.Wnode.ClientContext = 1; // QPC
    trace.LogFileMode = EVENT_TRACE_REAL_TIME_MODE;
    trace.LoggerNameOffset = size_of::<EVENT_TRACE_PROPERTIES>() as u32;
    trace.BufferSize = 8;
    trace.MinimumBuffers = 8;
    trace.MaximumBuffers = 16;
    Properties {
        trace,
        name: [0; 128],
    }
}

unsafe extern "system" fn record(event: *mut EVENT_RECORD) {
    // SAFETY: ProcessTrace 在回调期间保证指针有效。
    let header = unsafe { &(*event).EventHeader };
    let from = |provider: &GUID| {
        let id = &header.ProviderId;
        (id.data1, id.data2, id.data3, id.data4)
            == (
                provider.data1,
                provider.data2,
                provider.data3,
                provider.data4,
            )
    };
    let descriptor = &header.EventDescriptor;
    let flip = *WIN10 && from(&DXGKRNL) && (descriptor.Task, descriptor.Opcode) == FLIP;
    let (provider, id, _) = present();
    if !flip && (!from(provider) || descriptor.Id != id) {
        return;
    }
    let mut frames = frames();
    if frames.process != 0 && frames.process == header.ProcessId {
        if flip && frames.dxgi {
            return;
        }
        frames.dxgi |= !flip;
        if frames.times.len() == WINDOW {
            frames.times.pop_front();
        }
        frames.times.push_back(header.TimeStamp);
    }
}

pub struct FpsMonitor {
    session: CONTROLTRACE_HANDLE,
    trace: PROCESSTRACE_HANDLE,
    wake: Option<Sender<()>>,
    flusher: Option<JoinHandle<()>>,
    /// `_fpsTask`：读事件的线程结束时断开。
    pub ended: Option<Receiver<()>>,
}

impl FpsMonitor {
    pub fn start() -> Result<Self, String> {
        let name = wide(SESSION);
        let mut session = CONTROLTRACE_HANDLE::default();
        unsafe {
            // 上次没有正常退出时会留下同名会话。
            let mut stale = properties();
            ControlTraceW(
                CONTROLTRACE_HANDLE::default(),
                name.as_ptr(),
                &mut stale.trace,
                EVENT_TRACE_CONTROL_STOP,
            );
            let mut settings = properties();
            let status = StartTraceW(&mut session, name.as_ptr(), &mut settings.trace);
            if status != 0 {
                return Err(format!("StartTrace: {status}"));
            }
            let mut frames = frames();
            // `_targetPid = -1`：还没有目标，但不是暂停。
            (frames.process, frames.dxgi) = (u32::MAX, false);
            frames.times.clear();
            drop(frames);
            let mut monitor = Self {
                session,
                trace: PROCESSTRACE_HANDLE { Value: u64::MAX },
                wake: None,
                flusher: None,
                ended: None,
            };
            monitor.enable()?;
            let mut log = EVENT_TRACE_LOGFILEW {
                LoggerName: name.as_ptr().cast_mut(),
                ..Default::default()
            };
            log.Anonymous1.ProcessTraceMode = PROCESS_TRACE_MODE_REAL_TIME
                | PROCESS_TRACE_MODE_EVENT_RECORD
                | PROCESS_TRACE_MODE_RAW_TIMESTAMP;
            log.Anonymous2.EventRecordCallback = Some(record);
            let trace = OpenTraceW(&mut log);
            if trace.Value == u64::MAX {
                return Err(String::from("OpenTrace failed"));
            }
            monitor.trace = trace;
            let (wake, woken) = channel();
            monitor.wake = Some(wake);
            monitor.flusher = Some(std::thread::spawn(move || flush(session, &woken)));
            // 阻塞到 CloseTrace。
            let (running, ended) = channel::<()>();
            monitor.ended = Some(ended);
            std::thread::spawn(move || {
                ProcessTrace(&trace, 1, null_mut(), null_mut());
                drop(running);
            });
            Ok(monitor)
        }
    }

    /// `EnableProvider`：先只要那一个事件；系统不接受过滤条件时全部接收，由回调挑选。
    fn enable(&self) -> Result<(), String> {
        let (provider, id, keyword) = present();
        let level = TRACE_LEVEL_INFORMATION as u8;
        let enable = |provider: *const GUID, keyword, parameters| unsafe {
            let code = EVENT_CONTROL_CODE_ENABLE_PROVIDER;
            EnableTraceEx2(
                self.session,
                provider,
                code,
                level,
                keyword,
                0,
                0,
                parameters,
            )
        };
        if *WIN10 {
            enable(&DXGKRNL, FLIP_KEYWORD, null());
        }
        // EVENT_FILTER_EVENT_ID：FilterIn、Reserved、Count、Events[1]。
        let filter: [u16; 3] = [1, 1, id];
        let mut descriptor = EVENT_FILTER_DESCRIPTOR {
            Ptr: filter.as_ptr() as u64,
            Size: size_of_val(&filter) as u32,
            Type: EVENT_FILTER_TYPE_EVENT_ID,
        };
        let parameters = ENABLE_TRACE_PARAMETERS {
            Version: ENABLE_TRACE_PARAMETERS_VERSION_2,
            EnableFilterDesc: &mut descriptor,
            FilterDescCount: 1,
            ..Default::default()
        };
        if enable(provider, keyword, &parameters) == 0 {
            return Ok(());
        }
        match enable(provider, keyword, null()) {
            0 => Ok(()),
            status => Err(format!("EnableTraceEx2: {status}")),
        }
    }

    /// 0 表示不计帧，同时让系统停止送事件。
    pub fn watch(&self, process: u32) {
        let paused = {
            let mut frames = frames();
            if frames.process == process {
                return;
            }
            let paused = frames.process == 0;
            frames.process = process;
            frames.times.clear();
            frames.dxgi = false;
            paused
        };
        if let Some(wake) = &self.wake {
            let _ = wake.send(());
        }
        if process == 0 {
            let code = EVENT_CONTROL_CODE_DISABLE_PROVIDER;
            unsafe { EnableTraceEx2(self.session, present().0, code, 0, 0, 0, 0, null()) };
        } else if paused && let Err(error) = self.enable() {
            crate::journal::write(&format!("overlay frame rate: {error}"));
        }
    }

    /// 最近一秒的平均帧率。
    pub fn sample(&self) -> i32 {
        sample().0.round() as i32
    }
}

impl Drop for FpsMonitor {
    fn drop(&mut self) {
        // 先等取事件的线程结束，免得它用到已经关闭的会话。
        self.wake = None;
        if let Some(flusher) = self.flusher.take() {
            let _ = flusher.join();
        }
        control(self.session, EVENT_TRACE_CONTROL_STOP);
        if self.trace.Value != u64::MAX {
            unsafe { CloseTrace(self.trace) };
        }
    }
}
