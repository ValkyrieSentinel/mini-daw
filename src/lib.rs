//! mini-daw: a small DAW around the RuneDSP synth. The sound (synth,
//! parameters, effects, dsp) comes from the `runedsp` crate; this is the rest.
//!
//! - `graph`: tracks (instrument, clip, channel strip) summed into the master
//! - `mixer`: volume, pan, mute, solo, sends and meters, shared lock-free
//! - `fx`: `runedsp::fx` (insert effects on tracks and the master, the shared
//!   reverb) and effect presets as files
//! - `transport`: play/stop/locate and the musical clock
//! - `sequence`: looped MIDI clips (demo or MIDI file) and their sequencer
//! - `project`: a song as text: tracks, instruments, clips, mixer settings
//! - `builtin_synth` / `synth_params`: `runedsp::Synth` as a native
//!   instrument, with its MIDI CC mapping, A/B compare and presets
//! - `clap_host`: loads a CLAP plugin (such as runedsp) and runs it as a node
//! - `engine`: the audio-thread loop tying these together, controlled through
//!   a lock-free command queue
//! - `jack_backend` / `system_audio` / `offline`: where the audio goes, JACK,
//!   the system's own output, or a file
//! - `control`: the typed commands, recording and export, shared by the
//!   terminal and the window
//! - `gui` (feature `gui`): the window
//! - `export`: the song (or one track) to WAV, FLAC, MP3 or MIDI
//! - `midi_out`: clips to a MIDI file
//! - `notation`: notes and a synth sound written as text (the code page)
//! - `rt`: checks of the real-time rule (allocation counter, trace points)
//! - `recovery`: safe saving, autosave and recovery, the crash log
//! - `dsp`: `runedsp::dsp`: oversampling, true peak, the master limiter, the
//!   loudness meter, dither, FTZ/DAZ
//!
//! Real-time rule for everything called from `Engine::process`: no
//! allocation, no locks, no I/O. Buffers are sized up front.

#[cfg(feature = "builtin-synth")]
pub mod builtin_synth;
pub mod clap_host;
pub mod control;
pub use runedsp::dsp;
pub mod engine;
pub mod event;
pub mod export;
pub mod fx;
pub mod graph;
#[cfg(feature = "gui")]
pub mod gui;
#[cfg(feature = "jack")]
pub mod jack_backend;
pub mod midi_out;
pub mod mixer;
pub mod notation;
pub mod offline;
pub mod project;
pub mod recovery;
pub mod rt;
pub mod sequence;
#[cfg(feature = "system-audio")]
pub mod system_audio;
pub mod synth_params;
pub mod transport;
