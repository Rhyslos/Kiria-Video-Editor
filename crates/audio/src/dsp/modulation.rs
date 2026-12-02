//! Modulation for a sound clip: chorus (a few copies a little late and
//! wavering, so one voice sounds like several), flanger (one copy a few
//! milliseconds late, swept and fed back: a jet's whoosh), phaser (a
//! sweep of notches through the sound) and tremolo (its volume wobbling).
//!
//! Each runs sample by sample on blocks of any length. Its slow wave (the
//! LFO) carries on from block to block, so a sound read in pieces is the
//! same as read whole; its lines are made with it, so nothing allocates
//! afterwards.

use project::clip_fx::Modulation;
use std::f32::consts::TAU;

/// The longest delay a line holds, in seconds.
const LONGEST: f32 = 0.05;

/// A line of past samples, read between them in a straight line.
#[derive(Debug)]
struct Line {
    past: Vec<f32>,
    at: usize,
}

impl Line {
    fn new(length: usize) -> Line {
        Line {
            past: vec![0.0; length.max(2)],
            at: 0,
        }
    }

    fn push(&mut self, x: f32) {
        self.past[self.at] = x;
        self.at = (self.at + 1) % self.past.len();
    }

    /// The sample `back` samples ago (at least one), between samples.
    fn read(&self, back: f32) -> f32 {
        let n = self.past.len();
        let back = back.clamp(1.0, (n - 1) as f32);
        let whole = back.floor();
        let part = back - whole;
        let i = (self.at + n - whole as usize) % n;
        let j = (i + n - 1) % n;
        self.past[i] * (1.0 - part) + self.past[j] * part
    }
}

/// A first-order all-pass filter's memory, for the phaser.
#[derive(Debug, Clone, Copy, Default)]
struct AllPass {
    x1: f32,
    y1: f32,
}

impl AllPass {
    fn tick(&mut self, a: f32, x: f32) -> f32 {
        let y = a * x + self.x1 - a * self.y1;
        self.x1 = x;
        self.y1 = y;
        y
    }
}

/// Modulation on a clip.
#[derive(Debug)]
pub struct Modulate {
    kind: Modulation,
    rate: f32,
    /// Where the slow wave is in its turn (0-1).
    phase: f32,
    lines: [Line; 2],
    /// The phaser's six stages a channel, and what it feeds back.
    stages: [[AllPass; 6]; 2],
    back: [f32; 2],
}

impl Modulate {
    /// Made off the real-time thread: it allocates.
    pub fn new(rate: f32, kind: Modulation) -> Modulate {
        let length = (LONGEST * rate) as usize + 2;
        Modulate {
            kind,
            rate,
            phase: 0.0,
            lines: [Line::new(length), Line::new(length)],
            stages: [[AllPass::default(); 6]; 2],
            back: [0.0; 2],
        }
    }

    /// Which modulation it is.
    pub fn kind(&self) -> Modulation {
        self.kind
    }

    /// Changes it. Never allocates.
    pub fn set(&mut self, kind: Modulation) {
        self.kind = kind;
    }

    /// How fast its slow wave turns, in hertz.
    fn speed(&self) -> f32 {
        match self.kind {
            Modulation::Off => 0.0,
            Modulation::Chorus => 0.8,
            Modulation::Flanger => 0.25,
            Modulation::Phaser => 0.4,
            Modulation::Tremolo => 5.0,
        }
    }

    /// Runs `l` and `r` through it, in place.
    pub fn process(&mut self, l: &mut [f32], r: &mut [f32]) {
        if self.kind == Modulation::Off {
            return;
        }
        let step = self.speed() / self.rate;
        let ms = self.rate / 1000.0;
        for (a, b) in l.iter_mut().zip(r.iter_mut()) {
            // Left and right a quarter turn apart, so it is wide.
            let wave = |offset: f32| (TAU * (self.phase + offset)).sin();
            let (wl, wr) = (wave(0.0), wave(0.25));
            let input = [*a, *b];
            let mut out = input;
            for (ch, w) in [(0usize, wl), (1, wr)] {
                let x = input[ch];
                out[ch] = match self.kind {
                    Modulation::Off => x,
                    Modulation::Chorus => {
                        self.lines[ch].push(x);
                        // Three copies 15, 20 and 25 ms late, each wavering
                        // ±3 ms on a wave of its own.
                        let mut wet = 0.0;
                        for (k, base) in [15.0f32, 20.0, 25.0].into_iter().enumerate() {
                            let own = (TAU * (self.phase + k as f32 / 3.0 + ch as f32 * 0.25)).sin();
                            wet += self.lines[ch].read((base + 3.0 * own) * ms);
                        }
                        0.6 * x + 0.4 * wet / 3.0 * 1.5
                    }
                    Modulation::Flanger => {
                        // 1 to 5 ms late, fed back.
                        let back = (3.0 + 2.0 * w) * ms;
                        let late = self.lines[ch].read(back);
                        self.lines[ch].push(x + 0.6 * late);
                        0.6 * x + 0.6 * late
                    }
                    Modulation::Phaser => {
                        // Six all-pass stages swept from 200 to 1 600 Hz.
                        let freq = 200.0 * 8.0f32.powf(0.5 + 0.5 * w);
                        let t = (std::f32::consts::PI * freq / self.rate).tan();
                        let coef = (t - 1.0) / (t + 1.0);
                        let mut y = x + 0.5 * self.back[ch];
                        for stage in &mut self.stages[ch] {
                            y = stage.tick(coef, y);
                        }
                        self.back[ch] = y;
                        0.5 * (x + y)
                    }
                    Modulation::Tremolo => x * (1.0 - 0.7 * (0.5 + 0.5 * w)),
                };
            }
            self.phase = (self.phase + step).fract();
            *a = out[0];
            *b = out[1];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f32 = 48_000.0;

    fn tone(seconds: f32) -> Vec<f32> {
        (0..(seconds * RATE) as usize)
            .map(|i| 0.3 * (TAU * 440.0 * i as f32 / RATE).sin())
            .collect()
    }

    fn run(kind: Modulation, input: &[f32], piece: usize) -> (Vec<f32>, Vec<f32>) {
        let mut m = Modulate::new(RATE, kind);
        let (mut l, mut r) = (input.to_vec(), input.to_vec());
        for (a, b) in l.chunks_mut(piece).zip(r.chunks_mut(piece)) {
            m.process(a, b);
        }
        (l, r)
    }

    #[test]
    fn off_leaves_the_sound() {
        let input = tone(0.1);
        assert_eq!(run(Modulation::Off, &input, 256).0, input);
    }

    #[test]
    fn each_changes_the_sound_the_same_in_any_pieces() {
        let input = tone(1.0);
        for kind in [
            Modulation::Chorus,
            Modulation::Flanger,
            Modulation::Phaser,
            Modulation::Tremolo,
        ] {
            let (l, r) = run(kind, &input, 256);
            assert!(
                l.iter().zip(&input).any(|(a, b)| (a - b).abs() > 0.01),
                "{kind:?}"
            );
            assert_ne!(l, r, "{kind:?}: wide");
            let (whole, _) = run(kind, &input, input.len());
            let most = l.iter().zip(&whole).fold(0f32, |m, (a, b)| m.max((a - b).abs()));
            assert!(most < 1e-5, "{kind:?}: {most}");
            assert!(l.iter().all(|s| s.is_finite() && s.abs() < 1.5), "{kind:?}");
        }
    }

    #[test]
    fn a_tremolo_wobbles_the_volume_five_times_a_second() {
        let input = tone(1.0);
        let (l, _) = run(Modulation::Tremolo, &input, 512);
        let level: Vec<f32> = l
            .chunks(480)
            .map(|c| c.iter().map(|s| s * s).sum::<f32>())
            .collect();
        let lows = level.windows(3).filter(|w| w[1] < w[0] && w[1] < w[2]).count();
        assert!((4..=6).contains(&lows), "{lows} dips in a second");
    }
}
