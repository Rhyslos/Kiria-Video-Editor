//! Finding the beats in music, for the Beat pulse effect: where in a
//! stretch of a sound the beats fall, found on a worker.
//!
//! The sound is read as one channel at [`RATE`]. How much new sound each
//! short slice brings (the spectral flux: the rise of every frequency's
//! loudness from the slice before, added up) is high where a drum or a
//! note starts. The tempo is the spacing at which that repeats best
//! (between 70 and 180 beats a minute, the ones near 120 favoured, as
//! music is usually counted); the beats are the grid of that spacing that
//! lands on the most onsets, each moved to the strongest onset within a
//! tenth of a beat, so a slightly loose rhythm is followed.

use media::AudioDecoder;
use realfft::RealFftPlanner;

/// The rate the sound is read at: enough for drums and notes to start.
pub const RATE: u32 = 11_025;

/// Samples in a slice, and between slices (about 23 ms).
const WINDOW: usize = 1024;
const HOP: usize = 256;

/// The slowest and fastest tempo looked for, in beats a minute.
const SLOWEST: f64 = 70.0;
const FASTEST: f64 = 180.0;

/// The most of a sound read (seconds).
const MOST_SECONDS: f64 = 600.0;

/// How strongly sound starts in each slice of `samples` (one channel at
/// [`RATE`]): the spectral flux, less its local average, never below none.
pub fn onsets(samples: &[f32]) -> Vec<f32> {
    if samples.len() < WINDOW {
        return Vec::new();
    }
    let fft = RealFftPlanner::<f32>::new().plan_fft_forward(WINDOW);
    let window: Vec<f32> = (0..WINDOW)
        .map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / WINDOW as f32).cos())
        .collect();
    let mut input = fft.make_input_vec();
    let mut spectrum = fft.make_output_vec();
    let mut before: Vec<f32> = vec![0.0; spectrum.len()];
    let mut flux = Vec::with_capacity(samples.len() / HOP);
    let mut start = 0;
    while start + WINDOW <= samples.len() {
        for (slot, (s, w)) in input
            .iter_mut()
            .zip(samples[start..start + WINDOW].iter().zip(&window))
        {
            *slot = s * w;
        }
        if fft.process(&mut input, &mut spectrum).is_err() {
            break;
        }
        let mut rise = 0.0;
        for (bin, was) in spectrum.iter().zip(before.iter_mut()) {
            let loud = (1.0 + 100.0 * bin.norm()).ln();
            rise += (loud - *was).max(0.0);
            *was = loud;
        }
        flux.push(rise);
        start += HOP;
    }
    if let Some(first) = flux.first_mut() {
        // The first slice rises from silence: not an onset of its own.
        *first = 0.0;
    }
    // Less the average around it (a third of a second each way).
    let reach = 15;
    (0..flux.len())
        .map(|i| {
            let (from, to) = (i.saturating_sub(reach), (i + reach + 1).min(flux.len()));
            let mean = flux[from..to].iter().sum::<f32>() / (to - from) as f32;
            (flux[i] - mean).max(0.0)
        })
        .collect()
}

/// The beats in `onsets` (slices `HOP` samples apart at `rate`), in
/// seconds from the first slice. None where nothing repeats.
pub fn beats(onsets: &[f32], rate: u32) -> Vec<f64> {
    let per_second = f64::from(rate) / HOP as f64;
    let shortest = (per_second * 60.0 / FASTEST).floor() as usize;
    let longest = (per_second * 60.0 / SLOWEST).ceil() as usize;
    // Too short to count a few beats, or nothing that starts: no beat.
    if onsets.len() < longest * 4 || onsets.iter().fold(0.0f32, |m, o| m.max(*o)) < 1.0 {
        return Vec::new();
    }
    // The spacing that repeats best, near 120 a minute favoured.
    let together = |lag: usize| {
        onsets
            .iter()
            .zip(&onsets[lag..])
            .map(|(a, b)| f64::from(*a) * f64::from(*b))
            .sum::<f64>()
            / (onsets.len() - lag) as f64
    };
    let mut best = (0.0f64, 0usize);
    for lag in shortest.max(1)..=longest {
        let bpm = per_second * 60.0 / lag as f64;
        let octaves = (bpm / 120.0).log2();
        let liked = (-0.5 * octaves * octaves / 0.6).exp();
        let score = together(lag) * liked;
        if score > best.0 {
            best = (score, lag);
        }
    }
    let lag = best.1;
    if lag == 0 || best.0 <= 0.0 {
        return Vec::new();
    }
    // Between whole slices: the top of a parabola through the best and its
    // neighbours.
    let (before, here, after) = (together(lag - 1), together(lag), together(lag + 1));
    let bend = before - 2.0 * here + after;
    let spacing = if bend < 0.0 {
        lag as f64 + (0.5 * (before - after) / bend).clamp(-0.5, 0.5)
    } else {
        lag as f64
    };
    // From the strongest onset both ways, each beat a spacing on from the
    // one before, moved to the strongest onset within a tenth of a beat.
    let near = (lag / 10).max(1) as i64;
    let anchor = (0..onsets.len())
        .max_by(|a, b| onsets[*a].total_cmp(&onsets[*b]))
        .unwrap_or(0);
    let snap = |expected: f64| -> Option<(f64, bool)> {
        let centre = expected.round() as i64;
        if centre < 0 || centre >= onsets.len() as i64 {
            return None;
        }
        let from = (centre - near).max(0) as usize;
        let to = ((centre + near + 1) as usize).min(onsets.len());
        let strongest = (from..to)
            .max_by(|a, b| onsets[*a].total_cmp(&onsets[*b]))
            .unwrap_or(centre as usize);
        Some(if onsets[strongest] > 0.0 {
            (strongest as f64, true)
        } else {
            (expected, false)
        })
    };
    let mut found: Vec<(f64, bool)> = vec![(anchor as f64, true)];
    for way in [1.0, -1.0] {
        let mut at = anchor as f64;
        while let Some(next) = snap(at + way * spacing) {
            found.push(next);
            at = next.0;
        }
    }
    found.sort_by(|a, b| a.0.total_cmp(&b.0));
    // Before the music starts and after it ends, no beat.
    let first = found.iter().position(|(_, heard)| *heard).unwrap_or(found.len());
    let last = found.iter().rposition(|(_, heard)| *heard).map_or(0, |i| i + 1);
    found
        .get(first..last.max(first))
        .unwrap_or_default()
        .iter()
        .map(|(slice, _)| slice / per_second)
        .collect()
}

/// The beats in stream `stream` of `path` between `from` and `to`
/// (seconds of the file), as seconds of the file. Takes a while: run it
/// on a worker.
pub fn find(path: &std::path::Path, stream: u32, from: f64, to: f64) -> diag::Result<Vec<f64>> {
    let mut decoder = AudioDecoder::open(path, stream, RATE)?;
    let from = from.max(0.0);
    let length = ((to - from).clamp(0.0, MOST_SECONDS) * f64::from(RATE)) as usize;
    decoder.seek_to_sample((from * f64::from(RATE)).round() as i64);
    let mut mono = Vec::with_capacity(length);
    let mut stereo = vec![0.0f32; 8192];
    while mono.len() < length {
        let want = (length - mono.len()).min(stereo.len() / 2);
        let got = decoder.read(&mut stereo[..want * 2]);
        mono.extend(stereo[..got * 2].chunks_exact(2).map(|p| 0.5 * (p[0] + p[1])));
        if got < want {
            break;
        }
    }
    // A slice's time is its middle.
    let middle = WINDOW as f64 / 2.0 / f64::from(RATE);
    Ok(beats(&onsets(&mono), RATE)
        .into_iter()
        .map(|t| from + t + middle)
        .filter(|t| *t <= to)
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `seconds` of a click every `every` seconds from `first`: a short
    /// burst of noise that dies away, over a quiet hum.
    fn clicks(seconds: f64, first: f64, every: f64) -> Vec<f32> {
        let n = (seconds * f64::from(RATE)) as usize;
        let mut noise = 12345u32;
        (0..n)
            .map(|i| {
                let t = i as f64 / f64::from(RATE);
                let since = (t - first).rem_euclid(every);
                noise = noise.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                let white = (noise >> 8) as f32 / 8_388_608.0 - 1.0;
                let hum = 0.05 * (std::f64::consts::TAU * 110.0 * t).sin() as f32;
                let click = if t >= first {
                    white * (-since * 60.0).exp() as f32
                } else {
                    0.0
                };
                hum + 0.8 * click
            })
            .collect()
    }

    #[test]
    fn a_steady_beat_is_found_at_its_tempo_and_place() {
        // 120 a minute, the first at 0.3 s.
        let found = beats(&onsets(&clicks(12.0, 0.3, 0.5)), RATE);
        assert!(found.len() >= 20, "{} beats: {found:?}", found.len());
        let middle = WINDOW as f64 / 2.0 / f64::from(RATE);
        for t in &found {
            let off = (t + middle - 0.3).rem_euclid(0.5);
            let off = off.min(0.5 - off);
            assert!(off < 0.04, "a beat {off} s off the clicks at {t}");
        }
        for pair in found.windows(2) {
            assert!((pair[1] - pair[0] - 0.5).abs() < 0.05, "{pair:?}");
        }
    }

    #[test]
    fn a_slower_beat_is_not_doubled_past_its_tempo() {
        // 90 a minute.
        let found = beats(&onsets(&clicks(16.0, 0.1, 60.0 / 90.0)), RATE);
        let spacing = (found[found.len() - 1] - found[0]) / (found.len() - 1) as f64;
        assert!((spacing - 60.0 / 90.0).abs() < 0.03, "{spacing}");
    }

    #[test]
    fn a_hum_alone_has_no_beat() {
        let hum: Vec<f32> = (0..RATE as usize * 8)
            .map(|i| 0.3 * (std::f64::consts::TAU * 220.0 * i as f64 / f64::from(RATE)).sin() as f32)
            .collect();
        assert!(beats(&onsets(&hum), RATE).is_empty());
    }

    #[test]
    fn a_file_is_read_through() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../media/tests/fixtures/voice.mp3");
        let found = find(&path, 0, 0.0, 30.0).unwrap();
        assert!(found.iter().all(|t| (0.0..=30.0).contains(t)));
        assert!(found.windows(2).all(|p| p[0] < p[1]));
    }
}
