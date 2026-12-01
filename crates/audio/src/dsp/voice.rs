//! Voices and lo-fi for a sound clip: a sound made to come through a
//! telephone, a small radio or a megaphone, heard from under water, or
//! made a robot's; and a bitcrusher, fewer levels and a lower rate, as an
//! old games console played sound.
//!
//! Each runs sample by sample on blocks of any length and never allocates
//! after it is made (the robot's metallic ring has a short line of its
//! own, made with it).

use super::biquad::{Biquad, Coefs};
use project::clip_fx::{Crush, VoiceStyle};

/// The robot's metallic ring: a comb this long (seconds), fed back this
/// much.
const RING_SECONDS: f32 = 0.006;
const RING_BACK: f32 = 0.55;

/// The robot's buzz: the sound turned on and off at this many hertz.
const BUZZ_HZ: f32 = 50.0;

/// A voice effect.
#[derive(Debug)]
pub struct Voice {
    style: VoiceStyle,
    rate: f32,
    /// Two of each, so 24 dB an octave.
    low_cut: [Biquad; 2],
    high_cut: [Biquad; 2],
    peak: Biquad,
    /// How hard it is pushed into a soft clip, and how far back down.
    drive: f32,
    /// The robot's buzz, where it is in its turn (0-1).
    phase: f32,
    /// The robot's ring: past samples, left and right, and where the next goes.
    ring: Vec<[f32; 2]>,
    at: usize,
}

impl Voice {
    /// Made off the real-time thread: it allocates.
    pub fn new(rate: f32, style: VoiceStyle) -> Voice {
        let ring = ((RING_SECONDS * rate) as usize).max(1);
        let mut v = Voice {
            style,
            rate,
            low_cut: [Biquad::default(); 2],
            high_cut: [Biquad::default(); 2],
            peak: Biquad::default(),
            drive: 1.0,
            phase: 0.0,
            ring: vec![[0.0; 2]; ring],
            at: 0,
        };
        v.set(style);
        v
    }

    /// Which voice it is.
    pub fn style(&self) -> VoiceStyle {
        self.style
    }

    /// Changes the voice. Never allocates.
    pub fn set(&mut self, style: VoiceStyle) {
        self.style = style;
        let rate = self.rate;
        let band = |low: f32, high: f32| {
            (
                Coefs::high_pass(rate, low, 0.707),
                Coefs::low_pass(rate, high, 0.707),
            )
        };
        let ((low, high), peak, drive) = match style {
            VoiceStyle::Off => ((Coefs::THROUGH, Coefs::THROUGH), Coefs::THROUGH, 1.0),
            VoiceStyle::Telephone => (band(300.0, 3_400.0), Coefs::peak(rate, 1_500.0, 1.0, 3.0), 2.5),
            VoiceStyle::Radio => (band(500.0, 4_500.0), Coefs::peak(rate, 1_800.0, 1.0, 6.0), 2.0),
            VoiceStyle::Megaphone => (band(600.0, 3_000.0), Coefs::peak(rate, 1_500.0, 2.0, 9.0), 6.0),
            VoiceStyle::Underwater => (
                (Coefs::THROUGH, Coefs::low_pass(rate, 450.0, 0.707)),
                Coefs::peak(rate, 150.0, 0.8, 5.0),
                1.0,
            ),
            VoiceStyle::Robot => (band(120.0, 6_000.0), Coefs::THROUGH, 1.5),
        };
        for f in &mut self.low_cut {
            f.coefs = low;
        }
        for f in &mut self.high_cut {
            f.coefs = high;
        }
        self.peak.coefs = peak;
        self.drive = drive;
    }

    /// Runs `l` and `r` through it, in place.
    pub fn process(&mut self, l: &mut [f32], r: &mut [f32]) {
        if self.style == VoiceStyle::Off {
            return;
        }
        let n = l.len().min(r.len());
        let (l, r) = (&mut l[..n], &mut r[..n]);
        // A telephone and a megaphone are one speaker: one channel.
        if matches!(self.style, VoiceStyle::Telephone | VoiceStyle::Megaphone) {
            for (a, b) in l.iter_mut().zip(r.iter_mut()) {
                let m = 0.5 * (*a + *b);
                *a = m;
                *b = m;
            }
        }
        for f in self.low_cut.iter_mut().chain(self.high_cut.iter_mut()) {
            if !f.is_through() {
                f.process(0, l);
                f.process(1, r);
            }
        }
        if !self.peak.is_through() {
            self.peak.process(0, l);
            self.peak.process(1, r);
        }
        if self.style == VoiceStyle::Robot {
            let step = BUZZ_HZ / self.rate;
            let ring = self.ring.len();
            for (a, b) in l.iter_mut().zip(r.iter_mut()) {
                // Buzzed by a square-ish wave, then rung through a comb.
                let buzz = 0.5 + 0.5 * (std::f32::consts::TAU * self.phase).sin().signum();
                self.phase = (self.phase + step).fract();
                let past = self.ring[self.at];
                let (x, y) = (*a * buzz + RING_BACK * past[0], *b * buzz + RING_BACK * past[1]);
                self.ring[self.at] = [x, y];
                self.at = (self.at + 1) % ring;
                *a = x * (1.0 - RING_BACK);
                *b = y * (1.0 - RING_BACK);
            }
        }
        if self.drive > 1.0 {
            let back = 1.0 / self.drive.tanh();
            for s in l.iter_mut().chain(r.iter_mut()) {
                *s = (*s * self.drive).tanh() * back;
            }
        }
    }
}

/// A bitcrusher: each sample held for a few, and brought to fewer levels.
#[derive(Debug)]
pub struct Crusher {
    crush: Crush,
    /// How many samples each one is held for, and how many levels either
    /// side of none.
    hold: u32,
    levels: f32,
    held: [f32; 2],
    count: u32,
}

impl Crusher {
    pub fn new(crush: Crush) -> Crusher {
        let mut c = Crusher {
            crush,
            hold: 1,
            levels: 32_768.0,
            held: [0.0; 2],
            count: 0,
        };
        c.set(crush);
        c
    }

    /// How crushed it is.
    pub fn crush(&self) -> Crush {
        self.crush
    }

    /// Changes how crushed. Never allocates.
    pub fn set(&mut self, crush: Crush) {
        self.crush = crush;
        let (hold, bits) = match crush {
            Crush::Off => (1, 16),
            Crush::Light => (2, 10),
            Crush::Heavy => (4, 6),
            Crush::Crushed => (8, 4),
        };
        self.hold = hold;
        self.levels = (1u32 << (bits - 1)) as f32;
    }

    /// Runs `l` and `r` through it, in place.
    pub fn process(&mut self, l: &mut [f32], r: &mut [f32]) {
        if self.crush == Crush::Off {
            return;
        }
        for (a, b) in l.iter_mut().zip(r.iter_mut()) {
            if self.count == 0 {
                self.held = [
                    (*a * self.levels).round() / self.levels,
                    (*b * self.levels).round() / self.levels,
                ];
            }
            self.count = (self.count + 1) % self.hold;
            *a = self.held[0];
            *b = self.held[1];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dsp::biquad::tests::{RATE, measured_db};

    fn through(style: VoiceStyle, freq: f32) -> f32 {
        let mut v = Voice::new(RATE, style);
        measured_db(
            |block| {
                let mut right = block.to_vec();
                // Quiet, so the drive barely bends it.
                for s in block.iter_mut() {
                    *s *= 0.05;
                }
                for s in right.iter_mut() {
                    *s *= 0.05;
                }
                v.process(block, &mut right);
                for s in block.iter_mut() {
                    *s /= 0.05;
                }
            },
            freq,
        )
    }

    #[test]
    fn a_telephone_keeps_the_voice_band_and_cuts_the_rest() {
        let middle = through(VoiceStyle::Telephone, 1_000.0);
        assert!(middle > -3.0, "{middle}");
        assert!(through(VoiceStyle::Telephone, 80.0) < middle - 24.0);
        assert!(through(VoiceStyle::Telephone, 10_000.0) < middle - 24.0);
    }

    #[test]
    fn under_water_only_the_lows_come_through() {
        let low = through(VoiceStyle::Underwater, 150.0);
        assert!(through(VoiceStyle::Underwater, 3_000.0) < low - 30.0);
    }

    #[test]
    fn off_leaves_the_sound_and_a_robot_buzzes() {
        let mut off = Voice::new(RATE, VoiceStyle::Off);
        let (mut l, mut r) = (vec![0.3f32; 512], vec![-0.2f32; 512]);
        off.process(&mut l, &mut r);
        assert!(l.iter().all(|s| *s == 0.3) && r.iter().all(|s| *s == -0.2));
        let mut robot = Voice::new(RATE, VoiceStyle::Robot);
        let tone: Vec<f32> = (0..4_800)
            .map(|i| 0.3 * (std::f32::consts::TAU * 440.0 * i as f32 / RATE).sin())
            .collect();
        let (mut l, mut r) = (tone.clone(), tone.clone());
        robot.process(&mut l, &mut r);
        // Much quieter while the buzz is off: the second half of every
        // 20 ms (960 samples).
        let energy = |from: usize| l[from..from + 480].iter().map(|s| s * s).sum::<f32>();
        for period in 1..4 {
            let (on, off) = (energy(period * 960 + 40), energy(period * 960 + 480 + 40));
            assert!(on > 2.5 * off, "on {on}, off {off}");
        }
        assert!(robot.ring.len() == (RING_SECONDS * RATE) as usize);
    }

    #[test]
    fn a_crusher_holds_samples_and_rounds_them() {
        let mut c = Crusher::new(Crush::Crushed);
        let ramp: Vec<f32> = (0..64).map(|i| i as f32 / 64.0 - 0.5).collect();
        let (mut l, mut r) = (ramp.clone(), ramp.clone());
        c.process(&mut l, &mut r);
        // Held for eight samples at a time, on eighths.
        assert!(l.chunks(8).all(|c| c.iter().all(|s| *s == c[0])));
        assert!(l.iter().all(|s| (s * 8.0 - (s * 8.0).round()).abs() < 1e-6));
        let mut off = Crusher::new(Crush::Off);
        let mut same = ramp.clone();
        off.process(&mut same, &mut r);
        assert_eq!(same, ramp);
    }
}
