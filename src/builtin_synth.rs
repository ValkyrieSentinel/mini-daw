//! RuneDSP built into the DAW: `runedsp::Synth` (the Zig engine, linked
//! straight in) run as a graph node, no CLAP file needed.
//!
//! It is the same engine the plugin uses, so it sounds the same. Parameters
//! come from `SynthParams`, which the control thread changes with commands
//! and presets, and the audio thread changes with MIDI CC.

use std::sync::Arc;

use runedsp::{Synth, SynthEvent};

use crate::event::MidiEvent;
use crate::graph::{BlockInfo, Node};
use crate::synth_params::{ApplyCc, SynthParams};

pub struct RuneSynth {
    synth: Synth,
    /// The same parameters the synth reads, for MIDI CC.
    params: Arc<SynthParams>,
}

impl RuneSynth {
    /// Creates the engine (allocates, so call before audio starts) and
    /// applies the current parameters.
    pub fn new(sample_rate: f64, params: Arc<SynthParams>) -> Result<Self, String> {
        Ok(Self {
            synth: Synth::new(sample_rate, params.clone())?,
            params,
        })
    }

    pub fn params(&self) -> &Arc<SynthParams> {
        &self.params
    }
}

/// What a MIDI event means to the engine. A mapped control change sets its
/// parameter right here, at the moment it lands.
fn land(params: &SynthParams, ev: &MidiEvent) -> Option<SynthEvent> {
    if let Some((key, vel)) = ev.as_note_on() {
        Some(SynthEvent::NoteOn {
            key,
            velocity: vel as f32 / 127.0,
        })
    } else if let Some(key) = ev.as_note_off() {
        Some(SynthEvent::NoteOff { key })
    } else if ev.data[0] & 0xF0 == 0xB0 {
        match ev.data[1] {
            // all notes off / all sound off
            120 | 123 => Some(SynthEvent::AllNotesOff),
            cc => {
                params.apply_cc(cc, ev.data[2]);
                None
            }
        }
    } else {
        None
    }
}

impl Node for RuneSynth {
    fn name(&self) -> &str {
        "RuneDSP (built in)"
    }

    fn process(&mut self, info: &BlockInfo, events: &[MidiEvent], out_l: &mut [f32], out_r: &mut [f32]) {
        let n = info.frames.min(out_l.len()).min(out_r.len());
        let params = &self.params;
        // tempo and song position, for an LFO synced to the song
        let beat = info.playing.then_some(info.song_pos_beats);
        self.synth.set_transport(info.tempo, beat);
        self.synth.process(
            events,
            |ev| ev.offset as usize,
            |ev| land(params, ev),
            &mut out_l[..n],
            &mut out_r[..n],
        );
    }
}
