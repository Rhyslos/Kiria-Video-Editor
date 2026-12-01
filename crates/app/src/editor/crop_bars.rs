//! "Black bars" in the inspector's Crop: the bars along a recording's
//! edges found on a worker (`engine::bars`, frames spread over the clip)
//! and cut away, the part left as large as fits the frame, in one undo
//! step, on the clip and every other selected clip of the same recording.
//! The Crop section then offers to make the timeline that size.

use super::Editor;
use jobs::{JobHandle, PoolKind, Priority};
use project::{ClipId, SequenceId};

/// Bars being looked for.
#[derive(Debug)]
pub struct FindingBars {
    sequence: SequenceId,
    /// The clip asked for, and the other selected clips of its recording.
    clips: Vec<ClipId>,
    job: JobHandle<engine::bars::Bars>,
}

impl Editor {
    /// Starts looking for `clip`'s black bars.
    pub(super) fn find_bars(&mut self, clip: ClipId) {
        let Some(project) = self.document.as_ref().map(|d| d.project()) else {
            return;
        };
        let Some(seq) = project.active() else {
            return;
        };
        let Some(found) = seq.tracks().flat_map(|t| t.clips.iter()).find(|c| c.id == clip) else {
            return;
        };
        let Some(media) = project.media.get(&found.media).filter(|_| found.is_file()) else {
            self.status = "Only a recording's picture has bars to find.".into();
            return;
        };
        let rotation = media.info.video.as_ref().map_or(0, |v| v.rotation);
        let (path, stream) = (media.path.clone(), found.stream);
        let from = found.source_in.as_secs_f64();
        let to = from + found.source_len().as_secs_f64();
        let job = self.jobs.submit(
            PoolKind::Analysis,
            Priority::Interactive,
            "find black bars",
            move |_| engine::bars::find(&path, stream, rotation, from, to),
        );
        let mut clips = vec![clip];
        clips.extend(
            seq.tracks()
                .flat_map(|t| t.clips.iter())
                .filter(|c| {
                    c.id != clip && c.is_file() && c.media == found.media && self.selected.contains(&c.id)
                })
                .map(|c| c.id),
        );
        self.finding_bars = Some(FindingBars {
            sequence: seq.id,
            clips,
            job,
        });
        self.status = "Looking for black bars…".into();
    }

    /// Cuts the bars away once they are found.
    pub(super) fn bars_news(&mut self, ctx: &egui::Context) {
        let Some(finding) = self.finding_bars.as_ref() else {
            return;
        };
        ctx.request_repaint_after(std::time::Duration::from_millis(100));
        let Some(result) = finding.job.try_result() else {
            return;
        };
        let (sequence, clips) = (finding.sequence, finding.clips.clone());
        self.finding_bars = None;
        let bars = match result {
            Ok(bars) => bars,
            Err(err) => {
                self.errors.push(&err);
                return;
            }
        };
        if !bars.any() {
            self.status = "No black bars found along the picture's edges.".into();
            return;
        }
        let playhead = self.playhead_on_frame();
        let mut applied = None;
        let result = self.with_document(|d| {
            let project = d.project();
            let Some(seq) = project.sequence(sequence) else {
                return Ok(());
            };
            let rate = seq.settings.frame_rate;
            let chosen: Vec<_> = seq
                .tracks()
                .flat_map(|t| t.clips.iter())
                .filter(|c| clips.contains(&c.id))
                .map(|found| {
                    let at = found.moment(playhead, rate);
                    (found.id, at, found.look_at(at))
                })
                .collect();
            if chosen.is_empty() {
                return Ok(());
            }
            let (command, resized) = crate::inspector::cropped(seq, bars.picture, bars.shares(), &chosen);
            applied = Some((bars.inside(), resized));
            d.apply(command)
        });
        match (result, applied) {
            (Err(err), _) => self.errors.push(&err),
            (Ok(()), Some(((w, h), Some(_)))) => {
                self.status = format!("Black bars cut away: the picture and the timeline are {w}×{h}.");
            }
            (Ok(()), Some(((w, h), None))) => {
                self.status = format!(
                    "Black bars cut away: the picture is {w}×{h}. The timeline has another shape: Crop › Timeline makes it {w}×{h}."
                );
            }
            (Ok(()), None) => {}
        }
    }
}
