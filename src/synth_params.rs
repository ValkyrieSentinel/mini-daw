//! The built-in synth's parameters as the DAW uses them. The list itself,
//! the atomic store and the preset text format are `runedsp::params`; here
//! are the DAW's parts: A/B compare, the MIDI CC map and the built-in
//! presets.

pub use runedsp::params::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AbSlot {
    A,
    B,
}

pub struct AbBank {
    pub a: ParamSnapshot,
    pub b: ParamSnapshot,
    pub active: AbSlot,
}

impl AbBank {
    pub fn new(params: &SynthParams) -> Self {
        let snap = ParamSnapshot::capture(params);
        Self {
            a: snap.clone(),
            b: snap,
            active: AbSlot::A,
        }
    }

    pub fn active_slot(&self) -> AbSlot {
        self.active
    }

    pub fn store_current(&mut self, params: &SynthParams) {
        let snap = ParamSnapshot::capture(params);
        match self.active {
            AbSlot::A => self.a = snap,
            AbSlot::B => self.b = snap,
        }
    }

    pub fn copy_other_to_current(&mut self, params: &SynthParams) {
        match self.active {
            AbSlot::A => {
                self.a = self.b.clone();
                self.a.apply_to(params);
            }
            AbSlot::B => {
                self.b = self.a.clone();
                self.b.apply_to(params);
            }
        }
    }

    /// Switches to the other slot. What the knobs are at now is kept in the
    /// slot being left first, so going back finds it as it was.
    pub fn toggle(&mut self, params: &SynthParams) -> AbSlot {
        self.store_current(params);
        self.active = match self.active {
            AbSlot::A => {
                self.b.apply_to(params);
                AbSlot::B
            }
            AbSlot::B => {
                self.a.apply_to(params);
                AbSlot::A
            }
        };
        self.active
    }

    /// Switches to `slot`, keeping the knobs as they are now in the one left.
    pub fn select(&mut self, slot: AbSlot, params: &SynthParams) {
        if slot != self.active {
            self.store_current(params);
        }
        self.active = slot;
        match self.active {
            AbSlot::A => self.a.apply_to(params),
            AbSlot::B => self.b.apply_to(params),
        }
    }
}

/// Default MIDI CC mapping, the usual numbers on most keyboards.
pub const CC_MAP: &[(u8, &str)] = &[
    (1, "morph"),            // mod wheel
    (7, "gain"),             // volume
    (71, "resonance"),       // "timbre / harmonic content"
    (72, "env_release"),     // release time
    (73, "env_attack"),      // attack time
    (74, "cutoff"),          // "brightness"
    (91, "reverb_mix"),      // reverb send
    (93, "chorus_mix"),      // chorus send
];

fn cc_target(controller: u8) -> Option<&'static str> {
    CC_MAP.iter().find(|(cc, _)| *cc == controller).map(|(_, id)| *id)
}

/// Applies a MIDI control change to the synth's parameters if `CC_MAP` maps
/// it. Called on the audio thread. Returns true if it changed something.
pub trait ApplyCc {
    fn apply_cc(&self, controller: u8, value: u8) -> bool;
}

impl ApplyCc for SynthParams {
    fn apply_cc(&self, controller: u8, value: u8) -> bool {
        let Some(id) = cc_target(controller) else {
            return false;
        };
        let i = index_of(id).expect("CC map points at a known parameter");
        self.set(i, PARAMS[i].from_normalized(value as f32 / 127.0));
        true
    }
}

/// Built-in presets, in the same text format as preset files.
pub const BUILTIN_PRESETS: &[(&str, &str)] = &[
    ("init", ""),
    (
        "moog-bass",
        "filter_type = Ladder (Moog)
cutoff = 600
ladder_resonance = 2.2
ladder_drive = 4
master_saturation = 2.5
env_amount = 2200
env_attack = 0.002
env_decay = 0.22
env_sustain = 0.35
env_release = 0.12
shaper_drive = 1.5
sub_level = 0.6
sub_octave = 1
chorus_enabled = off
reverb_mix = 0.05
gain = 0
",
    ),
    (
        "pluck",
        "cutoff = 900
resonance = 3
env_amount = 4500
env_attack = 0.001
env_decay = 0.18
env_sustain = 0
env_release = 0.25
morph = 3
chorus_mix = 0.3
reverb_mix = 0.25
gain = -2
",
    ),
    (
        "pad",
        "cutoff = 2400
resonance = 0.7
env_attack = 0.4
env_decay = 1.2
env_sustain = 0.8
env_release = 2.5
morph = 6
lfo_rate = 0.25
chorus_enabled = on
chorus_mix = 0.6
chorus_depth = 18
reverb_mix = 0.55
reverb_feedback = 0.8
master_saturation = 1.5
gain = 0
",
    ),
    (
        "danger-kick",
        "filter_type = Ladder (Moog)
cutoff = 2600
ladder_resonance = 1.4
ladder_drive = 4.5
shaper_drive = 5.5
shaper_asym = 0.2
master_saturation = 2.8
morph = 0.5
env_attack = 0.001
env_decay = 0.22
env_sustain = 0.0
env_release = 0.14
env_amount = 1400
kick_punch_hz = 450
kick_punch_ms = 12
kick_body_hz = 90
kick_body_ms = 85
kick_click = 0.35
sub_level = 0.0
chorus_enabled = off
reverb_mix = 0.0
gain = -2
",
    ),
    (
        "supersaw-lead",
        "morph = 15
unison = 7
unison_detune = 35
unison_spread = 0.9
cutoff = 3800
resonance = 1.2
env_amount = 2500
env_attack = 0.004
env_decay = 0.35
env_sustain = 0.7
env_release = 0.35
lfo_rate = 5.5
lfo_to_pitch = 0.15
lfo_fade = 0.6
shaper_drive = 2.5
chorus_enabled = off
reverb_mix = 0.3
gain = -4
",
    ),
    (
        "glide-bass",
        "voice_mode = Legato
glide = 0.09
filter_type = Ladder (Moog)
morph = 13
unison = 3
unison_detune = 10
unison_spread = 0
cutoff = 380
ladder_resonance = 2.4
ladder_drive = 3.5
env_amount = 1800
env_attack = 0.002
env_decay = 0.25
env_sustain = 0.4
env_release = 0.1
shaper_drive = 4
master_saturation = 2.2
sub_level = 0.5
chorus_enabled = off
reverb_mix = 0.0
gain = 0
",
    ),
    (
        "wobble-bass",
        "voice_mode = Mono
filter_type = Ladder (Moog)
morph = 15
unison = 2
unison_detune = 15
unison_spread = 0
cutoff = 260
ladder_resonance = 2.8
ladder_drive = 5
lfo_sync = 8th
lfo_shape = Triangle
lfo_to_cutoff = 3
env_attack = 0.002
env_decay = 0.3
env_sustain = 1
env_release = 0.08
shaper_drive = 6
shaper_asym = 0.25
master_saturation = 2.6
sub_level = 0.4
chorus_enabled = off
reverb_mix = 0.0
gain = -3
",
    ),
    (
        "dark-pad",
        "morph = 9
unison = 5
unison_detune = 18
unison_spread = 1
noise = 0.04
cutoff = 1500
resonance = 1.6
lfo_rate = 0.15
lfo_shape = Triangle
lfo_to_cutoff = 0.8
lfo_to_morph = 3
env_attack = 1.2
env_decay = 1.5
env_sustain = 0.8
env_release = 3
chorus_enabled = on
chorus_mix = 0.5
chorus_depth = 16
reverb_mix = 0.6
reverb_feedback = 0.8
reverb_damp = 0.75
gain = 0
",
    ),
    (
        "vibrato-lead",
        "voice_mode = Legato
glide = 0.06
morph = 11
cutoff = 2600
resonance = 2
env_amount = 1200
env_attack = 0.01
env_decay = 0.4
env_sustain = 0.75
env_release = 0.3
lfo_rate = 5.8
lfo_to_pitch = 0.35
lfo_fade = 0.5
shaper_drive = 3
chorus_mix = 0.35
reverb_mix = 0.35
gain = -3
",
    ),
];

pub fn builtin_preset(name: &str) -> Option<&'static str> {
    BUILTIN_PRESETS.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, t)| *t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cc_map_points_at_known_parameters() {
        for (_, id) in CC_MAP {
            assert!(index_of(id).is_some(), "CC map points at unknown {id}");
        }
    }

    #[test]
    fn builtin_presets_load_cleanly() {
        for (name, text) in BUILTIN_PRESETS {
            let s = SynthParams::new();
            assert!(s.load_preset(text).is_empty(), "preset {name} has bad lines");
        }
        assert!(builtin_preset("Moog-Bass").is_some());
        // the presets that use the voice and LFO knobs really set them
        let s = SynthParams::new();
        s.load_preset(builtin_preset("wobble-bass").unwrap());
        assert_eq!(s.get_by_id("voice_mode"), Some(1.0));
        assert_eq!(s.get_by_id("lfo_sync"), Some(2.0));
        assert_eq!(s.get_by_id("lfo_shape"), Some(1.0));
        s.load_preset(builtin_preset("glide-bass").unwrap());
        assert_eq!(s.get_by_id("voice_mode"), Some(2.0));
        assert_eq!(s.get_by_id("unison"), Some(3.0));
    }

    #[test]
    fn cc_mapping_uses_the_skew() {
        let s = SynthParams::new();
        assert!(s.apply_cc(74, 127));
        assert_eq!(s.get_by_id("cutoff"), Some(20_000.0));
        assert!(s.apply_cc(74, 0));
        assert_eq!(s.get_by_id("cutoff"), Some(20.0));
        s.apply_cc(74, 64);
        let mid = s.get_by_id("cutoff").unwrap();
        // skewed: the middle of the knob is far below the middle of the range
        assert!(mid > 500.0 && mid < 2500.0, "{mid}");
        assert!(!s.apply_cc(20, 64)); // unmapped
    }

    #[test]
    fn ab_bank_switches_and_stores_snapshots() {
        let s = SynthParams::new();
        s.set_text("cutoff", "600").unwrap();
        let mut ab = AbBank::new(&s);
        assert_eq!(ab.active_slot(), AbSlot::A);

        assert_eq!(ab.toggle(&s), AbSlot::B);
        s.set_text("cutoff", "4200").unwrap();
        ab.store_current(&s);
        assert_eq!(s.get_by_id("cutoff"), Some(4200.0));

        assert_eq!(ab.toggle(&s), AbSlot::A);
        assert_eq!(s.get_by_id("cutoff"), Some(600.0));

        ab.select(AbSlot::B, &s);
        assert_eq!(s.get_by_id("cutoff"), Some(4200.0));
    }

    #[test]
    fn ab_keeps_what_was_changed_in_each_slot() {
        let p = SynthParams::new();
        let cutoff = index_of("cutoff").unwrap();
        p.set_text("cutoff", "500").unwrap();
        let mut ab = AbBank::new(&p);
        p.set_text("cutoff", "900").unwrap(); // tweaked A
        assert_eq!(ab.toggle(&p), AbSlot::B);
        assert_eq!(p.get(cutoff), 500.0); // B is the sound from before
        p.set_text("cutoff", "1500").unwrap(); // tweaked B
        assert_eq!(ab.toggle(&p), AbSlot::A);
        assert_eq!(p.get(cutoff), 900.0);
        ab.select(AbSlot::B, &p);
        assert_eq!(p.get(cutoff), 1500.0);
        ab.select(AbSlot::B, &p);
        assert_eq!(p.get(cutoff), 1500.0);
    }
}
