//! The test player and recorder of chapter 90 §9.2, and a list of the audio
//! endpoints Windows knows, all through the documented Core Audio interfaces.

use std::time::{Duration, Instant};
use windows::core::{w, Result, PCWSTR};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::{
    eCapture, eRender, EDataFlow, IAudioCaptureClient, IAudioClient, IAudioClient3, IAudioRenderClient, IMMDevice,
    IMMDeviceEnumerator, MMDeviceEnumerator, AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY, AUDCLNT_SHAREMODE_EXCLUSIVE, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_EVENTCALLBACK, DEVICE_STATE, DEVICE_STATEMASK_ALL,
    DEVICE_STATE_ACTIVE, DEVICE_STATE_DISABLED, DEVICE_STATE_NOTPRESENT, DEVICE_STATE_UNPLUGGED,
};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_ALL, COINIT_MULTITHREADED, STGM_READ};
use windows::Win32::System::Threading::{
    AvRevertMmThreadCharacteristics, AvSetMmThreadCharacteristicsW, CreateEventW, WaitForSingleObject,
};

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
    /// Recorder only (`record_after`): the first glitches, with the local
    /// time they arrived at: a run of 48 or more zero frames, or a step over
    /// 0.1 (WIN-10's limits).
    pub glitches: Vec<String>,
    /// How many glitches there were in all.
    pub glitch_count: u64,
    /// The stream's own faults, which are the tool's and not the mixer's,
    /// with the local time of each (the first 50). A player: its buffer was
    /// found empty, so Windows played silence in its place. A recorder: a
    /// packet came marked as following frames that were lost. A glitch in a
    /// recording at one of these times says nothing about the mixer.
    pub own_faults: Vec<String>,
    /// How many of them there were in all.
    pub own_fault_count: u64,
    /// The stream's thread ran under the "Pro Audio" task.
    pub pro_audio: bool,
}

/// How much audio the tone players and the measuring recorder ask Windows
/// to hold for them: 200 ms, in units of 100 ns. With the smallest buffer a
/// player whose thread is kept waiting for some 20 ms plays a gap, and the
/// recording then shows zeros the mixer never made (the WIN-10 soaks of
/// 2026-11-26 did, when a strip was added). Nothing measures these
/// streams' own delay.
const DEEP_BUFFER_HNS: i64 = 2_000_000;

/// The calling thread's registration under the "Pro Audio" task, as a
/// program's audio thread has it, undone when dropped.
struct ProAudio(Option<HANDLE>);

impl ProAudio {
    fn join() -> ProAudio {
        let mut index = 0u32;
        // SAFETY: a constant task name and a plain out-parameter.
        ProAudio(unsafe { AvSetMmThreadCharacteristicsW(w!("Pro Audio"), &mut index) }.ok())
    }
}

impl Drop for ProAudio {
    fn drop(&mut self) {
        if let Some(handle) = self.0.take() {
            // SAFETY: the handle came from the registration above, on this thread.
            let _ = unsafe { AvRevertMmThreadCharacteristics(handle) };
        }
    }
}

struct Opened {
    client: IAudioClient,
    event: windows::Win32::Foundation::HANDLE,
    channels: u16,
    rate: u32,
    buffer_frames: u32,
}

/// With `CACHYQ_VADCTL_RAW=1` streams are opened in raw mode, past the
/// endpoint's own processing (Windows' effects), to tell their part apart;
/// `render` or `capture` opens only that side's streams raw.
fn raw_asked(render: bool) -> bool {
    match std::env::var("CACHYQ_VADCTL_RAW").as_deref() {
        Ok("1") => true,
        Ok("render") => render,
        Ok("capture") => !render,
        _ => false,
    }
}

fn open(device: &IMMDevice) -> Result<Opened> {
    open_with(device, None, 0)
}

/// Opens a shared stream; `raw` chooses raw or default mode whatever the
/// environment says.
fn open_as(device: &IMMDevice, raw: Option<bool>) -> Result<Opened> {
    open_with(device, raw, 0)
}

/// Opens a shared stream with a buffer of `buffer_hns` (units of 100 ns);
/// 0 asks for the smallest an event-driven stream can have.
fn open_with(device: &IMMDevice, raw: Option<bool>, buffer_hns: i64) -> Result<Opened> {
    unsafe {
        let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
        let render = windows::core::Interface::cast::<windows::Win32::Media::Audio::IMMEndpoint>(device)
            .and_then(|e| e.GetDataFlow())
            .map_or(true, |flow| flow == eRender);
        if raw.unwrap_or_else(|| raw_asked(render)) {
            use windows::Win32::Media::Audio::{AudioCategory_Other, AudioClientProperties, IAudioClient2, AUDCLNT_STREAMOPTIONS_RAW};
            let client2: IAudioClient2 = windows::core::Interface::cast(&client)?;
            let properties = AudioClientProperties {
                cbSize: std::mem::size_of::<AudioClientProperties>() as u32,
                bIsOffload: false.into(),
                eCategory: AudioCategory_Other,
                Options: AUDCLNT_STREAMOPTIONS_RAW,
            };
            client2.SetClientProperties(&properties)?;
        }
        let format = client.GetMixFormat()?;
        let (channels, rate) = ((*format).nChannels, (*format).nSamplesPerSec);
        let initialised = client.Initialize(AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_EVENTCALLBACK, buffer_hns, 0, format, None);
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
    render_loop(open_with(device, None, DEEP_BUFFER_HNS)?, run, amplitude, 1000.0)
}

/// Plays like `play`, a sine of `hz`.
pub fn play_hz(device: &IMMDevice, run: Duration, amplitude: f32, hz: f64) -> Result<StreamReport> {
    render_loop(open_with(device, None, DEEP_BUFFER_HNS)?, run, amplitude, hz)
}

fn render_loop(opened: Opened, run: Duration, amplitude: f32, hz: f64) -> Result<StreamReport> {
    let priority = ProAudio::join();
    let mut report =
        StreamReport { sample_rate: opened.rate, channels: opened.channels, pro_audio: priority.0.is_some(), ..Default::default() };
    unsafe {
        let render: IAudioRenderClient = opened.client.GetService()?;
        opened.client.Start()?;
        let step = std::f64::consts::TAU * hz / opened.rate as f64;
        let mut phase = 0f64;
        let start = Instant::now();
        while start.elapsed() < run {
            if WaitForSingleObject(opened.event, 500) != WAIT_OBJECT_0 {
                report.starved += 1;
                continue;
            }
            let room = match opened.client.GetCurrentPadding() {
                Ok(padding) => {
                    // Everything written was played before this thread came
                    // back: Windows has been playing silence since.
                    if padding == 0 && report.frames > 0 {
                        own_fault(&mut report, "the player's buffer was empty".into());
                    }
                    opened.buffer_frames - padding
                }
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
    record_after(device, run, Duration::ZERO)
}

/// `what` with the local time before it.
fn timed(what: &str) -> String {
    use windows::Win32::System::SystemInformation::GetLocalTime;
    let t = unsafe { GetLocalTime() };
    format!("{:02}:{:02}:{:02}.{:03} {what}", t.wHour, t.wMinute, t.wSecond, t.wMilliseconds)
}

/// Notes a glitch with the local time; the first 50 are kept.
fn glitch(report: &mut StreamReport, what: String) {
    report.glitch_count += 1;
    let line = timed(&what);
    to_events_file("glitch", &line);
    if report.glitches.len() < 50 {
        report.glitches.push(line);
    }
}

/// With `CACHYQ_VADCTL_EVENTS=<path>` every glitch and every own fault is
/// also added to that file as it happens, one line each: the kind
/// ("glitch" or "own fault"), a tab, and the entry as the report lists it.
/// The report keeps only the first 50 of each; the file has them all, and
/// keeps them when the run is killed. One file per process: two processes
/// writing one file would mix their lines.
fn to_events_file(kind: &str, line: &str) {
    use std::io::Write;
    use std::sync::{Mutex, OnceLock};
    static FILE: OnceLock<Option<Mutex<std::fs::File>>> = OnceLock::new();
    let file = FILE.get_or_init(|| {
        let path = std::env::var_os("CACHYQ_VADCTL_EVENTS")?;
        match std::fs::OpenOptions::new().create(true).append(true).open(&path) {
            Ok(f) => Some(Mutex::new(f)),
            Err(e) => {
                eprintln!("CACHYQ_VADCTL_EVENTS: {} cannot be written ({e}); events go to the report only", path.to_string_lossy());
                None
            }
        }
    });
    if let Some(file) = file {
        if let Ok(mut f) = file.lock() {
            let _ = writeln!(f, "{kind}\t{line}");
        }
    }
}

/// Notes a fault of the tool's own stream with the local time; the first
/// 50 are kept.
fn own_fault(report: &mut StreamReport, what: String) {
    report.own_fault_count += 1;
    let line = timed(&what);
    to_events_file("own fault", &line);
    if report.own_faults.len() < 50 {
        report.own_faults.push(line);
    }
}

/// Records like `record`, but measures (peak, silence, steps) only what
/// arrives after `skip`: a capture stream starts on a buffer of silence.
/// `frames` still counts everything.
pub fn record_after(device: &IMMDevice, run: Duration, skip: Duration) -> Result<StreamReport> {
    let opened = open_with(device, None, DEEP_BUFFER_HNS)?;
    let skip_frames = skip.as_millis() as u64 * opened.rate as u64 / 1000;
    let priority = ProAudio::join();
    let mut report =
        StreamReport { sample_rate: opened.rate, channels: opened.channels, pro_audio: priority.0.is_some(), ..Default::default() };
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
                // A stream's first packet always carries the mark. Later it
                // means this recorder came too late for some frames.
                if flags & AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY.0 as u32 != 0 && report.frames > 0 {
                    own_fault(&mut report, "the recorder lost frames before this packet".into());
                }
                let samples = std::slice::from_raw_parts(data as *const f32, frames as usize * opened.channels as usize);
                for (k, frame) in samples.chunks(opened.channels as usize).enumerate() {
                    if report.frames + (k as u64) < skip_frames {
                        continue;
                    }
                    let quiet = frame.iter().all(|s| *s == 0.0);
                    if !quiet && silence >= 48 {
                        glitch(&mut report, format!("{silence} zero frames"));
                    }
                    silence = if quiet { silence + 1 } else { 0 };
                    report.longest_silence = report.longest_silence.max(silence);
                    report.peak = frame.iter().fold(report.peak, |p, s| p.max(s.abs()));
                    if let Some(previous) = last {
                        let step = (frame[0] - previous).abs();
                        if step > 0.1 {
                            glitch(&mut report, format!("a step of {step:.3}"));
                        }
                        report.largest_step = report.largest_step.max(step);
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

/// Records for `run` in shared mode, raw or default as told, and returns
/// channel 0 of everything that arrived, in order.
pub fn record_samples(device: &IMMDevice, run: Duration, raw: bool) -> Result<Vec<f32>> {
    let opened = open_as(device, Some(raw))?;
    let mut all = Vec::with_capacity(run.as_millis() as usize * opened.rate as usize / 1000 + opened.rate as usize);
    unsafe {
        let capture: IAudioCaptureClient = opened.client.GetService()?;
        opened.client.Start()?;
        let start = Instant::now();
        let mut failed = None;
        'stream: while start.elapsed() < run {
            if WaitForSingleObject(opened.event, 500) != WAIT_OBJECT_0 {
                continue;
            }
            loop {
                let (mut data, mut frames, mut flags) = (std::ptr::null_mut::<u8>(), 0u32, 0u32);
                if let Err(e) = capture.GetBuffer(&mut data, &mut frames, &mut flags, None, None) {
                    failed = Some(e);
                    break 'stream;
                }
                if frames == 0 {
                    break;
                }
                let samples = std::slice::from_raw_parts(data as *const f32, frames as usize * opened.channels as usize);
                all.extend(samples.chunks(opened.channels as usize).map(|frame| frame[0]));
                if let Err(e) = capture.ReleaseBuffer(frames) {
                    failed = Some(e);
                    break 'stream;
                }
            }
        }
        let _ = opened.client.Stop();
        let _ = CloseHandle(opened.event);
        if let Some(e) = failed {
            return Err(e);
        }
    }
    Ok(all)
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
        render_loop(Opened { client, event, channels, rate, buffer_frames }, run, amplitude, 1000.0)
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

/// The active endpoint of one direction whose id is `what` or whose name
/// contains it (a render and a capture endpoint can share a name).
pub fn find_active_flow(what: &str, render: bool) -> Result<Option<(EndpointInfo, IMMDevice)>> {
    Ok(all()?
        .into_iter()
        .find(|(info, _)| info.render == render && info.state == "active" && (info.id == what || info.name.contains(what))))
}

/// The performance counter in 100 ns units, the unit of capture packets' time stamps.
fn now_100ns() -> u64 {
    let (count, frequency) = (crate::control::qpc() as i128, crate::control::qpc_frequency().max(1) as i128);
    (count * 10_000_000 / frequency) as u64
}

#[derive(Debug, Default)]
pub struct LatencyReport {
    pub out_name: String,
    pub in_name: String,
    pub out_rate: u32,
    pub in_rate: u32,
    pub out_buffer_frames: u32,
    pub sent: u32,
    pub arrivals: Vec<crate::latency::Arrival>,
    pub lost: u32,
    pub strays: u32,
    /// The loudest sample the recorder saw.
    pub in_peak: f32,
    pub ended_with: Option<u32>,
}

type Loud = (u64, f32);

/// A recorder on its own thread (it finds its device again there): sends
/// the time and level of every loud moment; `raw` as `open_as` takes it.
#[allow(clippy::type_complexity)]
fn spawn_recorder(
    in_id: String,
    raw: Option<bool>,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
) -> (std::thread::JoinHandle<(Option<u32>, f32)>, std::sync::mpsc::Receiver<Loud>, std::sync::mpsc::Receiver<std::result::Result<u32, String>>) {
    use crate::latency::first_loud;
    use std::sync::atomic::Ordering;
    use std::sync::mpsc;
    let (loud_tx, loud_rx) = mpsc::channel::<Loud>();
    let (ready_tx, ready_rx) = mpsc::channel::<std::result::Result<u32, String>>();
    let recorder = std::thread::spawn(move || -> (Option<u32>, f32) {
        let device = match find_active_flow(&in_id, false) {
            Ok(Some((_, d))) => d,
            other => {
                let _ = ready_tx.send(Err(format!("the capture endpoint went: {other:?}")));
                return (None, 0.0);
            }
        };
        let opened = match open_as(&device, raw) {
            Ok(o) => o,
            Err(e) => {
                let _ = ready_tx.send(Err(format!("capture open failed: {e}")));
                return (None, 0.0);
            }
        };
        unsafe {
            let capture: IAudioCaptureClient = match opened.client.GetService() {
                Ok(c) => c,
                Err(e) => {
                    let _ = ready_tx.send(Err(format!("capture client: {e}")));
                    return (None, 0.0);
                }
            };
            if let Err(e) = opened.client.Start() {
                let _ = ready_tx.send(Err(format!("capture start: {e}")));
                return (None, 0.0);
            }
            let _ = ready_tx.send(Ok(opened.rate));
            let silent = windows::Win32::Media::Audio::AUDCLNT_BUFFERFLAGS_SILENT.0 as u32;
            let (mut ended, mut peak) = (None, 0f32);
            'stream: while !stop.load(Ordering::Relaxed) {
                if WaitForSingleObject(opened.event, 100) != WAIT_OBJECT_0 {
                    continue;
                }
                loop {
                    let (mut data, mut frames, mut flags, mut stamp) = (std::ptr::null_mut::<u8>(), 0u32, 0u32, 0u64);
                    if let Err(e) = capture.GetBuffer(&mut data, &mut frames, &mut flags, None, Some(&mut stamp as *mut u64)) {
                        ended = Some(code(&e));
                        break 'stream;
                    }
                    if frames == 0 {
                        break;
                    }
                    if flags & silent == 0 {
                        let samples = std::slice::from_raw_parts(data as *const f32, frames as usize * opened.channels as usize);
                        peak = samples.iter().fold(peak, |p, x| p.max(x.abs()));
                        if let Some((i, level)) = first_loud(samples, opened.channels as usize) {
                            let _ = loud_tx.send((stamp + i as u64 * 10_000_000 / opened.rate as u64, level));
                        }
                    }
                    if let Err(e) = capture.ReleaseBuffer(frames) {
                        ended = Some(code(&e));
                        break 'stream;
                    }
                }
            }
            let _ = opened.client.Stop();
            let _ = CloseHandle(opened.event);
            (ended, peak)
        }
    });
    (recorder, loud_rx, ready_rx)
}

/// WIN-09's latency measurement: plays `count` impulses (`impulse_frames`
/// long, at 0.5), `gap` apart, into the render endpoint `out`, and times
/// each one's arrival on the capture endpoint `inp` by Windows' own time
/// stamp of the packet it came in. Silence is played between impulses.
/// `raw` chooses the recorder's mode as `open_as` takes it. (Windows
/// refuses a second stream on one of the driver's capture endpoints, so a
/// default-mode and a raw-mode recorder cannot run at once.)
pub fn latency(
    out: &str,
    inp: &str,
    count: u32,
    gap: Duration,
    impulse_frames: usize,
    raw: Option<bool>,
) -> std::result::Result<LatencyReport, String> {
    use crate::latency::{Matcher, Sent};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    let (out_info, out_device) = find_active_flow(out, true).map_err(|e| format!("{e}"))?.ok_or(format!("no active render endpoint like {out}"))?;
    let (in_info, _) = find_active_flow(inp, false).map_err(|e| format!("{e}"))?.ok_or(format!("no active capture endpoint like {inp}"))?;
    let mut report = LatencyReport { out_name: out_info.name, in_name: in_info.name.clone(), ..Default::default() };

    let stop = Arc::new(AtomicBool::new(false));
    let mut recorders = Vec::new();
    {
        let (handle, loud_rx, ready_rx) = spawn_recorder(in_info.id.clone(), raw, stop.clone());
        match ready_rx.recv_timeout(Duration::from_secs(5)) {
            Ok(Ok(rate)) => report.in_rate = rate,
            Ok(Err(e)) => {
                stop.store(true, Ordering::Relaxed);
                return Err(e);
            }
            Err(_) => {
                stop.store(true, Ordering::Relaxed);
                return Err("the capture stream did not start within 5 s".into());
            }
        }
        recorders.push((handle, loud_rx, Matcher::default()));
    }

    // The player.
    let mut sent_count = 0u32;
    let played = (|| -> Result<()> {
        let opened = open(&out_device)?;
        report.out_rate = opened.rate;
        report.out_buffer_frames = opened.buffer_frames;
        unsafe {
            let render: IAudioRenderClient = opened.client.GetService()?;
            opened.client.Start()?;
            let start = Instant::now();
            // The first impulse after half a second of silence.
            let mut next = start + Duration::from_millis(500);
            let ends = start + Duration::from_millis(500) + gap * count + Duration::from_millis(1200);
            while Instant::now() < ends {
                for (_, rx, matcher) in recorders.iter_mut() {
                    while let Ok((at, level)) = rx.try_recv() {
                        matcher.loud(at, level);
                    }
                }
                if WaitForSingleObject(opened.event, 500) != WAIT_OBJECT_0 {
                    continue;
                }
                let padding = match opened.client.GetCurrentPadding() {
                    Ok(p) => p,
                    Err(e) => {
                        report.ended_with = Some(code(&e));
                        break;
                    }
                };
                let room = opened.buffer_frames - padding;
                if room == 0 {
                    continue;
                }
                let data = render.GetBuffer(room)?;
                let samples = std::slice::from_raw_parts_mut(data as *mut f32, room as usize * opened.channels as usize);
                samples.fill(0.0);
                let impulse = sent_count < count && Instant::now() >= next;
                if impulse {
                    let frames = impulse_frames.max(1).min(room as usize);
                    samples[..frames * opened.channels as usize].fill(0.5);
                }
                render.ReleaseBuffer(room, 0)?;
                if impulse {
                    let sent = Sent { written: now_100ns(), queued_ahead: padding, rate: opened.rate };
                    for (_, _, matcher) in recorders.iter_mut() {
                        matcher.sent(sent);
                    }
                    sent_count += 1;
                    next += gap;
                }
            }
            let _ = opened.client.Stop();
            let _ = CloseHandle(opened.event);
        }
        Ok(())
    })();
    report.sent = sent_count;
    stop.store(true, Ordering::Relaxed);
    if let Err(e) = played {
        report.ended_with = Some(code(&e));
    }
    for (handle, rx, mut matcher) in recorders {
        let (capture_end, in_peak) = handle.join().unwrap_or((None, 0.0));
        while let Ok((at, level)) = rx.try_recv() {
            matcher.loud(at, level);
        }
        matcher.finish();
        report.ended_with = report.ended_with.or(capture_end);
        report.arrivals = matcher.arrivals;
        report.lost = matcher.lost;
        report.strays = matcher.strays;
        report.in_peak = in_peak;
    }
    Ok(report)
}

/// WIN-32's placement check: one player on `out` puts a single-sample
/// impulse at 0.5 every `gap` (at exact frames of its own stream, so the
/// impulses keep their spacing however Windows' timers fall), while a
/// default-mode and then a raw-mode recorder on `inp` record `each` in turn.
/// Returns, per recorder (raw?), where in the period each impulse arrived
/// (ms from the player's first write, by the packets' time stamps) and its
/// level. One player for both keeps the render side's delay the same; what
/// differs between the two is the capture side only.
#[allow(clippy::type_complexity)]
pub fn impulse_places(out: &str, inp: &str, gap: Duration, each: Duration) -> std::result::Result<Vec<(bool, Vec<f64>, Vec<f32>)>, String> {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{mpsc, Arc};
    let (_, _) = find_active_flow(out, true).map_err(|e| format!("{e}"))?.ok_or(format!("no active render endpoint like {out}"))?;
    let (in_info, _) = find_active_flow(inp, false).map_err(|e| format!("{e}"))?.ok_or(format!("no active capture endpoint like {inp}"))?;
    let out_name = out.to_string();
    let stop_player = Arc::new(AtomicBool::new(false));
    let (start_tx, start_rx) = mpsc::channel::<std::result::Result<(u64, u32), String>>();
    let player_stop = stop_player.clone();
    let player = std::thread::spawn(move || {
        let device = match find_active_flow(&out_name, true) {
            Ok(Some((_, d))) => d,
            other => {
                let _ = start_tx.send(Err(format!("the render endpoint went: {other:?}")));
                return;
            }
        };
        let run = || -> Result<()> {
            let opened = open(&device)?;
            unsafe {
                let render: IAudioRenderClient = opened.client.GetService()?;
                let every = (gap.as_millis() as u64 * opened.rate as u64 / 1000).max(1);
                let mut written = 0u64;
                let mut started = false;
                opened.client.Start()?;
                while !player_stop.load(Ordering::Relaxed) {
                    if WaitForSingleObject(opened.event, 500) != WAIT_OBJECT_0 {
                        continue;
                    }
                    let room = opened.buffer_frames - opened.client.GetCurrentPadding()?;
                    if room == 0 {
                        continue;
                    }
                    let data = render.GetBuffer(room)?;
                    let samples = std::slice::from_raw_parts_mut(data as *mut f32, room as usize * opened.channels as usize);
                    samples.fill(0.0);
                    for k in 0..room as u64 {
                        let frame = written + k;
                        if frame > 0 && frame % every == 0 {
                            let at = k as usize * opened.channels as usize;
                            samples[at..at + opened.channels as usize].fill(0.5);
                        }
                    }
                    render.ReleaseBuffer(room, 0)?;
                    if !started {
                        // Frame 0 of the stream: queued after what was there (nothing), now.
                        let _ = start_tx.send(Ok((now_100ns(), opened.rate)));
                        started = true;
                    }
                    written += room as u64;
                }
                let _ = opened.client.Stop();
                let _ = CloseHandle(opened.event);
            }
            Ok(())
        };
        if let Err(e) = run() {
            let _ = start_tx.send(Err(format!("player: {e}")));
        }
    });
    let finish = |stop: &AtomicBool| stop.store(true, Ordering::Relaxed);
    let (start, _rate) = match start_rx.recv_timeout(Duration::from_secs(5)) {
        Ok(Ok(s)) => s,
        Ok(Err(e)) => {
            finish(&stop_player);
            let _ = player.join();
            return Err(e);
        }
        Err(_) => {
            finish(&stop_player);
            let _ = player.join();
            return Err("the player did not start within 5 s".into());
        }
    };
    std::thread::sleep(Duration::from_millis(500));
    let period_ms = gap.as_secs_f64() * 1000.0;
    let mut runs = Vec::new();
    for raw in [false, true] {
        let stop = Arc::new(AtomicBool::new(false));
        let (handle, loud_rx, ready_rx) = spawn_recorder(in_info.id.clone(), Some(raw), stop.clone());
        match ready_rx.recv_timeout(Duration::from_secs(5)) {
            Ok(Ok(_)) => {}
            Ok(Err(e)) => {
                finish(&stop_player);
                let _ = player.join();
                return Err(e);
            }
            Err(_) => {
                finish(&stop_player);
                let _ = player.join();
                return Err("the capture stream did not start within 5 s".into());
            }
        }
        // Its first 500 ms are not judged.
        let judged_from = now_100ns() + 5_000_000;
        std::thread::sleep(each);
        stop.store(true, Ordering::Relaxed);
        let _ = handle.join();
        let (mut times, mut levels, mut last) = (Vec::new(), Vec::new(), None::<u64>);
        while let Ok((at, level)) = loud_rx.try_recv() {
            if at < judged_from || last.is_some_and(|l| at.saturating_sub(l) < crate::latency::RINGING) {
                continue;
            }
            last = Some(at);
            times.push(at as f64 / 10_000.0);
            levels.push(level);
        }
        runs.push((raw, crate::latency::places(&times, start as f64 / 10_000.0, period_ms), levels));
    }
    finish(&stop_player);
    let _ = player.join();
    Ok(runs)
}

/// The effects Windows lists for a shared stream on the endpoint (the
/// documented effects manager of an initialised stream): (name, on, can be
/// switched by the program).
pub fn effects(device: &IMMDevice) -> Result<Vec<(String, bool, bool)>> {
    use windows::Win32::Media::Audio::{IAudioEffectsManager, AUDIO_EFFECT, AUDIO_EFFECT_STATE_ON};
    // The AUDIO_EFFECT_TYPE_ identifiers, which differ only in their first
    // 32 bits: 0x6f64adbe … 0x6f64add0, -8211-11e2-8c70-2c27d7f001fa.
    const NAMES: [(u32, &str); 19] = [
        (0x6f64adbe, "acoustic echo cancellation"),
        (0x6f64adbf, "noise suppression"),
        (0x6f64adc0, "automatic gain control"),
        (0x6f64adc1, "beamforming"),
        (0x6f64adc2, "constant tone removal"),
        (0x6f64adc3, "equalizer"),
        (0x6f64adc4, "loudness equalizer"),
        (0x6f64adc5, "bass boost"),
        (0x6f64adc6, "virtual surround"),
        (0x6f64adc7, "virtual headphones"),
        (0x6f64adc8, "speaker fill"),
        (0x6f64adc9, "room correction"),
        (0x6f64adca, "bass management"),
        (0x6f64adcb, "environmental effects"),
        (0x6f64adcc, "speaker protection"),
        (0x6f64adcd, "speaker compensation"),
        (0x6f64adce, "dynamic range compression"),
        (0x6f64adcf, "far-field beamforming"),
        (0x6f64add0, "deep noise suppression"),
    ];
    let opened = open(device)?;
    unsafe {
        let manager: IAudioEffectsManager = opened.client.GetService()?;
        let (mut list, mut count) = (std::ptr::null_mut::<AUDIO_EFFECT>(), 0u32);
        manager.GetAudioEffects(&mut list, &mut count)?;
        let mut out = Vec::new();
        if list.is_null() || count == 0 {
            let _ = CloseHandle(opened.event);
            return Ok(out);
        }
        for e in std::slice::from_raw_parts(list, count as usize) {
            let known = (e.id.data2 == 0x8211 && e.id.data3 == 0x11e2).then(|| NAMES.iter().find(|(d1, _)| *d1 == e.id.data1)).flatten();
            let name = known.map_or_else(|| format!("{:?}", e.id), |(_, n)| n.to_string());
            out.push((name, e.state == AUDIO_EFFECT_STATE_ON, e.canSetState.as_bool()));
        }
        CoTaskMemFree(Some(list as *const _));
        let _ = CloseHandle(opened.event);
        Ok(out)
    }
}
