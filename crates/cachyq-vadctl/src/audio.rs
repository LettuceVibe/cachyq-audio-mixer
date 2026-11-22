//! The test player and recorder of chapter 90 §9.2, and a list of the audio
//! endpoints Windows knows, all through the documented Core Audio interfaces.

use std::time::{Duration, Instant};
use windows::core::{Result, PCWSTR};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::{
    eCapture, eRender, EDataFlow, IAudioCaptureClient, IAudioClient, IAudioClient3, IAudioRenderClient, IMMDevice,
    IMMDeviceEnumerator, MMDeviceEnumerator, AUDCLNT_SHAREMODE_EXCLUSIVE, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_EVENTCALLBACK, DEVICE_STATE, DEVICE_STATEMASK_ALL,
    DEVICE_STATE_ACTIVE, DEVICE_STATE_DISABLED, DEVICE_STATE_NOTPRESENT, DEVICE_STATE_UNPLUGGED,
};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_ALL, COINIT_MULTITHREADED, STGM_READ};
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};

#[derive(Debug, Clone)]
pub struct EndpointInfo {
    pub render: bool,
    pub state: &'static str,
    pub id: String,
    pub name: String,
}

fn state_name(state: DEVICE_STATE) -> &'static str {
    match state {
        DEVICE_STATE_ACTIVE => "active",
        DEVICE_STATE_DISABLED => "disabled",
        DEVICE_STATE_NOTPRESENT => "notpresent",
        DEVICE_STATE_UNPLUGGED => "unplugged",
        _ => "?",
    }
}

fn enumerator() -> Result<IMMDeviceEnumerator> {
    unsafe {
        // A second initialisation on the same thread only reports that.
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
    }
}

fn describe(device: &IMMDevice, flow: EDataFlow) -> Result<EndpointInfo> {
    unsafe {
        let raw = device.GetId()?;
        let id = raw.to_string().unwrap_or_default();
        CoTaskMemFree(Some(raw.0 as *const _));
        let state = device.GetState()?;
        let name = device
            .OpenPropertyStore(STGM_READ)
            .and_then(|store| store.GetValue(&PKEY_Device_FriendlyName))
            .map(|value| value.to_string())
            .unwrap_or_default();
        Ok(EndpointInfo { render: flow == eRender, state: state_name(state), id, name })
    }
}

/// Every endpoint in every state, with the device object of each.
fn all() -> Result<Vec<(EndpointInfo, IMMDevice)>> {
    let enumerator = enumerator()?;
    let mut found = Vec::new();
    for flow in [eRender, eCapture] {
        unsafe {
            let devices = enumerator.EnumAudioEndpoints(flow, DEVICE_STATE(DEVICE_STATEMASK_ALL))?;
            for i in 0..devices.GetCount()? {
                let device = devices.Item(i)?;
                found.push((describe(&device, flow)?, device));
            }
        }
    }
    Ok(found)
}

pub fn list() -> Result<Vec<EndpointInfo>> {
    Ok(all()?.into_iter().map(|(info, _)| info).collect())
}

/// The active endpoint whose id is `what` or whose name contains it.
pub fn find_active(what: &str) -> Result<Option<(EndpointInfo, IMMDevice)>> {
    Ok(all()?.into_iter().find(|(info, _)| info.state == "active" && (info.id == what || info.name.contains(what))))
}

/// Waits until such an endpoint is active. Returns how long that took.
pub fn wait_active(what: &str, limit: Duration) -> Option<Duration> {
    let start = Instant::now();
    loop {
        if matches!(find_active(what), Ok(Some(_))) {
            return Some(start.elapsed());
        }
        if start.elapsed() > limit {
            return None;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Waits until no such endpoint is active.
pub fn wait_inactive(what: &str, limit: Duration) -> Option<Duration> {
    let start = Instant::now();
    loop {
        if matches!(find_active(what), Ok(None)) {
            return Some(start.elapsed());
        }
        if start.elapsed() > limit {
            return None;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[derive(Debug, Default)]
pub struct StreamReport {
    pub frames: u64,
    /// The result that ended the stream early, if one did (for example
    /// 0x88890004, the device was invalidated).
    pub ended_with: Option<u32>,
    pub sample_rate: u32,
    pub channels: u16,
    /// Recorder only: the loudest sample.
    pub peak: f32,
    /// Recorder only: the longest run of frames that were exactly zero.
    pub longest_silence: u64,
    /// Recorder only: the largest step between consecutive samples of channel 0.
    pub largest_step: f32,
    /// Waits for the stream's event that timed out (500 ms each).
    pub starved: u32,
}

struct Opened {
    client: IAudioClient,
    event: windows::Win32::Foundation::HANDLE,
    channels: u16,
    rate: u32,
    buffer_frames: u32,
}

fn open(device: &IMMDevice) -> Result<Opened> {
    unsafe {
        let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
        let format = client.GetMixFormat()?;
        let (channels, rate) = ((*format).nChannels, (*format).nSamplesPerSec);
        let initialised = client.Initialize(AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_EVENTCALLBACK, 0, 0, format, None);
        CoTaskMemFree(Some(format as *const _));
        initialised?;
        let event = CreateEventW(None, false, false, PCWSTR::null())?;
        client.SetEventHandle(event)?;
        let buffer_frames = client.GetBufferSize()?;
        Ok(Opened { client, event, channels, rate, buffer_frames })
    }
}

fn code(e: &windows::core::Error) -> u32 {
    e.code().0 as u32
}

/// Plays a 1 kHz sine of `amplitude` to every channel for `run`, in shared
/// mode. The shared mix format is 32-bit float on every endpoint seen.
pub fn play(device: &IMMDevice, run: Duration, amplitude: f32) -> Result<StreamReport> {
    render_loop(open(device)?, run, amplitude)
}

fn render_loop(opened: Opened, run: Duration, amplitude: f32) -> Result<StreamReport> {
    let mut report = StreamReport { sample_rate: opened.rate, channels: opened.channels, ..Default::default() };
    unsafe {
        let render: IAudioRenderClient = opened.client.GetService()?;
        opened.client.Start()?;
        let step = std::f64::consts::TAU * 1000.0 / opened.rate as f64;
        let mut phase = 0f64;
        let start = Instant::now();
        while start.elapsed() < run {
            if WaitForSingleObject(opened.event, 500) != WAIT_OBJECT_0 {
                report.starved += 1;
                continue;
            }
            let room = match opened.client.GetCurrentPadding() {
                Ok(padding) => opened.buffer_frames - padding,
                Err(e) => {
                    report.ended_with = Some(code(&e));
                    break;
                }
            };
            if room == 0 {
                continue;
            }
            match render.GetBuffer(room) {
                Ok(data) => {
                    let samples = std::slice::from_raw_parts_mut(data as *mut f32, room as usize * opened.channels as usize);
                    for frame in samples.chunks_mut(opened.channels as usize) {
                        frame.fill((phase.sin() as f32) * amplitude);
                        phase = (phase + step) % std::f64::consts::TAU;
                    }
                    if let Err(e) = render.ReleaseBuffer(room, 0) {
                        report.ended_with = Some(code(&e));
                        break;
                    }
                    report.frames += room as u64;
                }
                Err(e) => {
                    report.ended_with = Some(code(&e));
                    break;
                }
            }
        }
        let _ = opened.client.Stop();
        let _ = CloseHandle(opened.event);
    }
    Ok(report)
}

/// Records for `run` in shared mode and measures what arrives.
pub fn record(device: &IMMDevice, run: Duration) -> Result<StreamReport> {
    let opened = open(device)?;
    let mut report = StreamReport { sample_rate: opened.rate, channels: opened.channels, ..Default::default() };
    unsafe {
        let capture: IAudioCaptureClient = opened.client.GetService()?;
        opened.client.Start()?;
        let start = Instant::now();
        let (mut silence, mut last) = (0u64, None::<f32>);
        'stream: while start.elapsed() < run {
            if WaitForSingleObject(opened.event, 500) != WAIT_OBJECT_0 {
                report.starved += 1;
                continue;
            }
            loop {
                let (mut data, mut frames, mut flags) = (std::ptr::null_mut::<u8>(), 0u32, 0u32);
                if let Err(e) = capture.GetBuffer(&mut data, &mut frames, &mut flags, None, None) {
                    report.ended_with = Some(code(&e));
                    break 'stream;
                }
                if frames == 0 {
                    break;
                }
                let samples = std::slice::from_raw_parts(data as *const f32, frames as usize * opened.channels as usize);
                for frame in samples.chunks(opened.channels as usize) {
                    let quiet = frame.iter().all(|s| *s == 0.0);
                    silence = if quiet { silence + 1 } else { 0 };
                    report.longest_silence = report.longest_silence.max(silence);
                    report.peak = frame.iter().fold(report.peak, |p, s| p.max(s.abs()));
                    if let Some(previous) = last {
                        report.largest_step = report.largest_step.max((frame[0] - previous).abs());
                    }
                    last = Some(frame[0]);
                }
                report.frames += frames as u64;
                if let Err(e) = capture.ReleaseBuffer(frames) {
                    report.ended_with = Some(code(&e));
                    break 'stream;
                }
            }
        }
        let _ = opened.client.Stop();
        let _ = CloseHandle(opened.event);
    }
    Ok(report)
}

/// The endpoint's own volume (0 to 1) and mute switch, as Windows' Sound
/// settings show them. Both act on everything played to or recorded from it.
pub fn volume(device: &IMMDevice) -> Result<(f32, bool)> {
    use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
    unsafe {
        let volume: IAudioEndpointVolume = device.Activate(CLSCTX_ALL, None)?;
        Ok((volume.GetMasterVolumeLevelScalar()?, volume.GetMute()?.as_bool()))
    }
}

/// Whether a user is logged on at the machine's desktop. With nobody logged
/// on, a stream opened from outside a desktop session runs and reports its
/// position, but Windows passes only silence through it, both ways.
pub fn someone_is_logged_on() -> bool {
    use windows::Win32::System::RemoteDesktop::{
        WTSFreeMemory, WTSGetActiveConsoleSessionId, WTSQuerySessionInformationW, WTSUserName, WTS_CURRENT_SERVER_HANDLE,
    };
    unsafe {
        let session = WTSGetActiveConsoleSessionId();
        if session == u32::MAX {
            return false;
        }
        let mut name = windows::core::PWSTR::null();
        let mut bytes = 0u32;
        if WTSQuerySessionInformationW(Some(WTS_CURRENT_SERVER_HANDLE), session, WTSUserName, &mut name, &mut bytes).is_err() {
            return false;
        }
        let logged_on = !name.is_null() && *name.0 != 0;
        WTSFreeMemory(name.0 as *mut _);
        logged_on
    }
}

/// The shared-mode periods the endpoint offers, in frames: default,
/// fundamental, smallest, largest.
pub fn shared_periods(device: &IMMDevice) -> Result<(u32, u32, u32, u32)> {
    unsafe {
        let client: IAudioClient3 = device.Activate(CLSCTX_ALL, None)?;
        let format = client.GetMixFormat()?;
        let (mut default, mut fundamental, mut least, mut most) = (0u32, 0u32, 0u32, 0u32);
        let got = client.GetSharedModeEnginePeriod(format, &mut default, &mut fundamental, &mut least, &mut most);
        CoTaskMemFree(Some(format as *const _));
        got.map(|_| (default, fundamental, least, most))
    }
}

/// Plays like `play`, but asks for the smallest shared period the endpoint
/// offers, as a low-latency program would.
pub fn play_small_period(device: &IMMDevice, run: Duration, amplitude: f32) -> Result<StreamReport> {
    unsafe {
        let client3: IAudioClient3 = device.Activate(CLSCTX_ALL, None)?;
        let format = client3.GetMixFormat()?;
        let (channels, rate) = ((*format).nChannels, (*format).nSamplesPerSec);
        let (mut default, mut fundamental, mut least, mut most) = (0u32, 0u32, 0u32, 0u32);
        client3.GetSharedModeEnginePeriod(format, &mut default, &mut fundamental, &mut least, &mut most)?;
        let started = client3.InitializeSharedAudioStream(AUDCLNT_STREAMFLAGS_EVENTCALLBACK, least, format, None);
        CoTaskMemFree(Some(format as *const _));
        started?;
        let client: IAudioClient = windows::core::Interface::cast(&client3)?;
        let event = CreateEventW(None, false, false, PCWSTR::null())?;
        client.SetEventHandle(event)?;
        let buffer_frames = client.GetBufferSize()?;
        render_loop(Opened { client, event, channels, rate, buffer_frames }, run, amplitude)
    }
}

/// Tries to open the endpoint in exclusive mode with its own format
/// (48 kHz, stereo, 32-bit integer) and its smallest period. Returns the
/// result of the open; a refusal is an answer, not a fault.
pub fn try_exclusive(device: &IMMDevice) -> Result<()> {
    use windows::Win32::Media::Audio::{WAVEFORMATEX, WAVEFORMATEXTENSIBLE, WAVEFORMATEXTENSIBLE_0};
    const KSDATAFORMAT_SUBTYPE_PCM: windows::core::GUID = windows::core::GUID::from_u128(0x00000001_0000_0010_8000_00aa00389b71);
    unsafe {
        let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
        let (mut default, mut least) = (0i64, 0i64);
        client.GetDevicePeriod(Some(&mut default), Some(&mut least))?;
        let format = WAVEFORMATEXTENSIBLE {
            Format: WAVEFORMATEX {
                wFormatTag: 0xFFFE,
                nChannels: 2,
                nSamplesPerSec: 48_000,
                nAvgBytesPerSec: 48_000 * 8,
                nBlockAlign: 8,
                wBitsPerSample: 32,
                cbSize: 22,
            },
            Samples: WAVEFORMATEXTENSIBLE_0 { wValidBitsPerSample: 32 },
            dwChannelMask: 3,
            SubFormat: KSDATAFORMAT_SUBTYPE_PCM,
        };
        client.Initialize(AUDCLNT_SHAREMODE_EXCLUSIVE, AUDCLNT_STREAMFLAGS_EVENTCALLBACK, least, least, &format.Format, None)?;
        let event = CreateEventW(None, false, false, PCWSTR::null())?;
        client.SetEventHandle(event)?;
        let started = client.Start();
        std::thread::sleep(Duration::from_millis(300));
        let _ = client.Stop();
        let _ = CloseHandle(event);
        started
    }
}
