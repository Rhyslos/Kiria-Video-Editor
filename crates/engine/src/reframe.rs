//! Reframing: where the action is in a recording, so a wide picture can
//! fill a tall frame (or a tall one a wide frame) and follow it. Frames
//! are read small and in grey, a few a second; where the picture changes
//! most from the one before is where things happen. A camera turning
//! changes it everywhere, which says the middle; a still picture says
//! nothing, which also keeps the middle. The places are smoothed over
//! about a second either way, so the view glides rather than jumps, and
//! thinned to the ones a straight line doesn't already give.
//!
//! What it finds is where the action is across the picture (or down it),
//! at moments of the file, for the clip's position keyframes; nothing
//! about the finding is kept.

use crate::steady::smoothed;
use crate::track::{Grey, Place, thinned};
use media::{Decoding, VideoDecoder};
use project::Time;

/// The widest a frame is read at.
const READ_WIDTH: u32 = 160;

/// How many frames are looked at a second.
const PER_SECOND: f64 = 8.0;

/// The most frames looked at, however long the stretch.
const MOST_FRAMES: usize = 2400;

/// How much change (mean grey difference, 0 to 1) counts as fully sure of
/// where the action is; less pulls the view towards the middle.
const SURE: f64 = 0.02;

/// Which way the view moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Along {
    /// Across: a wide picture in a narrower frame.
    Across,
    /// Down: a tall picture in a wider frame.
    Down,
}

/// Where in `picture` (0 to 1 along `along`) it changes most from
/// `before`, and how sure that is (0 to 1).
pub fn action(before: &Grey, picture: &Grey, along: Along) -> (f64, f64) {
    let (w, h) = (picture.width, picture.height);
    if before.width != w || before.height != h || w == 0 || h == 0 {
        return (0.5, 0.0);
    }
    let lines = match along {
        Along::Across => w,
        Along::Down => h,
    };
    let mut energy = vec![0.0f64; lines];
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            let d = f64::from((picture.values[i] - before.values[i]).abs());
            energy[if along == Along::Across { x } else { y }] += d;
        }
    }
    let total: f64 = energy.iter().sum();
    if total <= 0.0 {
        return (0.5, 0.0);
    }
    let middle = energy
        .iter()
        .enumerate()
        .map(|(i, e)| (i as f64 + 0.5) / lines as f64 * e)
        .sum::<f64>()
        / total;
    let mean = total / (w * h) as f64;
    (middle, (mean / SURE).min(1.0))
}

/// Where the action is along `along` over the stretch of the file from
/// `from` to `to` (seconds), as places at moments of the file: smoothed,
/// pulled to the middle where unsure, and thinned. Takes a while: run it
/// on a worker.
pub fn find(
    path: &std::path::Path,
    stream: u32,
    rotation: u16,
    (from, to): (f64, f64),
    along: Along,
) -> diag::Result<Vec<(Time, f64)>> {
    let mut decoder = VideoDecoder::open(path, stream, rotation, Decoding::Best)?;
    let span = (to - from).max(0.0);
    let count = ((span * PER_SECOND).ceil() as usize).clamp(2, MOST_FRAMES);
    let mut before: Option<Grey> = None;
    let mut times = Vec::with_capacity(count);
    let mut path_found = Vec::with_capacity(count);
    for i in 0..count {
        let at = from + span * i as f64 / (count - 1) as f64;
        let frame = decoder.frame_at(at.min(to), READ_WIDTH, READ_WIDTH)?;
        let grey = Grey::of_rgba(frame.width, frame.height, &frame.rgba);
        let (place, sure) = before.as_ref().map_or((0.5, 0.0), |b| action(b, &grey, along));
        times.push(Time::from_flicks((at * 705_600_000.0).round() as i128));
        path_found.push((0.5 + (place - 0.5) * sure, 0.0));
        before = Some(grey);
    }
    Ok(view(&times, &path_found, count as f64 / span.max(1e-6)))
}

/// `path` (where the action is at `times`, `per_second` a second) as the
/// view follows it: smoothed over about a second either way, thinned.
fn view(times: &[Time], path: &[(f64, f64)], per_second: f64) -> Vec<(Time, f64)> {
    let smooth = smoothed(path, per_second);
    let places: Vec<Place> = times.iter().zip(&smooth).map(|(t, p)| (*t, *p)).collect();
    thinned(&places, 0.004)
        .into_iter()
        .map(|(t, (x, _))| (t, x.clamp(0.0, 1.0)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grey(width: usize, height: usize, bright: impl Fn(usize, usize) -> f32) -> Grey {
        Grey {
            width,
            height,
            values: (0..height)
                .flat_map(|y| (0..width).map(move |x| (x, y)))
                .map(|(x, y)| bright(x, y))
                .collect(),
        }
    }

    #[test]
    fn the_action_is_where_the_picture_changes() {
        let still = grey(40, 20, |_, _| 0.3);
        // Something bright appears in the right quarter.
        let moved = grey(40, 20, |x, _| if (30..40).contains(&x) { 0.9 } else { 0.3 });
        let (across, sure) = action(&still, &moved, Along::Across);
        assert!((across - 0.875).abs() < 0.01, "{across}");
        assert!(sure > 0.99);
        let (down, _) = action(&still, &moved, Along::Down);
        assert!((down - 0.5).abs() < 0.01, "spread over every line: {down}");
        // Nothing changes: the middle, unsure.
        assert_eq!(action(&still, &still, Along::Across), (0.5, 0.0));
        // Everything changes (a camera turning): the middle, sure.
        let brighter = grey(40, 20, |_, _| 0.6);
        let (whole, sure) = action(&still, &brighter, Along::Across);
        assert!((whole - 0.5).abs() < 1e-9 && sure > 0.99);
    }

    #[test]
    fn the_view_glides_and_keeps_few_places() {
        // The action jumps from the left to the right half way through.
        let times: Vec<Time> = (0..80).map(|i| Time::from_ratio(i, 8).unwrap()).collect();
        let path: Vec<(f64, f64)> = (0..80).map(|i| (if i < 40 { 0.3 } else { 0.7 }, 0.0)).collect();
        let places = view(&times, &path, 8.0);
        assert!(places.len() < 30, "{} places", places.len());
        assert!((places[0].1 - 0.3).abs() < 0.01);
        assert!((places.last().unwrap().1 - 0.7).abs() < 0.01);
        // No jump: the steepest step between places stays gentle.
        for pair in places.windows(2) {
            let dt = (pair[1].0 - pair[0].0).as_secs_f64();
            let rate = (pair[1].1 - pair[0].1).abs() / dt.max(1e-9);
            assert!(rate < 0.5, "{rate} a second");
        }
    }

    #[test]
    fn a_recording_is_read_through() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../media/tests/fixtures/x264-default-20s.mp4");
        let places = find(&path, 0, 0, (0.0, 3.0), Along::Across).unwrap();
        assert!(!places.is_empty());
        assert!(places.iter().all(|(_, x)| (0.0..=1.0).contains(x)));
        assert!(places.windows(2).all(|p| p[0].0 < p[1].0));
    }
}
