//! What happens to a clip's sound at moments of the timeline, after its
//! own effects: a tape slowing to a halt by its end (tape stop) or winding
//! up from a halt at its start (tape start), its first slice stuttered
//! four times, and, across a crossfade, the sound going out tape-stopping
//! or becoming muffled and the sound coming in clearing.
//!
//! Each is worked out sample by sample from where the sample is on the
//! timeline (never from how the sound was cut into pieces), so playback
//! and export make the same sound. A slowed or stuttered sample is always
//! one already heard in its stretch, so a line of the stretch's samples is
//! enough: no reading ahead.

use audio::dsp::biquad::{Biquad, Coefs};
use media::audio::CHANNELS;

/// How long a tape stop or start lasts, in seconds (or half the clip, when
/// shorter).
pub const TAPE_SECONDS: f64 = 0.6;

/// A stutter's slice, in seconds, and how many times it plays.
pub const SLICE_SECONDS: f64 = 0.125;
pub const SLICES: i64 = 4;

/// How the muffled sound's low pass moves: a new cutoff every this many
/// samples of the timeline.
const MUFFLE_STEP: i64 = 32;

/// Where, in timeline samples, each of a clip's moments is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Moments {
    /// Stretches (from, to; to excluded) where the sound winds up from a
    /// halt, slows to one, or stutters its first slice.
    pub start: Option<(i64, i64)>,
    pub stop: Option<(i64, i64)>,
    pub stutter: Option<(i64, i64)>,
    /// Stretches where the sound is muffled more and more, or less and
    /// less.
    pub muffle_out: Option<(i64, i64)>,
    pub muffle_in: Option<(i64, i64)>,
}

impl Moments {
    pub fn any(&self) -> bool {
        *self != Moments::default()
    }
}

/// How far the tape has played `t` samples into a stretch `length` long:
/// slowing from full speed to none (`stopping`), or winding up from none.
fn played(t: f64, length: f64, stopping: bool) -> f64 {
    if stopping {
        t - t * t / (2.0 * length)
    } else {
        t * t / (2.0 * length)
    }
}

/// The samples of the stretch being warped, from its start.
#[derive(Debug)]
pub struct Tape {
    /// Which stretch they are of: its start.
    from: Option<i64>,
    heard: Vec<[f32; 2]>,
    muffle: Biquad,
    /// The cutoff step the muffle's filter is set for.
    muffle_at: Option<i64>,
    rate: f64,
}

impl Tape {
    /// Made off the real-time thread: it allocates a line as long as the
    /// longest stretch.
    pub fn new(rate: u32) -> Tape {
        let longest = (f64::from(rate) * TAPE_SECONDS.max(SLICE_SECONDS * SLICES as f64)).ceil() as usize + 1;
        Tape {
            from: None,
            heard: vec![[0.0; 2]; longest],
            muffle: Biquad::default(),
            muffle_at: None,
            rate: f64::from(rate),
        }
    }

    /// Runs interleaved stereo `samples`, the first at timeline sample
    /// `at`, through the moments.
    pub fn process(&mut self, samples: &mut [f32], at: i64, moments: &Moments) {
        if !moments.any() {
            return;
        }
        for (i, frame) in samples.chunks_exact_mut(CHANNELS).enumerate() {
            let n = at + i as i64;
            let warp = [
                (moments.stutter, Warp::Stutter),
                (moments.start, Warp::Start),
                (moments.stop, Warp::Stop),
            ]
            .into_iter()
            .find_map(|(span, warp)| span.filter(|(a, b)| (*a..*b).contains(&n)).map(|s| (s, warp)));
            if let Some(((a, b), warp)) = warp {
                let t = n - a;
                if self.from != Some(a) {
                    self.from = Some(a);
                    self.heard.fill([0.0; 2]);
                }
                if let Some(slot) = self.heard.get_mut(t as usize) {
                    *slot = [frame[0], frame[1]];
                }
                let length = (b - a) as f64;
                let p = match warp {
                    Warp::Stutter => (t % ((self.rate * SLICE_SECONDS) as i64).max(1)) as f64,
                    Warp::Start => played(t as f64, length, false),
                    Warp::Stop => played(t as f64, length, true),
                };
                let [l, r] = self.read(p);
                frame[0] = l;
                frame[1] = r;
            }
            let muffle = [(moments.muffle_out, true), (moments.muffle_in, false)]
                .into_iter()
                .find_map(|(span, out)| span.filter(|(a, b)| (*a..*b).contains(&n)).map(|s| (s, out)));
            if let Some(((a, b), out)) = muffle {
                let step = n.div_euclid(MUFFLE_STEP) * MUFFLE_STEP;
                if self.muffle_at != Some(step) {
                    let x = ((step - a) as f64 / (b - a).max(1) as f64).clamp(0.0, 1.0);
                    let x = if out { x } else { 1.0 - x };
                    // From 18 kHz down to 200 Hz, evenly in octaves.
                    let cutoff = 18_000.0 * (200.0f64 / 18_000.0).powf(x);
                    let cutoff = cutoff.min(self.rate * 0.45) as f32;
                    self.muffle.coefs = Coefs::low_pass(self.rate as f32, cutoff, 0.707);
                    self.muffle_at = Some(step);
                }
                frame[0] = self.muffle.tick(0, frame[0]);
                frame[1] = self.muffle.tick(1, frame[1]);
            }
        }
    }

    /// The sample `p` samples into the stretch, between samples.
    fn read(&self, p: f64) -> [f32; 2] {
        let whole = p.floor().max(0.0) as usize;
        let part = (p - p.floor()) as f32;
        let at = |i: usize| self.heard.get(i).copied().unwrap_or([0.0; 2]);
        let (a, b) = (at(whole), at(whole + 1));
        [a[0] + (b[0] - a[0]) * part, a[1] + (b[1] - a[1]) * part]
    }
}

#[derive(Debug, Clone, Copy)]
enum Warp {
    Stutter,
    Start,
    Stop,
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 48_000;

    /// A ramp, so where each sample came from can be read off it.
    fn ramp(n: usize) -> Vec<f32> {
        (0..n).flat_map(|i| [i as f32, i as f32]).collect()
    }

    fn run(moments: &Moments, n: usize, piece: usize) -> Vec<f32> {
        let mut tape = Tape::new(RATE);
        let mut samples = ramp(n);
        for (k, chunk) in samples.chunks_mut(piece * CHANNELS).enumerate() {
            tape.process(chunk, (k * piece) as i64, moments);
        }
        samples
    }

    #[test]
    fn a_tape_stop_slows_to_a_halt_by_its_end() {
        let length: usize = 4_800;
        let moments = Moments {
            stop: Some((1_000, 1_000 + length as i64)),
            ..Moments::default()
        };
        let out = run(&moments, 8_000, 512);
        // Before it, as it was; at its start, still at full speed.
        assert_eq!(out[2 * 500], 500.0);
        assert!((out[2 * 1_001] - 1_001.0).abs() < 1.0);
        // Half way in, three quarters of the way played; by the end, half.
        let half = out[2 * (1_000 + length / 2)] - 1_000.0;
        assert!((half - 0.75 * (length / 2) as f32 * 1.0).abs() < 2.0, "{half}");
        let end = out[2 * (1_000 + length - 1)] - 1_000.0;
        assert!((end - length as f32 / 2.0).abs() < 2.0, "{end}");
        // The same in any pieces.
        assert_eq!(out, run(&moments, 8_000, 8_000));
        assert_eq!(out, run(&moments, 8_000, 97));
    }

    #[test]
    fn a_tape_start_winds_up_and_a_stutter_repeats_its_slice() {
        let start = Moments {
            start: Some((0, 4_800)),
            ..Moments::default()
        };
        let out = run(&start, 6_000, 256);
        assert!(out[2 * 100] < 2.0, "barely moving at first: {}", out[2 * 100]);
        assert!((out[2 * 4_799] - 2_400.0).abs() < 2.0, "{}", out[2 * 4_799]);
        assert_eq!(out[2 * 5_000], 5_000.0, "then on as it was");
        let slice = (f64::from(RATE) * SLICE_SECONDS) as i64;
        let stutter = Moments {
            stutter: Some((0, slice * SLICES)),
            ..Moments::default()
        };
        let out = run(&stutter, 30_000, 1_000);
        for k in 0..SLICES {
            assert_eq!(out[2 * (k * slice + 10) as usize], 10.0, "slice {k}");
        }
        let after = (slice * SLICES + 5) as usize;
        assert_eq!(out[2 * after], after as f32);
    }

    #[test]
    fn a_muffle_takes_the_highs_away_more_and_more() {
        let moments = Moments {
            muffle_out: Some((0, 48_000)),
            ..Moments::default()
        };
        // A high tone: loud at first, nearly gone by the end.
        let n = 48_000;
        let mut samples: Vec<f32> = (0..n)
            .flat_map(|i| {
                let s = (std::f32::consts::TAU * 6_000.0 * i as f32 / RATE as f32).sin();
                [s, s]
            })
            .collect();
        let mut tape = Tape::new(RATE);
        tape.process(&mut samples, 0, &moments);
        let level = |from: usize| {
            samples[2 * from..2 * (from + 2_000)]
                .iter()
                .map(|s| s * s)
                .sum::<f32>()
        };
        assert!(
            level(1_000) > 100.0 * level(44_000),
            "{} against {}",
            level(1_000),
            level(44_000)
        );
    }
}
