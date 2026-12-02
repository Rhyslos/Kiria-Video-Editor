//! The reverse reverb swell (`project::clip_fx::Swell`): the echo of a
//! sound clip's first moments, played backwards, rising out of silence
//! before the clip and ending on its first sound.
//!
//! Its opening is turned round, put through a large room (the track
//! reverb's own, `audio::dsp::space`), and only the room's sound is kept
//! and turned round again: its tail, which came after the reversed
//! opening, now comes before the clip, growing towards it. It is worked out
//! once for a clip as it is (kept by the mixer) and placed by whole
//! samples on the timeline, so playback and export agree.

use audio::dsp::space::{Reverb, ReverbSettings};
use media::audio::CHANNELS;

/// How much of the clip's opening goes into the room, in seconds.
pub(crate) const OPENING_SECONDS: f64 = 0.5;

/// The room: large, a little dull, only its sound kept.
const ROOM: ReverbSettings = ReverbSettings {
    on: true,
    size: 0.92,
    damping: 0.4,
    mix: 1.0,
};

/// The swell for `opening` (interleaved stereo at `rate`, the clip's first
/// moments): `before` sample frames of interleaved stereo, the last of
/// them just before the clip's first, rising from silence to as loud as
/// the opening.
pub(crate) fn reversed_tail(rate: u32, opening: &[f32], before: usize) -> Vec<f32> {
    if before == 0 {
        return Vec::new();
    }
    let n = opening.len() / CHANNELS;
    let total = n + before;
    let mut left = vec![0.0f32; total];
    let mut right = vec![0.0f32; total];
    for i in 0..n {
        let from = (n - 1 - i) * CHANNELS;
        left[i] = opening[from];
        right[i] = opening[from + 1];
    }
    let (dry_left, dry_right) = (left.clone(), right.clone());
    let mut room = Reverb::new(rate as f32, ROOM);
    room.process(&mut left, &mut right);
    let mut swell = vec![0.0f32; before * CHANNELS];
    for (j, frame) in swell.chunks_exact_mut(CHANNELS).enumerate() {
        let from = total - 1 - j;
        // Shaped to rise from silence, as the room's tail alone dies
        // away slowly.
        let rise = (j as f32 + 1.0) / before as f32;
        frame[0] = (left[from] - dry_left[from]) * rise * rise;
        frame[1] = (right[from] - dry_right[from]) * rise * rise;
    }
    // At its end as loud as the opening, whatever the room adds.
    let end = &swell[swell.len() - (before / 10).max(1) * CHANNELS..];
    let (heard, wanted) = (rms(end), rms(opening));
    if heard > 1e-9 {
        let scale = wanted / heard;
        for s in &mut swell {
            *s *= scale;
        }
    }
    swell
}

/// The root of the mean square of `samples`.
fn rms(samples: &[f32]) -> f32 {
    (samples.iter().map(|s| s * s).sum::<f32>() / samples.len().max(1) as f32).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn loudness(samples: &[f32]) -> f32 {
        rms(samples)
    }

    #[test]
    fn it_rises_towards_the_clip() {
        let rate = 8_000;
        // A clap: a short burst at the start of the opening.
        let mut opening = vec![0.0f32; 4_000 * CHANNELS];
        for (i, s) in opening.iter_mut().take(200 * CHANNELS).enumerate() {
            *s = if i % 4 < 2 { 0.8 } else { -0.8 };
        }
        let swell = reversed_tail(rate, &opening, 6_000);
        assert_eq!(swell.len(), 6_000 * CHANNELS);
        let quarters: Vec<f32> = swell.chunks(1_500 * CHANNELS).map(loudness).collect();
        assert!(quarters.windows(2).all(|w| w[0] < w[1]), "{quarters:?}");
        assert!(quarters[3] > 0.001, "it is heard: {quarters:?}");
        assert!(quarters[0] < quarters[3] / 4.0, "from near silence: {quarters:?}");
    }

    #[test]
    fn silence_swells_to_nothing() {
        let swell = reversed_tail(8_000, &[0.0; 800], 1_000);
        assert!(swell.iter().all(|s| *s == 0.0));
    }

    #[test]
    fn the_same_opening_the_same_swell() {
        let opening: Vec<f32> = (0..2_000).map(|i| ((i as f32) * 0.37).sin() * 0.5).collect();
        assert_eq!(
            reversed_tail(8_000, &opening, 500),
            reversed_tail(8_000, &opening, 500)
        );
    }
}
