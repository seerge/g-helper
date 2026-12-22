//! `EtwFpsMonitor`：订阅 Windows 图形内核的 Present 事件，算前台程序的帧率。
//!
//! 需要管理员权限。只实现了源码的 Windows 11 分支；Windows 10 用的是另一组事件。

use crate::overlay_data::frame_rate;
use crate::snapshot::wide;
use std::collections::VecDeque;
use std::ptr::null_mut;
use std::sync::Mutex;
use windows_sys::Win32::System::Diagnostics::Etw::{
    CONTROLTRACE_HANDLE, CloseTrace, ControlTraceW, ENABLE_TRACE_PARAMETERS,
    ENABLE_TRACE_PARAMETERS_VERSION_2, EVENT_CONTROL_CODE_ENABLE_PROVIDER, EVENT_FILTER_DESCRIPTOR,
    EVENT_FILTER_TYPE_EVENT_ID, EVENT_RECORD, EVENT_TRACE_CONTROL_FLUSH, EVENT_TRACE_CONTROL_STOP,
    EVENT_TRACE_LOGFILEW, EVENT_TRACE_PROPERTIES, EVENT_TRACE_REAL_TIME_MODE, EnableTraceEx2,
    OpenTraceW, PROCESS_TRACE_MODE_EVENT_RECORD, PROCESS_TRACE_MODE_RAW_TIMESTAMP,
    PROCESS_TRACE_MODE_REAL_TIME, PROCESSTRACE_HANDLE, ProcessTrace, StartTraceW,
    TRACE_LEVEL_INFORMATION, WNODE_FLAG_TRACED_GUID,
};
use windows_sys::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows_sys::core::GUID;

const SESSION: &str = "AsusLaptopControlFps";
const DXGKRNL: GUID = GUID::from_u128(0x802ec45a_1e99_4b83_9920_87c98277ba9d);
/// Present_Info：每种图形 API 每帧一次。
const PRESENT_INFO: u16 = 184;
const PRESENT_KEYWORD: u64 = 0x0800_0000;
/// 一秒的帧，最多到 360 帧。
const WINDOW: usize = 361;

struct Frames {
    process: u32,
    times: VecDeque<i64>,
}

static FRAMES: Mutex<Frames> = Mutex::new(Frames {
    process: 0,
    times: VecDeque::new(),
});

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
    if header.EventDescriptor.Id != PRESENT_INFO {
        return;
    }
    let mut frames = FRAMES.lock().unwrap_or_else(|error| error.into_inner());
    if frames.process != 0 && frames.process == header.ProcessId {
        if frames.times.len() == WINDOW {
            frames.times.pop_front();
        }
        frames.times.push_back(header.TimeStamp);
    }
}

pub struct FpsMonitor {
    session: CONTROLTRACE_HANDLE,
    trace: PROCESSTRACE_HANDLE,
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
            let mut monitor = Self {
                session,
                trace: PROCESSTRACE_HANDLE { Value: u64::MAX },
            };
            // EVENT_FILTER_EVENT_ID：FilterIn、Reserved、Count、Events[1]。
            let filter: [u16; 3] = [1, 1, PRESENT_INFO];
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
            let status = EnableTraceEx2(
                session,
                &DXGKRNL,
                EVENT_CONTROL_CODE_ENABLE_PROVIDER,
                TRACE_LEVEL_INFORMATION as u8,
                PRESENT_KEYWORD,
                0,
                0,
                &parameters,
            );
            if status != 0 {
                return Err(format!("EnableTraceEx2: {status}"));
            }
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
            // 阻塞到 CloseTrace。
            std::thread::spawn(move || ProcessTrace(&trace, 1, null_mut(), null_mut()));
            Ok(monitor)
        }
    }

    /// 0 表示不计帧。
    pub fn watch(&self, process: u32) {
        let mut frames = FRAMES.lock().unwrap_or_else(|error| error.into_inner());
        if frames.process != process {
            frames.process = process;
            frames.times.clear();
        }
    }

    /// 最近一秒的平均帧率。先让内核交出缓冲区里的事件，供下次读取。
    pub fn sample(&self) -> i32 {
        let (mut now, mut frequency) = (0, 0);
        let rate = {
            let mut frames = FRAMES.lock().unwrap_or_else(|error| error.into_inner());
            unsafe {
                QueryPerformanceCounter(&mut now);
                QueryPerformanceFrequency(&mut frequency);
            }
            frame_rate(frames.times.make_contiguous(), now, frequency.max(1))
        };
        self.control(EVENT_TRACE_CONTROL_FLUSH);
        rate.round() as i32
    }

    fn control(&self, code: u32) {
        let mut settings = properties();
        unsafe { ControlTraceW(self.session, null_mut(), &mut settings.trace, code) };
    }
}

impl Drop for FpsMonitor {
    fn drop(&mut self) {
        self.control(EVENT_TRACE_CONTROL_STOP);
        if self.trace.Value != u64::MAX {
            unsafe { CloseTrace(self.trace) };
        }
    }
}
