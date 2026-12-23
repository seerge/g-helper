//! `AudioVisualizer`：录下系统正在播放的声音，算出频谱，供随音乐变化的灯效使用。
//!
//! 有人订阅时才开线程录音，全部退订后线程结束。

#[cfg(windows)]
pub use capture::{subscribe, unsubscribe};

/// `AudioLevels.Update` 用的时间，毫秒。
#[cfg_attr(not(windows), allow(dead_code))]
pub fn now_ms() -> i64 {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    since.map_or(0, |time| time.as_millis() as i64)
}

/// `FftSharp.Pad.ZeroPad`、`FFT.Forward` 和 `FFT.Magnitude`：补零到二的幂，取正频率的幅度。
/// 只有几十个点，直接计算即可。
#[cfg_attr(not(windows), allow(dead_code))]
fn magnitudes(samples: &[f64]) -> Vec<f64> {
    let length = samples.len().next_power_of_two();
    (0..=length / 2)
        .map(|bin| {
            let step = -std::f64::consts::TAU * bin as f64 / length as f64;
            let (re, im) =
                samples
                    .iter()
                    .enumerate()
                    .fold((0., 0.), |(re, im), (index, sample)| {
                        let (sin, cos) = (step * index as f64).sin_cos();
                        (re + sample * cos, im + sample * sin)
                    });
            let double = if bin == 0 { 1. } else { 2. };
            double * f64::hypot(re, im) / length as f64
        })
        .collect()
}

#[cfg(windows)]
mod capture {
    use super::magnitudes;
    use crate::journal;
    use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
    use std::time::{Duration, Instant};
    use windows::Win32::Media::Audio::{
        AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK,
        IAudioCaptureClient, IAudioClient, IMMDeviceEnumerator, MMDeviceEnumerator, WAVEFORMATEX,
        eConsole, eRender,
    };
    use windows::Win32::System::Com::{
        CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
        CoUninitialize,
    };

    type Listener = Arc<dyn Fn(&[f64]) + Send + Sync>;

    struct Shared {
        listeners: Vec<(&'static str, Listener)>,
        /// 每次开始或停止加一；录音线程看到编号变了就结束。
        run: u64,
    }

    static SHARED: Mutex<Shared> = Mutex::new(Shared {
        listeners: Vec::new(),
        run: 0,
    });

    /// `audioBufferMillisecondsLength`。
    const BUFFER_MS: i64 = 100;
    const DEVICE_CHECK: Duration = Duration::from_secs(1);

    fn shared() -> MutexGuard<'static, Shared> {
        SHARED.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn subscribe(name: &'static str, listener: impl Fn(&[f64]) + Send + Sync + 'static) {
        let mut shared = shared();
        if shared.listeners.iter().any(|(known, _)| *known == name) {
            return;
        }
        shared.listeners.push((name, Arc::new(listener)));
        if shared.listeners.len() == 1 {
            shared.run += 1;
            let run = shared.run;
            std::thread::spawn(move || record(run));
        }
    }

    pub fn unsubscribe(name: &str) {
        let mut shared = shared();
        let before = shared.listeners.len();
        shared.listeners.retain(|(known, _)| *known != name);
        if before > 0 && shared.listeners.is_empty() {
            shared.run += 1;
        }
    }

    fn record(run: u64) {
        let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let mut reported = false;
        while shared().run == run {
            match unsafe { listen(run) } {
                // `OnDefaultDeviceChanged`：换了输出设备，等一下再接上新的。
                Ok(()) => std::thread::sleep(Duration::from_millis(50)),
                Err(error) => {
                    if !std::mem::replace(&mut reported, true) {
                        journal::write(&format!("audio capture: {error}"));
                    }
                    std::thread::sleep(DEVICE_CHECK);
                }
            }
        }
        if com.is_ok() {
            unsafe { CoUninitialize() };
        }
    }

    unsafe fn default_output(
        devices: &IMMDeviceEnumerator,
    ) -> windows::core::Result<(windows::Win32::Media::Audio::IMMDevice, String)> {
        unsafe {
            let device = devices.GetDefaultAudioEndpoint(eRender, eConsole)?;
            let id = device.GetId()?;
            let name = id.to_string().unwrap_or_default();
            CoTaskMemFree(Some(id.0.cast()));
            Ok((device, name))
        }
    }

    /// 混音格式里一个声道的样本。
    #[derive(Clone, Copy)]
    enum Sample {
        Float,
        Int16,
        Int32,
        Other,
    }

    unsafe fn sample_kind(format: *const WAVEFORMATEX) -> Sample {
        const PCM: u32 = 1;
        const FLOAT: u32 = 3;
        const EXTENSIBLE: u32 = 0xfffe;
        /// `WAVEFORMATEXTENSIBLE.SubFormat` 的位置，开头四个字节就是格式编号。
        const SUB_FORMAT: usize = 24;
        unsafe {
            let tag = u32::from((*format).wFormatTag);
            let tag = if tag == EXTENSIBLE {
                format.byte_add(SUB_FORMAT).cast::<u32>().read_unaligned()
            } else {
                tag
            };
            match (tag, (*format).wBitsPerSample) {
                (FLOAT, 32) => Sample::Float,
                (PCM, 16) => Sample::Int16,
                (PCM, 32) => Sample::Int32,
                _ => Sample::Other,
            }
        }
    }

    /// 录到换了默认输出设备或不再需要为止。
    unsafe fn listen(run: u64) -> windows::core::Result<()> {
        unsafe {
            let devices: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let (device, id) = default_output(&devices)?;
            let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
            let format = client.GetMixFormat()?;
            let kind = sample_kind(format);
            let rate = (*format).nSamplesPerSec;
            let stride = usize::from((*format).nBlockAlign);
            let started = client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_LOOPBACK,
                BUFFER_MS * 10_000,
                0,
                format,
                None,
            );
            CoTaskMemFree(Some(format.cast_const().cast()));
            started?;
            let frames = client.GetBufferSize()?;
            let capture: IAudioCaptureClient = client.GetService()?;
            client.Start()?;
            let wait = Duration::from_millis(u64::from(frames) * 1000 / u64::from(rate) / 2);
            let mut samples = vec![0f64; (rate / 1000) as usize];
            let mut checked = Instant::now();
            loop {
                std::thread::sleep(wait);
                let listeners: Vec<Listener> = {
                    let shared = shared();
                    if shared.run != run {
                        break;
                    }
                    let listeners = shared.listeners.iter();
                    listeners
                        .map(|(_, listener)| Arc::clone(listener))
                        .collect()
                };
                if checked.elapsed() >= DEVICE_CHECK {
                    checked = Instant::now();
                    if default_output(&devices)?.1 != id {
                        break;
                    }
                }
                // 只用这一批最前面的一毫秒；没有声音送来时沿用上一批。
                let mut filled = 0;
                while capture.GetNextPacketSize()? > 0 {
                    let (mut data, mut count, mut flags) = (std::ptr::null_mut(), 0, 0);
                    capture.GetBuffer(&mut data, &mut count, &mut flags, None, None)?;
                    let silent = flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0;
                    for index in 0..(count as usize).min(samples.len() - filled) {
                        let at = data.add(index * stride);
                        samples[filled + index] = match kind {
                            _ if silent => 0.,
                            Sample::Float => f64::from(at.cast::<f32>().read_unaligned()),
                            Sample::Int16 => f64::from(at.cast::<i16>().read_unaligned()),
                            Sample::Int32 => f64::from(at.cast::<i32>().read_unaligned()),
                            Sample::Other => 0.,
                        };
                    }
                    filled = (filled + count as usize).min(samples.len());
                    capture.ReleaseBuffer(count)?;
                }
                let magnitudes = magnitudes(&samples);
                for listener in listeners {
                    listener(&magnitudes);
                }
            }
            client.Stop()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::magnitudes;

    #[test]
    fn a_pure_tone_lands_in_its_own_bin() {
        let tone: Vec<f64> = (0..64)
            .map(|index| (std::f64::consts::TAU * 5. * index as f64 / 64.).sin())
            .collect();
        let found = magnitudes(&tone);
        assert_eq!(found.len(), 33);
        assert!((found[5] - 1.).abs() < 1e-9 && found[6] < 1e-9);
        // 48 kHz 时是 48 个样本，补零到 64。
        assert_eq!(magnitudes(&[1.; 48]).len(), 33);
        assert!((magnitudes(&[1.; 48])[0] - 0.75).abs() < 1e-9);
    }
}
