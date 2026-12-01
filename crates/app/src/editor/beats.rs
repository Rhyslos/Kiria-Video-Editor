//! "Find the beats" on a Beat pulse effect: the beats of the music under
//! the picture found on a worker (`engine::beats`) and set as the effect's
//! Beat keyframes, one undo step: all of it on each beat, dying away to
//! none a fifth of a second later (sooner when beats come closer).
//!
//! The music is a sound clip under the picture on the timeline that isn't
//! its own: one on a Music track first, else the one that covers most of
//! it; with none, the picture's own sound.

use super::Editor;
use super::clip_job::{self, Doing, Target};
use jobs::{JobHandle, PoolKind, Priority};
use project::effects::Pulse;
use project::look::ONE;
use project::{Clip, ClipId, Ease, Effect, EffectId, Project, Sequence, Time, TrackRole};

/// Finding beats, in the words its messages use.
const FINDING: Doing = Doing {
    running: "Listening for the beats…",
    verb: "find the beats of",
    during: "the beats were being found",
};

/// Beats being found: the effect they go to, the sound clip listened to,
/// and the job.
#[derive(Debug)]
pub struct FindingBeats {
    target: Target,
    sound: Clip,
    job: JobHandle<Vec<f64>>,
}

/// The sound clip on `seq` that a Beat pulse on `picture` listens to: one
/// under it on a Music track first, else the one that covers most of it,
/// never its own linked sound unless there is no other.
pub fn music_under<'a>(seq: &'a Sequence, picture: &Clip) -> Option<&'a Clip> {
    let (from, to) = (picture.start, picture.end());
    let shared = |c: &Clip| {
        let (a, b) = (c.start.max(from), c.end().min(to));
        if a < b { b - a } else { Time::ZERO }
    };
    let own = |c: &Clip| picture.link.is_some() && c.link == picture.link;
    let heard: Vec<(&Clip, bool)> = seq
        .audio_tracks
        .iter()
        .flat_map(|t| {
            let music = t.sound.role == TrackRole::Music;
            t.clips.iter().map(move |c| (c, music))
        })
        .filter(|(c, _)| c.is_file() && shared(c) > Time::ZERO)
        .collect();
    let best = |music_only: bool, own_too: bool| {
        heard
            .iter()
            .filter(|(c, music)| (!music_only || *music) && (own_too || !own(c)))
            .max_by_key(|(c, _)| shared(c))
            .map(|(c, _)| *c)
    };
    best(true, false)
        .or_else(|| best(false, false))
        .or_else(|| best(false, true))
}

/// `effect` with its Beat keyframes at `beats` (moments of the timeline):
/// all of it on each, none a little later, the keyframes it had between the
/// first and the last taken away. `picture` is the clip it is on.
pub fn on_the_beats(effect: &Effect, picture: &Clip, beats: &[Time]) -> Effect {
    let mut next = effect.clone();
    let (Some(first), Some(last)) = (beats.first(), beats.last()) else {
        return next;
    };
    let source = |t: Time| picture.source_at(t);
    let through = (source(*first), source(*last) + Time::seconds(1));
    next.keys.remove(Pulse::BEAT, through);
    for (i, beat) in beats.iter().enumerate() {
        let spacing = beats.get(i + 1).map_or(0.5, |next| (*next - *beat).as_secs_f64());
        let fall = Time::from_flicks((Pulse::fall(spacing) * 705_600_000.0).round() as i128);
        let (on, off) = (source(*beat), source(*beat + fall));
        next.keys.set(Pulse::BEAT, on, (on, on), ONE);
        next.keys
            .set_ease(Pulse::BEAT, (on, on + Time::from_flicks(1)), Ease::Out);
        next.keys.set(Pulse::BEAT, off, (off, off), 0);
        next.keys
            .set_ease(Pulse::BEAT, (off, off + Time::from_flicks(1)), Ease::Hold);
    }
    next
}

impl Editor {
    /// Starts listening for the beats under `clip` for its Beat pulse `effect`.
    pub(super) fn find_beats(&mut self, clip: ClipId, effect: EffectId) -> diag::Result<()> {
        let Some(document) = self.document.as_ref() else {
            return Ok(());
        };
        let project: &Project = document.project();
        let found = clip_job::find(project, clip, effect, FINDING)?;
        let sound = music_under(found.seq, found.clip).ok_or_else(|| {
            diag::AppError::new("There is no music to find the beats of")
                .why("No sound clip plays under this picture.")
                .fix("Put the music on an audio track under the clip, then try again.")
        })?;
        let media = project
            .media
            .get(&sound.media)
            .ok_or_else(|| clip_job::missing("file", FINDING))?;
        // The part of the sound's file that plays under the picture.
        let (from, to) = (
            sound.start.max(found.clip.start),
            sound.end().min(found.clip.end()),
        );
        let (path, stream) = (media.path.clone(), sound.stream);
        let (from_s, to_s) = (
            sound.source_at(from).as_secs_f64(),
            sound.source_at(to).as_secs_f64(),
        );
        let job = self.jobs.submit(
            PoolKind::Analysis,
            Priority::Interactive,
            "find the beats",
            move |_| engine::beats::find(&path, stream, from_s, to_s),
        );
        self.finding_beats = Some(FindingBeats {
            target: found.target,
            sound: sound.clone(),
            job,
        });
        self.status = FINDING.running.into();
        Ok(())
    }

    /// Sets the beats once they are found.
    pub(super) fn beats_news(&mut self, ctx: &egui::Context) {
        let Some(finding) = self.finding_beats.as_ref() else {
            return;
        };
        ctx.request_repaint_after(clip_job::NEWS_EVERY);
        let Some(result) = finding.job.try_result() else {
            return;
        };
        let (target, sound) = (finding.target, finding.sound.clone());
        self.finding_beats = None;
        let seconds = match result {
            Ok(found) => found,
            Err(err) => {
                self.errors.push(&err);
                return;
            }
        };
        if seconds.is_empty() {
            self.status = "No steady beat was heard in the music under it.".into();
            return;
        }
        // Moments of the sound's file to the timeline.
        let beats: Vec<Time> = seconds
            .iter()
            .map(|s| sound.timeline_at(Time::from_flicks((s * 705_600_000.0).round() as i128)))
            .collect();
        let count = beats.len();
        let result = self.with_document(|d| {
            let picture = d
                .project()
                .sequence(target.sequence)
                .and_then(|seq| {
                    seq.video_tracks
                        .iter()
                        .flat_map(|t| t.clips.iter())
                        .find(|c| c.id == target.clip)
                })
                .cloned()
                .ok_or_else(|| clip_job::missing("clip", FINDING))?;
            clip_job::write_back(d, target, FINDING, |e| on_the_beats(e, &picture, &beats))
        });
        match result {
            Ok(()) => self.status = format!("{count} beats found: it pulses on each"),
            Err(err) => self.errors.push(&err),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use project::Command;
    use project::effects::EffectKind;

    #[test]
    fn beats_become_a_rise_and_a_fall_each() {
        let p = crate::inspector::tests::project_with_a_clip();
        let sequence = p.active_sequence;
        let clip = p.active().unwrap().video_tracks[0].clips[0].id;
        let p = Command::AddEffect {
            sequence,
            clip,
            kind: EffectKind::Pulse(Pulse::USUAL),
        }
        .apply(&p)
        .unwrap();
        let picture = p.active().unwrap().video_tracks[0].clips[0].clone();
        let effect = picture.effects.0[0].clone();
        let beats: Vec<Time> = [1, 2, 3].map(|s| picture.start + Time::seconds(s)).to_vec();
        let pulsed = on_the_beats(&effect, &picture, &beats);
        assert_eq!(pulsed.keys.of(Pulse::BEAT).len(), 6);
        let beat = |t: Time| match pulsed.kind_at(picture.source_at(t)) {
            EffectKind::Pulse(p) => p.beat,
            other => panic!("{other:?}"),
        };
        assert_eq!(beat(picture.start + Time::seconds(2)), ONE, "on a beat");
        assert_eq!(
            beat(picture.start + Time::from_ratio(23, 10).unwrap()),
            0,
            "gone by the next"
        );
        let soon = beat(picture.start + Time::from_ratio(205, 100).unwrap());
        assert!(0 < soon && soon < ONE, "dying away: {soon}");
        // Found again: the same keyframes, not twice as many.
        let again = on_the_beats(&pulsed, &picture, &beats);
        assert_eq!(again.keys.of(Pulse::BEAT).len(), 6);
    }

    #[test]
    fn the_music_is_found_under_the_picture() {
        let p = crate::inspector::tests::project_with_a_clip();
        let seq = p.active().unwrap();
        let picture = &seq.video_tracks[0].clips[0];
        // Only its own sound under it, if any: that is what is heard.
        let own = music_under(seq, picture);
        assert!(own.is_none_or(|c| c.link == picture.link));
    }
}
