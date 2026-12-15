//! The system's own sound output, through cpal: WASAPI on Windows, Core Audio
//! on macOS, ALSA on Linux (which also reaches PipeWire and PulseAudio). No
//! JACK server needed. MIDI keyboards come in through midir: every MIDI input
//! found at start is opened and plays the selected track.
//!
//! It is guarded like the JACK side: a panic in the engine ends in silence
//! (see [`OutputFeeder`]), broken samples are muted, and xruns and a lost
//! device show up in the engine's status, where the control side picks them
//! up, autosaves and tells the user.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{
    BufferSize, ErrorKind, FromSample, SampleFormat, SizedSample, StreamConfig, SupportedBufferSize,
};
use rtrb::{Consumer, Producer, RingBuffer};

use std::sync::Arc;

use crate::engine::{EVENT_CAPACITY, Engine, EngineStatus, GuardedEngine, OutputLost};
use crate::event::{EventBuffer, MidiEvent};
use crate::rt;

/// Frames per block asked of the device when it lets us choose: about 5 ms at
/// 48 kHz, short enough for playing a keyboard.
const WANTED_BLOCK: u32 = 256;
/// The largest block the engine is set up for. Devices that hand out bigger
/// blocks are filled in pieces of this size.
pub const MAX_BLOCK: usize = 4096;
/// MIDI messages waiting between a keyboard and the audio thread.
const MIDI_QUEUE: usize = 1024;

/// The output device, opened but not playing yet.
pub struct Output {
    device: cpal::Device,
    config: StreamConfig,
    format: SampleFormat,
    name: String,
}

impl Output {
    /// Opens the default output device, or the first one whose name contains
    /// `wanted` (any case).
    pub fn open(wanted: Option<&str>) -> Result<Output, String> {
        let host = cpal::default_host();
        let device = match wanted {
            None => host
                .default_output_device()
                .ok_or("no sound output found on this computer")?,
            Some(w) => {
                let w = w.to_lowercase();
                let devices = host
                    .output_devices()
                    .map_err(|e| format!("cannot list sound outputs: {e}"))?;
                devices
                    .into_iter()
                    .find(|d| device_name(d).to_lowercase().contains(&w))
                    .ok_or_else(|| format!("no sound output named like {w:?} (see --list-devices)"))?
            }
        };
        let supported = device
            .default_output_config()
            .map_err(|e| format!("the sound output has no usable setting: {e}"))?;
        let mut config = supported.config();
        if let SupportedBufferSize::Range { min, max } = supported.buffer_size() {
            config.buffer_size = BufferSize::Fixed(WANTED_BLOCK.clamp(*min, (*max).max(*min)));
        }
        Ok(Output {
            name: device_name(&device),
            format: supported.sample_format(),
            device,
            config,
        })
    }

    pub fn sample_rate(&self) -> u32 {
        self.config.sample_rate
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// Frames per block, when the device says so.
    pub fn block(&self) -> Option<u32> {
        match self.config.buffer_size {
            BufferSize::Fixed(n) => Some(n),
            BufferSize::Default => None,
        }
    }
}

fn device_name(d: &cpal::Device) -> String {
    d.description()
        .map(|desc| desc.name().to_string())
        .unwrap_or_else(|_| "unknown output".into())
}

/// The names of the sound outputs, for `--list-devices`.
pub fn list_outputs() -> Result<Vec<String>, String> {
    let host = cpal::default_host();
    let devices = host
        .output_devices()
        .map_err(|e| format!("cannot list sound outputs: {e}"))?;
    Ok(devices.into_iter().map(|d| device_name(&d)).collect())
}

/// The sound output while it plays, with the MIDI inputs feeding it.
pub struct Running {
    stream: cpal::Stream,
    midi: Vec<midir::MidiInputConnection<()>>,
    midi_names: Vec<String>,
}

impl Running {
    /// The MIDI inputs that were opened.
    pub fn midi_inputs(&self) -> &[String] {
        &self.midi_names
    }

    /// Stops the sound. The engine is dropped with the stream.
    pub fn stop(self) -> Result<(), String> {
        let _ = self.stream.pause();
        drop(self.midi);
        drop(self.stream);
        Ok(())
    }
}

/// Starts the device with the engine in its callback, and opens every MIDI
/// input there is.
pub fn start(out: Output, engine: Engine) -> Result<Running, String> {
    let (tx, rx) = RingBuffer::<[u8; 3]>::new(MIDI_QUEUE);
    let channels = out.config.channels as usize;
    let stream = match out.format {
        SampleFormat::F32 => build::<f32>(&out, engine, rx, channels),
        SampleFormat::I16 => build::<i16>(&out, engine, rx, channels),
        SampleFormat::I32 => build::<i32>(&out, engine, rx, channels),
        SampleFormat::U16 => build::<u16>(&out, engine, rx, channels),
        SampleFormat::F64 => build::<f64>(&out, engine, rx, channels),
        other => return Err(format!("the sound output wants {other} samples, which mini-daw cannot make")),
    }?;
    stream
        .play()
        .map_err(|e| format!("cannot start the sound output: {e}"))?;
    let (midi, midi_names) = open_midi_inputs(tx);
    Ok(Running {
        stream,
        midi,
        midi_names,
    })
}

/// What runs inside the system output's callback: the engine and its scratch
/// buffers, all allocated before the stream starts. It turns the engine's
/// blocks into the device's interleaved samples, in pieces of at most
/// `MAX_BLOCK` frames, with the keyboards' notes at the start.
///
/// It is built to survive bugs, like the JACK side: the engine runs inside a
/// `GuardedEngine`, so a panic in it (or in a plugin) ends in silence and
/// sets `EngineStatus::audio_failed`, and NaN or overloud samples never reach
/// the device. Its own work is guarded the same way. A panic must not leave
/// the callback: on Linux and Windows it would end the system's audio thread
/// (the device then stops or repeats its last buffer, a stuck tone), and on
/// macOS Core Audio calls the callback from C, where a panic aborts the
/// whole program before the song can be saved.
pub struct OutputFeeder {
    engine: GuardedEngine,
    midi: Consumer<[u8; 3]>,
    live: EventBuffer,
    left: Vec<f32>,
    right: Vec<f32>,
    broken: bool,
}

impl OutputFeeder {
    /// `midi` brings the keyboards' messages in.
    pub fn new(engine: Engine, midi: Consumer<[u8; 3]>) -> Self {
        OutputFeeder {
            engine: GuardedEngine::new(engine),
            midi,
            live: EventBuffer::with_capacity(EVENT_CAPACITY),
            left: vec![0.0; MAX_BLOCK],
            right: vec![0.0; MAX_BLOCK],
            broken: false,
        }
    }

    pub fn status(&self) -> &Arc<EngineStatus> {
        self.engine.status()
    }

    /// Fills one device buffer of `channels` interleaved channels. Never
    /// panics and never allocates; silence once something went wrong.
    pub fn fill<T: SizedSample + FromSample<f32>>(&mut self, data: &mut [T], channels: usize) {
        self.engine.status().note_output_block();
        if !self.broken {
            let ok = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                self.render(data, channels)
            }))
            .is_ok();
            if ok {
                return;
            }
            self.broken = true;
            self.engine.status().set_audio_failed();
        }
        data.fill(T::EQUILIBRIUM);
    }

    fn render<T: SizedSample + FromSample<f32>>(&mut self, data: &mut [T], channels: usize) {
        let _audio = rt::AudioScope::enter();
        crate::dsp::denormal::flush_to_zero();
        if channels == 0 {
            data.fill(T::EQUILIBRIUM);
            return;
        }
        let frames = data.len() / channels;
        // a partial frame at the end, if a device ever hands one out
        data[frames * channels..].fill(T::EQUILIBRIUM);
        let mut done = 0;
        while done < frames {
            let n = (frames - done).min(MAX_BLOCK);
            self.live.clear();
            // keyboard notes go at the start of the first piece
            while let Ok(bytes) = self.midi.pop() {
                if let Some(ev) = MidiEvent::from_bytes(0, &bytes) {
                    self.live.push(ev);
                }
            }
            let (l, r) = (&mut self.left[..n], &mut self.right[..n]);
            l.fill(0.0);
            r.fill(0.0);
            // a panic in the engine or a plugin ends in silence, see GuardedEngine
            self.engine.process(self.live.as_slice(), l, r);
            let block = &mut data[done * channels..(done + n) * channels];
            for (i, frame) in block.chunks_mut(channels).enumerate() {
                match frame {
                    [] => {}
                    [mono] => *mono = T::from_sample(0.5 * (l[i] + r[i])),
                    [a, b, rest @ ..] => {
                        *a = T::from_sample(l[i]);
                        *b = T::from_sample(r[i]);
                        for s in rest {
                            *s = T::from_sample(0.0f32);
                        }
                    }
                }
            }
            done += n;
        }
    }
}

/// What the sound output reports besides samples. Called on the system's
/// audio thread on some systems, so it only touches atomics: the control
/// side reads them, tells the user and autosaves (`Studio::guard`).
pub fn on_stream_error(status: &EngineStatus, kind: ErrorKind) {
    match kind {
        ErrorKind::Xrun => status.note_xrun(),
        ErrorKind::DeviceNotAvailable => status.set_output_lost(OutputLost::DeviceGone),
        ErrorKind::StreamInvalidated => status.set_output_lost(OutputLost::Invalidated),
        ErrorKind::HostUnavailable => status.set_output_lost(OutputLost::HostGone),
        // the stream followed the default device to a new one and plays on
        ErrorKind::DeviceChanged => {}
        _ => status.note_output_error(),
    }
}

fn build<T: SizedSample + FromSample<f32>>(
    out: &Output,
    engine: Engine,
    midi: Consumer<[u8; 3]>,
    channels: usize,
) -> Result<cpal::Stream, String> {
    let status = engine.status().clone();
    let feeder = OutputFeeder::new(engine, midi);
    // The engine is handed to the callback only once the stream exists, so a
    // device that refuses the short block can be asked again with its own.
    let try_build = |config: StreamConfig| {
        let (tx, mut rx) = RingBuffer::<OutputFeeder>::new(1);
        let mut state: Option<OutputFeeder> = None;
        let status = status.clone();
        out.device
            .build_output_stream(
                config,
                move |data: &mut [T], _: &cpal::OutputCallbackInfo| {
                    if state.is_none() {
                        state = rx.pop().ok();
                    }
                    match &mut state {
                        Some(feeder) => feeder.fill(data, channels),
                        None => data.fill(T::EQUILIBRIUM),
                    }
                },
                move |e: cpal::Error| on_stream_error(&status, e.kind()),
                None,
            )
            .map(|s| (s, tx))
    };
    let (stream, mut tx) = match try_build(out.config) {
        Ok(ok) => ok,
        Err(first) if out.config.buffer_size != BufferSize::Default => {
            let config = StreamConfig {
                buffer_size: BufferSize::Default,
                ..out.config
            };
            try_build(config).map_err(|_| format!("cannot open the sound output: {first}"))?
        }
        Err(e) => return Err(format!("cannot open the sound output: {e}")),
    };
    if tx.push(feeder).is_err() {
        return Err("cannot hand the engine to the sound output".into());
    }
    Ok(stream)
}

/// Opens every MIDI input. Each message goes to the audio thread through `tx`.
fn open_midi_inputs(tx: Producer<[u8; 3]>) -> (Vec<midir::MidiInputConnection<()>>, Vec<String>) {
    let mut conns = Vec::new();
    let mut names = Vec::new();
    let probe = match midir::MidiInput::new("mini-daw") {
        Ok(m) => m,
        Err(e) => {
            eprintln!("no MIDI inputs: {e}");
            return (conns, names);
        }
    };
    let ports = probe.ports();
    // one producer, shared by the inputs' callbacks, each on its own thread
    let tx = std::sync::Arc::new(std::sync::Mutex::new(tx));
    for port in &ports {
        let name = probe.port_name(port).unwrap_or_else(|_| "MIDI input".into());
        // our own ports and the system's loopback are not keyboards
        if name.starts_with("mini-daw") || name.contains("Midi Through") {
            continue;
        }
        let input = match midir::MidiInput::new("mini-daw") {
            Ok(m) => m,
            Err(_) => continue,
        };
        let tx = tx.clone();
        let cb = move |_stamp: u64, bytes: &[u8], _: &mut ()| {
            if MidiEvent::from_bytes(0, bytes).is_none() {
                return;
            }
            let mut msg = [0u8; 3];
            let n = bytes.len().min(3);
            msg[..n].copy_from_slice(&bytes[..n]);
            if let Ok(mut tx) = tx.lock() {
                let _ = tx.push(msg);
            }
        };
        match input.connect(port, "mini-daw-in", cb, ()) {
            Ok(c) => {
                conns.push(c);
                names.push(name);
            }
            Err(e) => eprintln!("could not open MIDI input {name}: {e}"),
        }
    }
    (conns, names)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::{BlockInfo, Graph, Node, TrackSetup};
    use crate::sequence::Sequence;
    use crate::transport::Transport;
    use std::time::{Duration, Instant};

    /// Plays 0.5 for `ok_blocks` blocks, then panics (a bug in a node or a
    /// plugin), or puts out NaN when `nan` is set.
    struct Bomb {
        blocks: u32,
        ok_blocks: u32,
        nan: bool,
    }
    impl Node for Bomb {
        fn name(&self) -> &str {
            "bomb"
        }
        fn process(&mut self, _: &BlockInfo, _: &[MidiEvent], l: &mut [f32], r: &mut [f32]) {
            self.blocks += 1;
            if self.blocks > self.ok_blocks {
                if self.nan {
                    l.fill(f32::NAN);
                    r.fill(f32::NAN);
                    return;
                }
                panic!("a bug in a node (this panic is part of the test)");
            }
            l.fill(0.5);
            r.fill(0.5);
        }
    }

    fn engine(ok_blocks: u32, nan: bool) -> Engine {
        let mut g = Graph::new(256);
        let node = Box::new(Bomb { blocks: 0, ok_blocks, nan });
        g.add_track(TrackSetup::new("bomb", node, Sequence::empty()));
        Engine::new(g, Transport::new(48_000.0, 120.0)).0
    }

    fn feeder(ok_blocks: u32, nan: bool) -> (OutputFeeder, Producer<[u8; 3]>) {
        let (tx, rx) = RingBuffer::new(MIDI_QUEUE);
        (OutputFeeder::new(engine(ok_blocks, nan), rx), tx)
    }

    #[test]
    fn a_panic_in_the_engine_ends_in_silence_on_the_system_output() {
        let (mut f, mut keys) = feeder(6, false);
        let mut data = vec![0.0f32; 2 * 256];
        // the master limiter's look-ahead delays the sound by a block or two
        for _ in 0..4 {
            f.fill(&mut data, 2);
        }
        assert!(data.iter().any(|x| *x != 0.0), "no sound before the bug");
        assert!(!f.status().audio_failed());
        // the callback goes on after the panic, keyboard notes included
        for i in 0..6u8 {
            let _ = keys.push([0x90, 60 + i, 100]);
            data.fill(9.0);
            f.fill(&mut data, 2);
        }
        assert!(f.status().audio_failed(), "the failure was not reported");
        assert!(data.iter().all(|x| *x == 0.0), "not silent after the failure");
        assert_eq!(f.status().output_blocks(), 10);
    }

    #[test]
    fn silence_after_a_failure_is_each_formats_own_silence() {
        let (mut f, _keys) = feeder(0, false);
        let mut i16s = vec![7i16; 6 * 100];
        f.fill(&mut i16s, 6);
        assert!(f.status().audio_failed());
        assert!(i16s.iter().all(|x| *x == 0));
        // unsigned samples are silent in the middle of their range
        let mut u16s = vec![0u16; 101];
        f.fill(&mut u16s, 1);
        assert!(u16s.iter().all(|x| *x == 32768), "{:?}", &u16s[..4]);
    }

    #[test]
    fn nan_never_reaches_the_device() {
        let (mut f, _keys) = feeder(1, true);
        let mut data = vec![0.0f32; 2 * 300];
        for _ in 0..8 {
            f.fill(&mut data, 2);
            assert!(data.iter().all(|x| x.is_finite()), "NaN reached the device");
        }
        assert!(data.iter().all(|x| *x == 0.0));
        assert!(f.status().bad_blocks() > 0);
        assert!(!f.status().audio_failed());
    }

    #[test]
    fn odd_buffers_do_not_trip_the_callback() {
        let (mut f, _keys) = feeder(u32::MAX, false);
        // no channels, a partial frame at the end, mono, 5.1, more than
        // MAX_BLOCK frames at once
        let mut none = vec![3.0f32; 8];
        f.fill(&mut none, 0);
        assert!(none.iter().all(|x| *x == 0.0));
        let mut partial = vec![3.0f32; 2 * 64 + 1];
        f.fill(&mut partial, 2);
        assert_eq!(partial[2 * 64], 0.0);
        let mut mono = vec![0.0f32; 333];
        f.fill(&mut mono, 1);
        let mut surround = vec![3.0f32; 6 * 64];
        f.fill(&mut surround, 6);
        assert!(surround.chunks(6).all(|fr| fr[2..].iter().all(|x| *x == 0.0)));
        let mut long = vec![0.0f32; 2 * (MAX_BLOCK + 17)];
        f.fill(&mut long, 2);
        assert!(long.iter().all(|x| x.abs() <= 1.0));
        assert!(!f.status().audio_failed());
    }

    #[test]
    fn stream_errors_land_in_the_status() {
        let st = EngineStatus::default();
        on_stream_error(&st, ErrorKind::Xrun);
        on_stream_error(&st, ErrorKind::Xrun);
        on_stream_error(&st, ErrorKind::BackendError);
        on_stream_error(&st, ErrorKind::DeviceChanged);
        assert_eq!(st.xruns(), 2);
        assert_eq!(st.output_errors(), 1);
        assert_eq!(st.output_lost(), None);
        on_stream_error(&st, ErrorKind::DeviceNotAvailable);
        assert_eq!(st.output_lost(), Some(OutputLost::DeviceGone));
    }

    /// The whole way through a real system stream: the engine panics on the
    /// system's audio thread, and the device keeps getting (silent) blocks.
    /// Uses ALSA's "null" device where there is one (Linux); skipped where
    /// no such output exists.
    #[test]
    fn a_real_stream_keeps_running_after_an_engine_panic() {
        let out = match Output::open(Some("discard")).or_else(|_| Output::open(Some("null"))) {
            Ok(o) => o,
            Err(e) => {
                eprintln!("skipped, no null sound output here: {e}");
                return;
            }
        };
        let blocks_before_bug = 20;
        let e = engine(blocks_before_bug, false);
        let status = e.status().clone();
        let running = match start(out, e) {
            Ok(r) => r,
            Err(e) => {
                eprintln!("skipped, the null output does not play here: {e}");
                return;
            }
        };
        let deadline = Instant::now() + Duration::from_secs(5);
        while !status.audio_failed() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(status.audio_failed(), "the panic was not caught (or never came)");
        let after_failure = status.output_blocks();
        std::thread::sleep(Duration::from_millis(300));
        assert!(
            status.output_blocks() > after_failure,
            "the system's audio thread stopped after the panic"
        );
        running.stop().unwrap();
    }
}
