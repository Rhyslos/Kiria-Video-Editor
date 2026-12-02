//! Transitions between two pictures (format 25): kept on the clip that
//! comes in, and played across its cut with the clip that ends where it
//! starts on the same track, half before the cut and half after. Nothing
//! is trimmed or overlapped for it: where a file has nothing past a clip's
//! edge, its first or last frame is held. A transition whose clip no
//! longer has one just before it waits, unused, until it does again.
//!
//! Sound clips have crossfades (format 46) the same way: the sound going
//! out fades out and the one coming in fades in across the cut, each read
//! past its edge while its file goes on, by one of the crossfade shapes
//! ([`TransitionKind::SOUND`], [`TransitionKind::levels`]). Pictures take
//! only picture transitions and sound only crossfades.

use crate::ids::ClipId;
use crate::model::{Clip, Sequence, Track};
use crate::time::Time;
use diag::AppError;
use serde::{Deserialize, Serialize};

/// How one picture gives way to the next.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TransitionKind {
    /// The next picture fades in over the last.
    Dissolve,
    /// The last fades out to black, then the next fades in.
    DipToBlack,
    /// The next picture is uncovered from the left edge across.
    Wipe,
    /// The next picture slides in from the right, pushing the last out.
    Push,
    /// The last grows and fades as the next settles in from smaller.
    Zoom,
    /// The next picture slides in from the right over the last, which
    /// stays where it is.
    Slide,
    /// The last spins away and shrinks, the next spins in and grows.
    Spin,
    /// A fast push with the pictures smeared by the speed, as a camera
    /// whipped round.
    WhipPan,
    /// The next picture comes in where it is brightest first, its darkest
    /// parts last.
    LumaFade,
    /// Both pictures break up in glitches, the cut in the middle of them.
    Glitch,
    /// The last washes out to white, then the next comes in from it
    /// (format 53).
    DipToWhite,
    /// The last blurs away as the next comes in out of a blur (format 53).
    BlurDissolve,
    /// The next picture is uncovered by a circle growing from the middle
    /// (format 53).
    Iris,
    /// The next picture is uncovered by a hand sweeping round from the
    /// top, as a clock's (format 53).
    ClockWipe,
    /// The next picture is uncovered in ten strips, as blinds opening
    /// (format 53).
    Blinds,
    /// The next picture is uncovered from the middle out to both sides,
    /// as doors opening (format 53).
    BarnDoors,
    /// The next picture is uncovered by a star growing from the middle
    /// (format 53).
    Star,
    /// The next picture is uncovered by a heart growing from the middle
    /// (format 53).
    Heart,
    /// The next picture is uncovered by a diamond growing from the middle
    /// (format 53).
    Diamond,
    /// The last rushes towards the eye, blurring, and the next comes out
    /// of the rush (format 59).
    ZoomBlur,
    /// The last breaks into ever bigger blocks, the next comes out of them
    /// (format 59).
    PixelateThrough,
    /// The last burns away in orange and white light, the next comes out
    /// of it (format 59).
    FilmBurn,
    /// A warm light leaks over the cut as the next dissolves in (format 59).
    LightLeak,
    /// The next picture is uncovered by a spreading ink blot (format 59).
    Ink,
    /// The two pictures are faces of a cube turning to the left (format 59).
    CubeSpin,
    /// The last flips over like a card, the next on its back (format 59).
    Flip,
    /// The last turns away like a page, the next under it (format 59).
    PageTurn,
    /// The last stretches out sideways as the next squeezes in (format 59).
    Stretch,
    /// The last spins and zooms away, the next spins and zooms in, blurred
    /// by the speed (format 59).
    SpinZoom,
    /// Sound (format 46): out and in on quarter sines, so the loudness
    /// holds through the cut between two different sounds.
    Crossfade,
    /// Sound: out and in on straight lines, so the level holds between two
    /// takes of the same sound.
    CrossfadeStraight,
    /// Sound: out and in on an S-curve, gentle at both ends.
    CrossfadeSmooth,
    /// Sound: the last out to silence by the cut, then the next in from it.
    DipToSilence,
    /// Sound (format 58): the last slows to a halt as a tape stopped,
    /// while the next comes in.
    TapeStop,
    /// Sound (format 58): the last becomes more and more muffled as it
    /// goes out, the next clears as it comes in.
    Muffle,
}

impl TransitionKind {
    pub const ALL: [TransitionKind; 29] = [
        TransitionKind::Dissolve,
        TransitionKind::DipToBlack,
        TransitionKind::Wipe,
        TransitionKind::Push,
        TransitionKind::Zoom,
        TransitionKind::Slide,
        TransitionKind::Spin,
        TransitionKind::WhipPan,
        TransitionKind::LumaFade,
        TransitionKind::Glitch,
        TransitionKind::DipToWhite,
        TransitionKind::BlurDissolve,
        TransitionKind::Iris,
        TransitionKind::ClockWipe,
        TransitionKind::Blinds,
        TransitionKind::BarnDoors,
        TransitionKind::Star,
        TransitionKind::Heart,
        TransitionKind::Diamond,
        TransitionKind::ZoomBlur,
        TransitionKind::PixelateThrough,
        TransitionKind::FilmBurn,
        TransitionKind::LightLeak,
        TransitionKind::Ink,
        TransitionKind::CubeSpin,
        TransitionKind::Flip,
        TransitionKind::PageTurn,
        TransitionKind::Stretch,
        TransitionKind::SpinZoom,
    ];

    /// The sound crossfades, in the order offered.
    pub const SOUND: [TransitionKind; 6] = [
        TransitionKind::Crossfade,
        TransitionKind::CrossfadeStraight,
        TransitionKind::CrossfadeSmooth,
        TransitionKind::DipToSilence,
        TransitionKind::TapeStop,
        TransitionKind::Muffle,
    ];

    /// The picture transitions then the sound crossfades: what a drag from
    /// the media drawer counts by.
    pub fn every() -> impl Iterator<Item = TransitionKind> {
        TransitionKind::ALL.into_iter().chain(TransitionKind::SOUND)
    }

    /// Whether it goes between sound clips rather than pictures.
    pub fn is_sound(self) -> bool {
        TransitionKind::SOUND.contains(&self)
    }

    /// A crossfade's levels `done` (0 to 1) of the way through: the sound
    /// going out's and the one coming in's. Pictures' kinds give a plain
    /// crossfade.
    pub fn levels(self, done: f64) -> (f64, f64) {
        use std::f64::consts::{FRAC_PI_2, PI};
        let x = done.clamp(0.0, 1.0);
        match self {
            TransitionKind::CrossfadeStraight => (1.0 - x, x),
            TransitionKind::CrossfadeSmooth => {
                let s = 0.5 - 0.5 * (PI * x).cos();
                (1.0 - s, s)
            }
            TransitionKind::DipToSilence => {
                let out = ((1.0 - 2.0 * x).max(0.0) * FRAC_PI_2).sin();
                let inn = ((2.0 * x - 1.0).max(0.0) * FRAC_PI_2).sin();
                (out, inn)
            }
            // The tape keeps its level as it slows, then drops at the end.
            TransitionKind::TapeStop => (1.0 - x.powi(4), (FRAC_PI_2 * x).sin()),
            _ => ((FRAC_PI_2 * (1.0 - x)).sin(), (FRAC_PI_2 * x).sin()),
        }
    }

    /// Its name in the interface.
    pub fn name(self) -> &'static str {
        match self {
            TransitionKind::Dissolve => "Cross dissolve",
            TransitionKind::DipToBlack => "Dip to black",
            TransitionKind::Wipe => "Wipe",
            TransitionKind::Push => "Push",
            TransitionKind::Zoom => "Zoom through",
            TransitionKind::Slide => "Slide in",
            TransitionKind::Spin => "Spin",
            TransitionKind::WhipPan => "Whip pan",
            TransitionKind::LumaFade => "Luma fade",
            TransitionKind::Glitch => "Glitch",
            TransitionKind::DipToWhite => "Dip to white",
            TransitionKind::BlurDissolve => "Blur dissolve",
            TransitionKind::Iris => "Iris",
            TransitionKind::ClockWipe => "Clock wipe",
            TransitionKind::Blinds => "Blinds",
            TransitionKind::BarnDoors => "Barn doors",
            TransitionKind::Star => "Star",
            TransitionKind::Heart => "Heart",
            TransitionKind::Diamond => "Diamond",
            TransitionKind::ZoomBlur => "Zoom blur",
            TransitionKind::PixelateThrough => "Pixelate",
            TransitionKind::FilmBurn => "Film burn",
            TransitionKind::LightLeak => "Light leak",
            TransitionKind::Ink => "Ink",
            TransitionKind::CubeSpin => "Cube",
            TransitionKind::Flip => "Flip",
            TransitionKind::PageTurn => "Page turn",
            TransitionKind::Stretch => "Stretch",
            TransitionKind::SpinZoom => "Spin zoom",
            TransitionKind::Crossfade => "Crossfade",
            TransitionKind::CrossfadeStraight => "Straight crossfade",
            TransitionKind::CrossfadeSmooth => "Smooth crossfade",
            TransitionKind::DipToSilence => "Dip to silence",
            TransitionKind::TapeStop => "Tape stop",
            TransitionKind::Muffle => "Muffle",
        }
    }
}

/// A transition into a clip from the one before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Transition {
    pub kind: TransitionKind,
    /// How long it takes, centred on the cut.
    pub length: Time,
}

impl Transition {
    /// A new one of `kind` at the usual length, half a second.
    pub fn new(kind: TransitionKind) -> Transition {
        Transition {
            kind,
            length: Time::from_i128(1, 2),
        }
    }

    /// Where it starts and ends on the timeline into `to` from `from`:
    /// centred on the cut, never longer than either clip (one trimmed
    /// shorter than its transition plays a shorter one).
    pub fn span(&self, from: &Clip, to: &Clip) -> (Time, Time) {
        let length = self.length.min(from.duration).min(to.duration).max(Time::ZERO);
        let half = Time::from_i128(i128::from(length.num()), 2 * i128::from(length.den()));
        (to.start - half, to.start - half + length)
    }
}

/// The clip of `track` that ends exactly where `clip` starts: the one a
/// transition into `clip` comes from.
pub fn before<'a>(track: &'a Track, clip: &Clip) -> Option<&'a Clip> {
    // A track's clips are in start order and apart: the one before is the
    // last that starts earlier.
    let i = starting_before(track, clip.start);
    let previous = track.clips.get(i.checked_sub(1)?)?;
    (previous.id != clip.id && previous.end() == clip.start).then_some(previous)
}

/// How many clips of `track` start before `at`.
fn starting_before(track: &Track, at: Time) -> usize {
    track
        .clips
        .binary_search_by(|c| match c.start < at {
            true => std::cmp::Ordering::Less,
            false => std::cmp::Ordering::Greater,
        })
        .unwrap_or_else(|i| i)
}

/// Refuses a transition that can't be played: not into a clip with one
/// just before it, of no length, or longer than either clip.
pub fn check(track: &Track, clip: &Clip, transition: &Transition) -> diag::Result<()> {
    let Some(previous) = before(track, clip) else {
        return Err(AppError::new("No transition there")
            .why("A transition plays across a cut, and no clip ends where this one starts on its track.")
            .fix("Put the clip right after another one on the same track."));
    };
    let longest = previous.duration.min(clip.duration);
    if transition.length <= Time::ZERO || transition.length > longest {
        return Err(AppError::new("That transition is too long")
            .why("A transition can last no longer than the shorter of the two clips around its cut.")
            .fix("Choose a shorter length."));
    }
    Ok(())
}

/// Sets or takes away the transition into `clip` (see
/// [`crate::Command::SetTransition`]): a picture takes a picture
/// transition, sound a crossfade.
pub(crate) fn set(seq: &mut Sequence, clip: ClipId, transition: Option<Transition>) -> diag::Result<()> {
    let has = |tracks: &imbl::Vector<Track>| tracks.iter().any(|t| t.clips.iter().any(|c| c.id == clip));
    let sound = has(&seq.audio_tracks);
    if !sound && !has(&seq.video_tracks) {
        return Err(crate::command::missing("clip"));
    }
    if let Some(t) = &transition {
        if sound && !t.kind.is_sound() {
            return Err(AppError::new("That transition is for pictures")
                .why("This clip is sound, on an audio track.")
                .fix("Choose a crossfade, or select the picture it belongs to."));
        }
        if !sound && t.kind.is_sound() {
            return Err(AppError::new("A crossfade is for sound")
                .why("This clip is a picture, on a video track.")
                .fix("Choose a picture transition, or select its sound."));
        }
    }
    let tracks = if sound {
        seq.audio_tracks.iter_mut()
    } else {
        seq.video_tracks.iter_mut()
    };
    for track in tracks {
        let Some(i) = track.clips.iter().position(|c| c.id == clip) else {
            continue;
        };
        if let Some(transition) = &transition {
            if !track.clips[i].is_file() {
                return Err(AppError::new("Transitions are between recordings for now")
                    .why("A nested timeline or an adjustment layer can't have one yet.")
                    .fix("Put the transition between two clips of files."));
            }
            check(track, &track.clips[i], transition)?;
            if before(track, &track.clips[i]).is_some_and(|c| !c.is_file()) {
                return Err(AppError::new("Transitions are between recordings for now")
                    .why("The clip before this one is a nested timeline or an adjustment layer.")
                    .fix("Put the transition between two clips of files."));
            }
        }
        track.clips[i].transition = transition;
        return Ok(());
    }
    Err(crate::command::missing("clip"))
}

/// Which two clips a track shows across a cut at `at`, and how far through
/// the transition it is (0 to 1), when `at` is inside one.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Across<'a> {
    pub from: &'a Clip,
    pub to: &'a Clip,
    pub kind: TransitionKind,
    pub done: f64,
}

/// Where the transition into `to` plays on the timeline, and the clip it
/// comes from: `None` while it has none, or none that can play.
pub fn played<'a>(track: &'a Track, to: &Clip) -> Option<(&'a Clip, Time, Time)> {
    let transition = to.transition?;
    let from = before(track, to).filter(|c| c.is_file() && to.is_file())?;
    let (start, end) = transition.span(from, to);
    (start < end).then_some((from, start, end))
}

/// The transition of `track` playing at `at`, if any.
pub fn across(track: &Track, at: Time) -> Option<Across<'_>> {
    // A transition is never longer than either clip, so it lies inside the
    // clip at `at` and the ones either side: the one into the clip under
    // `at` or into the one after it.
    let i = starting_before(track, at);
    let first = i.saturating_sub(1);
    track.clips.iter().skip(first).take(2).find_map(|to| {
        let transition = to.transition?;
        let (from, start, end) = played(track, to)?;
        if at < start || at >= end {
            return None;
        }
        let done = (at - start).as_secs_f64() / (end - start).as_secs_f64();
        Some(Across {
            from,
            to,
            kind: transition.kind,
            done: done.clamp(0.0, 1.0),
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::TrackKind;
    use crate::{ClipId, MediaId, TrackId};

    fn clip(id: u64, start: i64, length: i64) -> Clip {
        Clip {
            lines: Default::default(),
            effects: Default::default(),
            mode: Default::default(),
            transition: None,
            title: None,
            grade: Default::default(),
            fades: crate::fades::PictureFades::NONE,
            id: ClipId(id),
            media: MediaId(1),
            stream: 0,
            start: Time::seconds(start),
            source_in: Time::ZERO,
            duration: Time::seconds(length),
            link: None,
            speed: Default::default(),
            look: Default::default(),
            sound: Default::default(),
            keyframes: Default::default(),
            ramp: Default::default(),
            blend: Default::default(),
            kind: Default::default(),
            fx: Default::default(),
        }
    }

    fn track(clips: Vec<Clip>) -> Track {
        Track {
            id: TrackId(1),
            kind: TrackKind::Video,
            name: "V1".into(),
            clips: clips.into_iter().collect(),
            muted: false,
            solo: false,
            locked: false,
            hidden: false,
            gain_db: 0.0,
            sound: Default::default(),
            colour: None,
            unsynced: false,
        }
    }

    #[test]
    fn a_transition_plays_across_its_cut_half_each_side() {
        let mut to = clip(2, 4, 6);
        to.transition = Some(Transition {
            kind: TransitionKind::Dissolve,
            length: Time::seconds(2),
        });
        let track = track(vec![clip(1, 0, 4), to]);
        assert!(
            across(&track, Time::from_ratio(29, 10).unwrap()).is_none(),
            "before it"
        );
        let start = across(&track, Time::seconds(3)).unwrap();
        assert_eq!(
            (start.from.id, start.to.id, start.done),
            (ClipId(1), ClipId(2), 0.0)
        );
        assert_eq!(
            across(&track, Time::seconds(4)).unwrap().done,
            0.5,
            "the cut is its middle"
        );
        assert!(across(&track, Time::seconds(5)).is_none(), "over by then");
    }

    #[test]
    fn a_transition_needs_a_clip_just_before_and_fits_both() {
        let to = clip(2, 4, 6);
        let joined = track(vec![clip(1, 0, 4), to.clone()]);
        let one = Transition::new(TransitionKind::Wipe);
        assert!(check(&joined, &to, &one).is_ok());
        let long = Transition {
            length: Time::seconds(5),
            ..one
        };
        assert!(check(&joined, &to, &long).is_err(), "the clip before is 4 s");
        let apart = track(vec![clip(1, 0, 3), to.clone()]);
        assert!(check(&apart, &to, &one).is_err(), "a gap, not a cut");
        // Trimmed shorter than it: a shorter one plays.
        let mut short = clip(2, 4, 1);
        short.transition = Some(long);
        let trimmed = track(vec![clip(1, 0, 4), short]);
        let (start, end) = long.span(&trimmed.clips[0], &trimmed.clips[1]);
        assert_eq!(
            (start, end),
            (Time::from_ratio(7, 2).unwrap(), Time::from_ratio(9, 2).unwrap())
        );
        // Moved apart later: it waits, unused.
        let mut waiting = to;
        waiting.transition = Some(one);
        let apart = track(vec![clip(1, 0, 3), waiting]);
        assert!(across(&apart, Time::seconds(4)).is_none());
    }
}
