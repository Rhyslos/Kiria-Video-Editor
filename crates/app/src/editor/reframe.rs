//! "Fill and follow the action" in the inspector's Transform: a picture
//! of another shape than the timeline (a wide recording on a tall
//! timeline) made to fill the frame, its position keyframed to follow
//! where the action is (`engine::reframe`, on a worker), in one undo step:
//! the size that fills, then the keyframes (`Animate`, which replaces the
//! position keyframes it lies over). The keyframes are ordinary ones,
//! changed or removed like any others.

use super::Editor;
use engine::reframe::Along;
use jobs::{JobHandle, PoolKind, Priority};
use project::clipboard::{CopiedKey, CopiedKeyframes, CopiedMark};
use project::look::ONE;
use project::{Clip, ClipId, Command, Ease, Look, LookField, Rate, Sequence, SequenceId, Time};

/// The action being looked for.
#[derive(Debug)]
pub struct Reframing {
    sequence: SequenceId,
    clip: ClipId,
    picture: (u32, u32),
    along: Along,
    job: JobHandle<Vec<(Time, f64)>>,
}

/// Which way a picture of `picture`'s shape moves when it fills a frame of
/// `frame`'s: none when the shapes are the same (within 1 %).
pub fn along(picture: (u32, u32), frame: (u32, u32)) -> Option<Along> {
    let shape = |s: (u32, u32)| f64::from(s.0.max(1)) / f64::from(s.1.max(1));
    let (p, f) = (shape(picture), shape(frame));
    if (p / f - 1.0).abs() < 0.01 {
        None
    } else if p > f {
        Some(Along::Across)
    } else {
        Some(Along::Down)
    }
}

/// The undo step that makes `clip` (showing a picture of `picture` pixels
/// on `seq`) fill the frame and follow `places` (moments of its file, 0 to
/// 1 of the picture along `along`): its size to fill and the other way
/// centred, then its position keyframed, never so far that the frame's
/// edge shows. `None` when no place lands on the clip.
pub fn reframed(
    seq: &Sequence,
    clip: &Clip,
    picture: (u32, u32),
    places: &[(Time, f64)],
    along: Along,
) -> Option<Command> {
    let rate: Rate = seq.settings.frame_rate;
    let frame = (seq.settings.width, seq.settings.height);
    let (pw, ph) = (f64::from(picture.0.max(1)), f64::from(picture.1.max(1)));
    let (fw, fh) = (f64::from(frame.0.max(1)), f64::from(frame.1.max(1)));
    let fills = (fw / pw).max(fh / ph);
    let fits = (fw / pw).min(fh / ph);
    let scale = ((fills / fits) * f64::from(ONE)).round() as i32;
    // The picture's length along the way it moves, and the frame's, in
    // frame pixels.
    let (shown, side, field) = match along {
        Along::Across => (pw * fills, fw, LookField::X),
        Along::Down => (ph * fills, fh, LookField::Y),
    };
    let most = ((shown - side) / 2.0).max(0.0);
    let value = |middle: f64| {
        let off = ((0.5 - middle) * shown).clamp(-most, most);
        (off / side * f64::from(ONE)).round() as i32
    };
    let (first, end) = (rate.frame_at(clip.start), rate.frame_at(clip.end()));
    let mut marks: Vec<(i64, i32)> = Vec::new();
    for (at, middle) in places {
        let frame = clip.frame_showing(*at, rate);
        if !(first..end).contains(&frame) {
            continue;
        }
        match marks.last_mut() {
            Some(last) if last.0 == frame => last.1 = value(*middle),
            Some(last) if last.0 > frame => {}
            _ => marks.push((frame, value(*middle))),
        }
    }
    let start = marks.first()?.0;
    let keyframes = CopiedKeyframes {
        marks: marks
            .iter()
            .map(|(frame, v)| CopiedMark {
                after: rate.frame_start(*frame) - rate.frame_start(start),
                keys: vec![CopiedKey {
                    field,
                    value: *v,
                    ease: Ease::Linear,
                }],
            })
            .collect(),
    };
    let look = Look {
        scale,
        x: 0,
        y: 0,
        ..clip.look
    }
    .within_limits();
    Some(Command::Steps(vec![
        Command::SetLook {
            sequence: seq.id,
            clip: clip.id,
            look,
        },
        Command::Animate {
            sequence: seq.id,
            clip: clip.id,
            at: rate.frame_start(start),
            keyframes,
        },
    ]))
}

impl Editor {
    /// Starts looking for where the action is in `clip`.
    pub(super) fn reframe(&mut self, clip: ClipId) {
        let Some(project) = self.document.as_ref().map(|d| d.project()) else {
            return;
        };
        let Some(seq) = project.active() else {
            return;
        };
        let Some(found) = seq
            .video_tracks
            .iter()
            .flat_map(|t| t.clips.iter())
            .find(|c| c.id == clip)
        else {
            return;
        };
        let Some(media) = project.media.get(&found.media).filter(|_| found.is_file()) else {
            self.status = "Only a recording's picture can follow its action.".into();
            return;
        };
        let Some(video) = media.info.video.as_ref() else {
            return;
        };
        let picture = video.display_size();
        let Some(along) = along(picture, (seq.settings.width, seq.settings.height)) else {
            self.status = "The picture has the timeline's shape already: it fills the frame as it is.".into();
            return;
        };
        let (path, stream, rotation) = (media.path.clone(), found.stream, video.rotation);
        let from = found.source_in.as_secs_f64();
        let to = from + found.source_len().as_secs_f64();
        let job = self.jobs.submit(
            PoolKind::Analysis,
            Priority::Interactive,
            "follow the action",
            move |_| engine::reframe::find(&path, stream, rotation, (from, to), along),
        );
        self.reframing = Some(Reframing {
            sequence: seq.id,
            clip,
            picture,
            along,
            job,
        });
        self.status = "Looking for the action…".into();
    }

    /// Fills the frame and follows the action once it is found.
    pub(super) fn reframe_news(&mut self, ctx: &egui::Context) {
        let Some(reframing) = self.reframing.as_ref() else {
            return;
        };
        ctx.request_repaint_after(std::time::Duration::from_millis(100));
        let Some(result) = reframing.job.try_result() else {
            return;
        };
        let (sequence, clip, picture, along) = (
            reframing.sequence,
            reframing.clip,
            reframing.picture,
            reframing.along,
        );
        self.reframing = None;
        let places = match result {
            Ok(places) => places,
            Err(err) => {
                self.errors.push(&err);
                return;
            }
        };
        let mut done = false;
        let result = self.with_document(|d| {
            let project = d.project();
            let Some(seq) = project.sequence(sequence) else {
                return Ok(());
            };
            let Some(found) = seq
                .video_tracks
                .iter()
                .flat_map(|t| t.clips.iter())
                .find(|c| c.id == clip)
            else {
                return Ok(());
            };
            let Some(command) = reframed(seq, found, picture, &places, along) else {
                return Ok(());
            };
            done = true;
            d.apply(command)
        });
        match result {
            Err(err) => self.errors.push(&err),
            Ok(()) if done => {
                self.status = "It fills the frame and follows the action: its position keyframes can be changed like any others.".into();
            }
            Ok(()) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use project::{Project, SequenceSettings};

    fn tall_timeline_with_a_clip() -> (Project, SequenceId, ClipId) {
        let p = crate::inspector::tests::project_with_a_clip();
        let sequence = p.active_sequence;
        let p = Command::SetSettings {
            sequence,
            settings: SequenceSettings {
                width: 1080,
                height: 1920,
                ..SequenceSettings::GAME_CLIP
            },
        }
        .apply(&p)
        .unwrap();
        let clip = p.active().unwrap().video_tracks[0].clips[0].id;
        (p, sequence, clip)
    }

    #[test]
    fn a_wide_picture_on_a_tall_timeline_moves_across() {
        assert_eq!(along((1920, 1080), (1080, 1920)), Some(Along::Across));
        assert_eq!(along((1080, 1920), (1920, 1080)), Some(Along::Down));
        assert_eq!(along((1920, 1080), (3840, 2160)), None);
    }

    #[test]
    fn it_fills_the_frame_and_follows_without_showing_an_edge() {
        let (p, sequence, clip) = tall_timeline_with_a_clip();
        let seq = p.sequence(sequence).unwrap();
        let c = seq.video_tracks[0].clips[0].clone();
        let at = |s: i64| c.source_in + Time::seconds(s);
        // The action in the middle, then far right (past what can be
        // shown), then left of the middle.
        let places = [(at(0), 0.5), (at(1), 1.0), (at(2), 0.25)];
        let command = reframed(seq, &c, (1920, 1080), &places, Along::Across).unwrap();
        let p = command.apply(&p).unwrap();
        let after = p.sequence(sequence).unwrap().video_tracks[0].clips[0].clone();
        assert_eq!(after.id, clip);
        // 1920 × 1080 filling 1080 × 1920: 1920 / 1080 of the fitted size.
        let fill = (1920.0f64 / 1080.0 * 1920.0 / 1080.0 * f64::from(ONE)).round() as i32;
        assert_eq!(after.look.scale, fill);
        let x = |s: i64| after.look_at(c.start + Time::seconds(s)).x;
        assert_eq!(x(0), 0, "centred");
        // Shown 3413 wide in a 1080 frame: at most 1167 pixels either way.
        let most = ((3413.333 - 1080.0) / 2.0 / 1080.0 * f64::from(ONE)).round() as i32;
        assert!(
            (x(1) + most).abs() < 50,
            "as far right as it goes: {} of {}",
            x(1),
            -most
        );
        assert!(x(2) > 0, "left of the middle moves it right: {}", x(2));
    }
}
