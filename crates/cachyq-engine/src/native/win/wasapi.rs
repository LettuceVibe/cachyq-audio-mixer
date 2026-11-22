//! Hardware streams on Windows (chapter 70 §2.3): shared mode,
//! event-driven, in the endpoint's own mix format. Each stream is opened
//! and used by its own device I/O thread (`native::device`) and by no
//! other, so nothing here crosses threads.
//!
//! The endpoint list, the defaults and their notifications are the control
//! thread's and are not in this file.

use std::ffi::c_void;
use std::sync::atomic::AtomicBool;

use windows::core::{GUID, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::Media::Audio::{
    IAudioCaptureClient, IAudioClient, IAudioRenderClient, IMMDeviceEnumerator, MMDeviceEnumerator,
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_EVENTCALLBACK, WAVEFORMATEX,
    WAVEFORMATEXTENSIBLE,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED,
};
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};

use crate::native::device::{DeviceStream, SampleType, StreamFormat, StreamLost, StreamOpener};
use crate::native::seams::Flow;

/// The format tags and sub-format identifiers of the wave format
/// structures, as Microsoft's documentation gives them.
const TAG_PCM: u16 = 1;
const TAG_FLOAT: u16 = 3;
const TAG_EXTENSIBLE: u16 = 0xFFFE;
const SUBTYPE_PCM: GUID = GUID::from_u128(0x00000001_0000_0010_8000_00aa00389b71);
const SUBTYPE_FLOAT: GUID = GUID::from_u128(0x00000003_0000_0010_8000_00aa00389b71);

/// How long one wait for a stream's event lasts before the thread looks
/// whether it was asked to end.
const WAIT_MS: u32 = 200;

/// How many device periods a render stream keeps queued in the endpoint's
/// buffer after each event.
const RENDER_QUEUE_PERIODS: u32 = 2;

/// Opens shared-mode streams on Windows' endpoints.
#[derive(Debug, Default, Clone, Copy)]
pub struct WasapiOpener;

impl StreamOpener for WasapiOpener {
    fn open(&self, id: &str, flow: Flow) -> Result<Box<dyn DeviceStream>, String> {
        WasapiStream::open(id, flow).map(|s| Box::new(s) as Box<dyn DeviceStream>)
    }
}

/// The calling thread's place in the multithreaded apartment, left again
/// when dropped.
struct Apartment {
    entered: bool,
}

impl Apartment {
    fn enter() -> Apartment {
        // SAFETY: balanced by CoUninitialize in Drop when it succeeded.
        let entered = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
        Apartment { entered }
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        if self.entered {
            // SAFETY: this thread entered the apartment above.
            unsafe { CoUninitialize() };
        }
    }
}

struct WasapiStream {
    // Declared before the apartment, so the interfaces are released first.
    capture: Option<IAudioCaptureClient>,
    render: Option<IAudioRenderClient>,
    client: IAudioClient,
    /// The stream's event, as a raw handle value.
    event: isize,
    format: StreamFormat,
    /// The endpoint buffer's length in frames.
    buffer_frames: u32,
    started: bool,
    _apartment: Apartment,
}

fn lost(what: &str, e: windows::core::Error) -> StreamLost {
    StreamLost(format!("{what}: {e}"))
}

/// Reads the endpoint's mix format into ours, or says why it cannot be used.
///
/// # Safety
/// `mix` points at a wave format structure as `GetMixFormat` returned it.
unsafe fn read_format(mix: *const WAVEFORMATEX) -> Result<(u32, u16, SampleType), String> {
    let f = std::ptr::read_unaligned(mix);
    let (tag, channels, rate, bits, extra) = (f.wFormatTag, f.nChannels, f.nSamplesPerSec, f.wBitsPerSample, f.cbSize);
    let float = match tag {
        TAG_FLOAT => true,
        TAG_PCM => false,
        TAG_EXTENSIBLE if extra >= 22 => {
            let sub = std::ptr::read_unaligned(mix as *const WAVEFORMATEXTENSIBLE).SubFormat;
            if sub == SUBTYPE_FLOAT {
                true
            } else if sub == SUBTYPE_PCM {
                false
            } else {
                return Err(format!("a sub-format the engine does not read: {sub:?}"));
            }
        }
        other => return Err(format!("format tag {other:#x}")),
    };
    let sample = match (float, bits) {
        (true, 32) => SampleType::F32,
        (false, 16) => SampleType::I16,
        (false, 24) => SampleType::I24,
        (false, 32) => SampleType::I32,
        _ => return Err(format!("{bits}-bit {} samples", if float { "float" } else { "integer" })),
    };
    Ok((rate, channels, sample))
}

impl WasapiStream {
    fn open(id: &str, flow: Flow) -> Result<WasapiStream, String> {
        let apartment = Apartment::enter();
        let wide: Vec<u16> = id.encode_utf16().chain(std::iter::once(0)).collect();
        let step = |what: &str, e: windows::core::Error| format!("{what}: {e}");
        // SAFETY: documented Core Audio calls with valid arguments; `wide`
        // is NUL-terminated and outlives the call that reads it; the mix
        // format is read while it is alive and freed once.
        unsafe {
            let enumerator: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).map_err(|e| step("device enumerator", e))?;
            let device = enumerator.GetDevice(PCWSTR(wide.as_ptr())).map_err(|e| step("endpoint", e))?;
            let client: IAudioClient = device.Activate(CLSCTX_ALL, None).map_err(|e| step("audio client", e))?;

            let mix = client.GetMixFormat().map_err(|e| step("mix format", e))?;
            let read = read_format(mix);
            let initialised = match &read {
                // A buffer duration of 0 asks for the smallest buffer an
                // event-driven shared stream can have.
                Ok(_) => client
                    .Initialize(AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_EVENTCALLBACK, 0, 0, mix, None)
                    .map_err(|e| step("initialising the stream", e)),
                Err(_) => Ok(()),
            };
            CoTaskMemFree(Some(mix as *const c_void));
            let (rate, channels, sample) = read?;
            initialised?;

            let mut period_100ns = 0i64;
            client.GetDevicePeriod(Some(&mut period_100ns), None).map_err(|e| step("device period", e))?;
            let buffer_frames = client.GetBufferSize().map_err(|e| step("buffer size", e))?;
            let period_frames = ((period_100ns.max(0) as u64 * u64::from(rate) + 5_000_000) / 10_000_000) as u32;
            let format = StreamFormat {
                rate,
                channels,
                sample,
                period_frames: period_frames.clamp(1, buffer_frames.max(1)),
            };

            let event = CreateEventW(None, false, false, PCWSTR::null()).map_err(|e| step("stream event", e))?;
            let mut stream = WasapiStream {
                capture: None,
                render: None,
                client,
                event: event.0 as isize,
                format,
                buffer_frames,
                started: false,
                _apartment: apartment,
            };
            stream.client.SetEventHandle(event).map_err(|e| step("stream event", e))?;
            // Asking for the wrong service fails here if the endpoint is
            // not of the flow that was asked for.
            match flow {
                Flow::Capture => {
                    stream.capture = Some(stream.client.GetService().map_err(|e| step("capture service", e))?);
                }
                Flow::Render => {
                    stream.render = Some(stream.client.GetService().map_err(|e| step("render service", e))?);
                }
            }
            Ok(stream)
        }
    }

    fn event(&self) -> HANDLE {
        HANDLE(self.event as *mut c_void)
    }
}

impl Drop for WasapiStream {
    fn drop(&mut self) {
        self.stop();
        // SAFETY: the event is this stream's own; the client no longer
        // signals it once stopped.
        let _ = unsafe { CloseHandle(self.event()) };
    }
}

impl DeviceStream for WasapiStream {
    fn format(&self) -> StreamFormat {
        self.format
    }

    fn start(&mut self) -> Result<(), StreamLost> {
        // SAFETY: the client is initialised and has its event.
        unsafe { self.client.Start() }.map_err(|e| lost("starting the stream", e))?;
        self.started = true;
        Ok(())
    }

    fn wait(&mut self, _cancel: &AtomicBool) -> Result<bool, StreamLost> {
        // SAFETY: waiting on this stream's own event.
        let waited = unsafe { WaitForSingleObject(self.event(), WAIT_MS) };
        if waited == WAIT_OBJECT_0 {
            Ok(true)
        } else if waited == WAIT_TIMEOUT {
            Ok(false)
        } else {
            Err(StreamLost(format!("waiting for the stream's event failed ({:#x})", waited.0)))
        }
    }

    fn capture(&mut self, take: &mut dyn FnMut(&[u8], usize, bool)) -> Result<(), StreamLost> {
        let Some(capture) = &self.capture else { return Err(StreamLost("not a capture stream".into())) };
        let frame_bytes = self.format.frame_bytes();
        loop {
            // SAFETY: the documented capture sequence: every buffer that is
            // got is released, with the frame count it came with; the
            // bytes are read only between the two calls.
            unsafe {
                if capture.GetNextPacketSize().map_err(|e| lost("next packet", e))? == 0 {
                    return Ok(());
                }
                let (mut data, mut frames, mut flags) = (std::ptr::null_mut::<u8>(), 0u32, 0u32);
                capture.GetBuffer(&mut data, &mut frames, &mut flags, None, None).map_err(|e| lost("capture buffer", e))?;
                let silent = data.is_null() || flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0;
                let bytes: &[u8] =
                    if data.is_null() { &[] } else { std::slice::from_raw_parts(data, frames as usize * frame_bytes) };
                take(bytes, frames as usize, silent);
                capture.ReleaseBuffer(frames).map_err(|e| lost("releasing the capture buffer", e))?;
            }
        }
    }

    fn render(&mut self, fill: &mut dyn FnMut(&mut [u8], usize)) -> Result<(), StreamLost> {
        let Some(render) = &self.render else { return Err(StreamLost("not a render stream".into())) };
        let frame_bytes = self.format.frame_bytes();
        // No more than two device periods are kept queued, however long the
        // endpoint's buffer is: one the device takes before the next event
        // and one to spare if this thread comes late. What a driver's
        // larger buffer would add is only delay.
        let aim = self.format.period_frames.saturating_mul(RENDER_QUEUE_PERIODS).min(self.buffer_frames);
        // SAFETY: the documented render sequence: a part of the room left
        // in the endpoint buffer is asked for, written whole and released.
        unsafe {
            let queued = self.client.GetCurrentPadding().map_err(|e| lost("padding", e))?;
            let room = aim.saturating_sub(queued);
            if room == 0 {
                return Ok(());
            }
            let data = render.GetBuffer(room).map_err(|e| lost("render buffer", e))?;
            fill(std::slice::from_raw_parts_mut(data, room as usize * frame_bytes), room as usize);
            render.ReleaseBuffer(room, 0).map_err(|e| lost("releasing the render buffer", e))?;
        }
        Ok(())
    }

    fn stop(&mut self) {
        if self.started {
            self.started = false;
            // SAFETY: stopping a started client; a failure (the device is
            // gone) changes nothing for us.
            let _ = unsafe { self.client.Stop() };
        }
    }
}
