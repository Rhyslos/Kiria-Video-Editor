//! Animation presets: a picture moved in or out in one click (pop, drop,
//! slide, spin, bounce) or wiggled at the playhead, made as ordinary look
//! keyframes. Nothing about a preset is kept: [`Animation::keyframes`]
//! works out the keyframes for a clip as it looks now, and
//! [`crate::Command::Animate`] puts them on it, taking away the keyframes of
//! the same numbers they lie over, so the journal replays it without this
//! file. Change or remove them afterwards like any other keyframes.

use crate::clipboard::{CopiedKey, CopiedKeyframes, CopiedMark};
use crate::command::sequence_mut;
use crate::ids::{ClipId, SequenceId};
use crate::keyframes::{Ease, LookField};
use crate::look::{Look, ONE};
use crate::model::{Clip, Project};
use crate::time::{Rate, Time};
use diag::AppError;

/// Which way an animation goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    /// At the clip's start, arriving at how it looks.
    In,
    /// At the clip's end, leaving from how it looks.
    Out,
    /// At the playhead, coming back to how it looks.
    Here,
}

/// A preset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Animation {
    /// Grows from nothing, springing past its size.
    PopIn,
    /// Falls in from above the frame and bounces.
    DropIn,
    /// Slides in from the left, slowing down.
    SlideIn,
    /// Turns half round as it grows from nothing.
    SpinIn,
    /// Grows from nothing and bounces to its size.
    BounceIn,
    /// Shrinks to nothing, faster and faster.
    PopOut,
    /// Falls out of the bottom of the frame.
    DropOut,
    /// Slides out to the right, faster and faster.
    SlideOut,
    /// Turns half round as it shrinks to nothing.
    SpinOut,
    /// Rocks from side to side and settles, at the playhead.
    Wiggle,
}

/// A whole turn, in the look's millionths of a degree.
const FULL_TURN: i32 = 360 * ONE;

impl Animation {
    pub const IN: [Animation; 5] = [
        Animation::PopIn,
        Animation::DropIn,
        Animation::SlideIn,
        Animation::SpinIn,
        Animation::BounceIn,
    ];
    pub const OUT: [Animation; 4] = [
        Animation::PopOut,
        Animation::DropOut,
        Animation::SlideOut,
        Animation::SpinOut,
    ];

    /// Its name on its button.
    pub const fn label(self) -> &'static str {
        match self {
            Animation::PopIn | Animation::PopOut => "Pop",
            Animation::DropIn | Animation::DropOut => "Drop",
            Animation::SlideIn | Animation::SlideOut => "Slide",
            Animation::SpinIn | Animation::SpinOut => "Spin",
            Animation::BounceIn => "Bounce",
            Animation::Wiggle => "Wiggle",
        }
    }

    /// What it does, for the button's tooltip.
    pub const fn tip(self) -> &'static str {
        match self {
            Animation::PopIn => "Grows from nothing, springing past its size and settling",
            Animation::DropIn => "Falls in from above the frame and bounces where it lands",
            Animation::SlideIn => "Slides in from the left, slowing down",
            Animation::SpinIn => "Turns half round as it grows from nothing",
            Animation::BounceIn => "Grows from nothing and bounces to its size",
            Animation::PopOut => "Shrinks to nothing, faster and faster",
            Animation::DropOut => "Falls out of the bottom of the frame",
            Animation::SlideOut => "Slides out to the right, faster and faster",
            Animation::SpinOut => "Turns half round as it shrinks to nothing",
            Animation::Wiggle => "Rocks from side to side and settles, from the playhead",
        }
    }

    /// Where it goes on the clip.
    pub const fn way(self) -> Way {
        match self {
            Animation::PopIn
            | Animation::DropIn
            | Animation::SlideIn
            | Animation::SpinIn
            | Animation::BounceIn => Way::In,
            Animation::PopOut | Animation::DropOut | Animation::SlideOut | Animation::SpinOut => Way::Out,
            Animation::Wiggle => Way::Here,
        }
    }

    /// The keyframes it puts on `clip` (timeline at `rate`) lasting about
    /// `length`, and the moment of the timeline the first goes on: at the
    /// clip's first frame (in), ending on its last (out) or at `playhead`
    /// brought onto it (wiggle). They start or end at the clip's look as it
    /// is seen there. A clip too short for it is refused.
    pub fn keyframes(
        self,
        clip: &Clip,
        rate: Rate,
        playhead: Time,
        length: Time,
    ) -> diag::Result<(Time, CopiedKeyframes)> {
        let (first, end) = (rate.frame_at(clip.start), rate.frame_at(clip.end()));
        let frames = end - first;
        let wanted = rate.frame_at(rate.snap(length)).max(1);
        let steps = wanted.min(frames - 1);
        if steps < 1 {
            return Err(AppError::new("The clip is too short to animate")
                .why("It is a single frame long.")
                .fix("Trim the clip longer first."));
        }
        let start_frame = match self.way() {
            Way::In => first,
            Way::Out => end - 1 - steps,
            Way::Here => rate.frame_at(clip.moment(playhead, rate)).min(end - 1 - steps),
        };
        let seen = |frame: i64| clip.look_at(rate.frame_start(frame));
        let at_rest = match self.way() {
            Way::In => seen(start_frame + steps),
            Way::Out | Way::Here => seen(start_frame),
        };
        let marks = self.marks(&at_rest, steps);
        let marks = marks
            .into_iter()
            .map(|(frame, keys)| CopiedMark {
                after: rate.frame_start(first + frame) - rate.frame_start(first),
                keys,
            })
            .collect();
        Ok((rate.frame_start(start_frame), CopiedKeyframes { marks }))
    }

    /// Its keyframes for a clip that looks like `rest` where it starts or
    /// ends, over `steps` frames: the frame each mark is on, from the
    /// first, and its keyframes.
    fn marks(self, rest: &Look, steps: i64) -> Vec<(i64, Vec<CopiedKey>)> {
        let key = |field: LookField, value: i32, ease: Ease| CopiedKey {
            field,
            value: held(field, value),
            ease,
        };
        let smallest = Look::SCALE.0;
        let ends = |field: LookField, from: i32, to: i32, ease: Ease| {
            [
                (0, vec![key(field, from, ease)]),
                (steps, vec![key(field, to, Ease::Linear)]),
            ]
        };
        let two = |a: (LookField, i32, i32), b: (LookField, i32, i32), ease: Ease| {
            let mut first = vec![key(a.0, a.1, ease), key(b.0, b.1, ease)];
            let mut last = vec![key(a.0, a.2, Ease::Linear), key(b.0, b.2, Ease::Linear)];
            first.sort_by_key(|k| order(k.field));
            last.sort_by_key(|k| order(k.field));
            vec![(0, first), (steps, last)]
        };
        let half_turn = FULL_TURN / 2;
        match self {
            Animation::PopIn => ends(LookField::Scale, smallest, rest.scale, Ease::Elastic).into(),
            Animation::BounceIn => ends(LookField::Scale, smallest, rest.scale, Ease::Bounce).into(),
            Animation::DropIn => ends(LookField::Y, rest.y - ONE, rest.y, Ease::Bounce).into(),
            Animation::SlideIn => ends(LookField::X, rest.x - ONE, rest.x, Ease::Out).into(),
            Animation::SpinIn => two(
                (LookField::Scale, smallest, rest.scale),
                (LookField::Turn, rest.turn - half_turn, rest.turn),
                Ease::Out,
            ),
            Animation::PopOut => ends(LookField::Scale, rest.scale, smallest, Ease::In).into(),
            Animation::DropOut => ends(LookField::Y, rest.y, rest.y + ONE, Ease::In).into(),
            Animation::SlideOut => ends(LookField::X, rest.x, rest.x + ONE, Ease::In).into(),
            Animation::SpinOut => two(
                (LookField::Scale, rest.scale, smallest),
                (LookField::Turn, rest.turn, rest.turn + half_turn),
                Ease::In,
            ),
            Animation::Wiggle => {
                // Over and back, smaller each time: 6°, -5°, 3°, -2°, 0.
                let swings = [6, -5, 3, -2, 0];
                let mut marks = vec![(0, vec![key(LookField::Turn, rest.turn, Ease::Smooth)])];
                let count = swings.len() as i64;
                for (i, degrees) in swings.into_iter().enumerate() {
                    let frame = (steps * (i as i64 + 1) / count).max(marks.last().map_or(0, |m| m.0 + 1));
                    let ease = if degrees == 0 { Ease::Linear } else { Ease::Smooth };
                    marks.push((frame, vec![key(LookField::Turn, rest.turn + degrees * ONE, ease)]));
                }
                marks.dedup_by_key(|m| m.0);
                marks
            }
        }
    }
}

/// `field`'s place in [`LookField::ALL`], so a mark's keyframes are in
/// that order.
fn order(field: LookField) -> usize {
    LookField::ALL
        .iter()
        .position(|f| *f == field)
        .unwrap_or(usize::MAX)
}

/// `value` as `field` can hold it: a turn brought within a whole turn
/// either way, anything else within the look's limits.
fn held(field: LookField, value: i32) -> i32 {
    if field == LookField::Turn {
        return value % FULL_TURN;
    }
    let mut look = Look::PLAIN;
    field.set(&mut look, value);
    field.of(&look.within_limits())
}

/// See [`crate::Command::Animate`]: takes away `clip`'s keyframes of the
/// numbers in `keyframes` from where the first lands to where the last
/// does, then puts them on as pasting does.
pub(crate) fn animate(
    p: &mut Project,
    sequence: SequenceId,
    clip_id: ClipId,
    at: Time,
    keyframes: &CopiedKeyframes,
) -> diag::Result<()> {
    {
        let seq = sequence_mut(p, sequence)?;
        let rate = seq.settings.frame_rate;
        if let Some(clip) = seq
            .video_tracks
            .iter_mut()
            .flat_map(|t| t.clips.iter_mut())
            .find(|c| c.id == clip_id)
        {
            let landing: Vec<i64> = keyframes.landing(clip, rate, at).into_iter().flatten().collect();
            if let (Some(first), Some(last)) = (landing.first(), landing.last()) {
                let from = clip.frame_in_file(rate.frame_start(*first), rate).0;
                let to = clip.frame_in_file(rate.frame_start(*last), rate).1;
                let mut fields: Vec<LookField> = keyframes
                    .marks
                    .iter()
                    .flat_map(|m| m.keys.iter().map(|k| k.field))
                    .collect();
                fields.sort_by_key(|f| order(*f));
                fields.dedup();
                for field in fields {
                    clip.keyframes.remove(field, (from, to));
                }
            }
        }
    }
    crate::clipboard::paste_keyframes(p, sequence, clip_id, at, keyframes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Command;
    use crate::command::tests::{clip, fixture, place};

    /// A 4-second clip at 2 s on a 60 fps timeline, smaller and to the
    /// right of the middle.
    fn project() -> (Project, SequenceId, ClipId) {
        let f = fixture();
        let p = place(&f, &f.p, f.v1, clip(&f, 2, 4, None)).unwrap();
        let id = p.active().unwrap().video_tracks[0].clips[0].id;
        let p = Command::SetLook {
            sequence: f.seq,
            clip: id,
            look: Look {
                x: 200_000,
                scale: 500_000,
                ..Look::PLAIN
            },
        }
        .apply(&p)
        .unwrap();
        (p, f.seq, id)
    }

    fn the(p: &Project, seq: SequenceId, clip: ClipId) -> &Clip {
        p.sequence(seq)
            .unwrap()
            .tracks()
            .flat_map(|t| t.clips.iter())
            .find(|c| c.id == clip)
            .unwrap()
    }

    fn put(p: &Project, seq: SequenceId, clip: ClipId, animation: Animation, playhead: Time) -> Project {
        let c = the(p, seq, clip);
        let rate = p.sequence(seq).unwrap().settings.frame_rate;
        let (at, keyframes) = animation
            .keyframes(c, rate, playhead, Time::from_ratio(1, 2).unwrap())
            .unwrap();
        Command::Animate {
            sequence: seq,
            clip,
            at,
            keyframes,
        }
        .apply(p)
        .unwrap()
    }

    fn look(p: &Project, seq: SequenceId, clip: ClipId, at: Time) -> Look {
        the(p, seq, clip).look_at(at)
    }

    #[test]
    fn a_pop_in_grows_from_nothing_and_arrives_at_the_size_it_had() {
        let (p, seq, clip) = project();
        let p = put(&p, seq, clip, Animation::PopIn, Time::ZERO);
        assert_eq!(look(&p, seq, clip, Time::seconds(2)).scale, Look::SCALE.0);
        // Springing past its size on the way.
        let past = (1..30)
            .map(|f| look(&p, seq, clip, Time::seconds(2) + Time::from_ratio(f, 60).unwrap()).scale)
            .max()
            .unwrap();
        assert!(past > 500_000, "{past}");
        // Half a second in, and after, as it was.
        assert_eq!(
            look(&p, seq, clip, Time::from_ratio(5, 2).unwrap()).scale,
            500_000
        );
        assert_eq!(look(&p, seq, clip, Time::seconds(5)).scale, 500_000);
        assert_eq!(look(&p, seq, clip, Time::seconds(5)).x, 200_000);
    }

    #[test]
    fn a_slide_out_ends_off_the_frame_on_the_clip_s_last_frame() {
        let (p, seq, clip) = project();
        let p = put(&p, seq, clip, Animation::SlideOut, Time::ZERO);
        let last = Time::seconds(6) - Time::from_ratio(1, 60).unwrap();
        assert_eq!(look(&p, seq, clip, last).x, 1_200_000);
        let before = Time::seconds(6) - Time::from_ratio(31, 60).unwrap();
        assert_eq!(look(&p, seq, clip, before).x, 200_000);
    }

    #[test]
    fn a_preset_replaces_the_keyframes_it_lies_over_and_keeps_the_others() {
        let (p, seq, clip) = project();
        let p = put(&p, seq, clip, Animation::PopIn, Time::ZERO);
        // Again, but spinning: its scale keyframes replace the pop's.
        let p = put(&p, seq, clip, Animation::SpinIn, Time::ZERO);
        let c = the(&p, seq, clip);
        assert_eq!(c.keyframes.of(LookField::Scale).len(), 2);
        assert_eq!(c.keyframes.of(LookField::Scale)[0].ease, Ease::Out);
        assert_eq!(c.keyframes.of(LookField::Turn).len(), 2);
        assert_eq!(look(&p, seq, clip, Time::seconds(2)).turn, -180 * ONE);
        // A wiggle later on keeps them, and comes back to the turn.
        let p = put(&p, seq, clip, Animation::Wiggle, Time::seconds(4));
        let c = the(&p, seq, clip);
        assert_eq!(c.keyframes.of(LookField::Scale).len(), 2);
        assert_eq!(c.keyframes.of(LookField::Turn).len(), 2 + 6);
        assert_eq!(look(&p, seq, clip, Time::seconds(5)).turn, 0);
        // One undo step each: undoing brings back what was there.
        assert!(the(&p, seq, clip).look.check().is_ok());
    }

    #[test]
    fn every_preset_fits_a_clip_shorter_than_it_and_a_single_frame_is_refused() {
        let (p, seq, clip) = project();
        let c = the(&p, seq, clip);
        let rate = p.sequence(seq).unwrap().settings.frame_rate;
        for animation in Animation::IN
            .into_iter()
            .chain(Animation::OUT)
            .chain([Animation::Wiggle])
        {
            let (at, keys) = animation
                .keyframes(c, rate, Time::seconds(5), Time::seconds(9))
                .unwrap();
            let landing = keys.landing(c, rate, at);
            assert!(landing.iter().all(Option::is_some), "{animation:?}");
            assert!(
                keys.marks
                    .iter()
                    .flat_map(|m| &m.keys)
                    .all(|k| k.field.holds(k.value))
            );
        }
        let mut short = c.clone();
        short.duration = Time::from_ratio(1, 60).unwrap();
        assert!(
            Animation::PopIn
                .keyframes(&short, rate, Time::ZERO, Time::seconds(1))
                .is_err()
        );
    }
}
