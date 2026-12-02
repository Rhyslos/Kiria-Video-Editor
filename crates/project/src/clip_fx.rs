//! A sound clip's own EQ and clean-up (format 47): the same effects as a
//! track's, applied to that clip alone before its volume, pan, lines and
//! fades, so one noisy take can be cleaned without touching the rest of
//! its track. Set by [`crate::Command::SetClipFx`], on sound clips of
//! recordings only; a split keeps them on both parts. Also whether a clip
//! played at another speed keeps its pitch (format 48), and a voice and a
//! bitcrusher (format 56).

use crate::track_sound::{Cleanup, Eq, TrackSound};
use serde::{Deserialize, Serialize};

/// A clip's own sound effects. The default has both off.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ClipFx {
    pub eq: Eq,
    pub cleanup: Cleanup,
    /// Played faster or slower, the sound keeps its pitch (format 48)
    /// instead of going higher or lower like tape. Not with a speed ramp,
    /// whose pitch follows the speed.
    #[serde(skip_serializing_if = "crate::defaults::is_default")]
    pub keep_pitch: bool,
    /// The sound made to come through something (format 56), after the EQ
    /// and clean-up.
    #[serde(skip_serializing_if = "crate::defaults::is_default")]
    pub voice: VoiceStyle,
    /// The sound brought to fewer levels and a lower rate (format 56),
    /// after the voice.
    #[serde(skip_serializing_if = "crate::defaults::is_default")]
    pub crush: Crush,
    /// A slow wave through the sound (format 57), after the crush.
    #[serde(skip_serializing_if = "crate::defaults::is_default")]
    pub modulation: Modulation,
    /// The sound winds up from a halt over its first moments, as a tape
    /// started (format 58).
    #[serde(skip_serializing_if = "crate::defaults::is_default")]
    pub tape_start: bool,
    /// The sound slows to a halt over its last moments, as a tape stopped
    /// (format 58).
    #[serde(skip_serializing_if = "crate::defaults::is_default")]
    pub tape_stop: bool,
    /// Its first eighth of a second played four times, then on (format 58).
    #[serde(skip_serializing_if = "crate::defaults::is_default")]
    pub stutter: bool,
}

/// A slow wave through a sound.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum Modulation {
    #[default]
    Off,
    /// A few copies a little late and wavering: one voice as several.
    Chorus,
    /// One copy a few milliseconds late, swept and fed back: a whoosh.
    Flanger,
    /// A sweep of notches through the sound.
    Phaser,
    /// Its volume wobbling five times a second.
    Tremolo,
}

impl Modulation {
    pub const ALL: [Modulation; 5] = [
        Modulation::Off,
        Modulation::Chorus,
        Modulation::Flanger,
        Modulation::Phaser,
        Modulation::Tremolo,
    ];

    /// Its name in the interface.
    pub fn name(self) -> &'static str {
        match self {
            Modulation::Off => "Off",
            Modulation::Chorus => "Chorus",
            Modulation::Flanger => "Flanger",
            Modulation::Phaser => "Phaser",
            Modulation::Tremolo => "Tremolo",
        }
    }
}

/// What a sound is made to come through.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum VoiceStyle {
    /// As it was recorded.
    #[default]
    Off,
    /// A phone line: 300 Hz to 3.4 kHz, one channel, a little driven.
    Telephone,
    /// A small radio: 500 Hz to 4.5 kHz, driven.
    Radio,
    /// A loud-hailer: a narrow, harsh band, one channel, driven hard.
    Megaphone,
    /// Heard from under water: only the lows, the deepest lifted.
    Underwater,
    /// A robot: buzzed on and off fifty times a second and rung through
    /// a short metal comb.
    Robot,
}

impl VoiceStyle {
    pub const ALL: [VoiceStyle; 6] = [
        VoiceStyle::Off,
        VoiceStyle::Telephone,
        VoiceStyle::Radio,
        VoiceStyle::Megaphone,
        VoiceStyle::Underwater,
        VoiceStyle::Robot,
    ];

    /// Its name in the interface.
    pub fn name(self) -> &'static str {
        match self {
            VoiceStyle::Off => "Off",
            VoiceStyle::Telephone => "Telephone",
            VoiceStyle::Radio => "Radio",
            VoiceStyle::Megaphone => "Megaphone",
            VoiceStyle::Underwater => "Underwater",
            VoiceStyle::Robot => "Robot",
        }
    }
}

/// How far a sound is crushed: fewer levels and each sample held longer,
/// as an old games console played it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum Crush {
    #[default]
    Off,
    /// 10 bits, half the rate.
    Light,
    /// 6 bits, a quarter of the rate.
    Heavy,
    /// 4 bits, an eighth of the rate.
    Crushed,
}

impl Crush {
    pub const ALL: [Crush; 4] = [Crush::Off, Crush::Light, Crush::Heavy, Crush::Crushed];

    /// Its name in the interface.
    pub fn name(self) -> &'static str {
        match self {
            Crush::Off => "Off",
            Crush::Light => "Light",
            Crush::Heavy => "Heavy",
            Crush::Crushed => "Crushed",
        }
    }
}

impl ClipFx {
    /// Whether any changes the sound.
    pub fn is_on(&self) -> bool {
        self.eq.on
            || self.cleanup.on
            || self.voice != VoiceStyle::Off
            || self.crush != Crush::Off
            || self.modulation != Modulation::Off
            || self.tape_start
            || self.tape_stop
            || self.stutter
    }

    /// Whether `clip`'s sound is shifted back to its own pitch: kept, and
    /// played at one speed other than normal.
    pub fn keeps_pitch(clip: &crate::Clip) -> bool {
        clip.fx.keep_pitch && clip.ramp.is_empty() && clip.speed != crate::Speed::NORMAL
    }

    /// Refuses settings a track's EQ or clean-up would refuse.
    pub fn check(&self) -> diag::Result<()> {
        TrackSound {
            eq: self.eq,
            cleanup: self.cleanup.clone(),
            ..TrackSound::default()
        }
        .check()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn off_at_first_and_checked_as_a_tracks() {
        let mut fx = ClipFx::default();
        assert!(!fx.is_on());
        assert!(fx.check().is_ok());
        fx.eq.on = true;
        assert!(fx.is_on());
        fx.eq.bands[0].gain_mdb = 40_000;
        assert!(fx.check().is_err(), "over +24 dB");
        let robot = ClipFx {
            voice: VoiceStyle::Robot,
            ..ClipFx::default()
        };
        assert!(robot.is_on());
        let crushed = ClipFx {
            crush: Crush::Heavy,
            ..ClipFx::default()
        };
        assert!(crushed.is_on());
    }
}
