//! Webcam frames: a few effects that go together round a facecam
//! (rounded corners, an outline, a shadow), put on a picture in one undo
//! step. A frame is only a way to add effects: nothing about it is kept,
//! and each of its effects is tuned in the inspector like any other.

use project::effects::{Corners, Outline, Paint, Shadow};
use project::look::ONE;
use project::{ClipId, Command, EffectKind, Project, SequenceId};

/// One frame of the drawer's Webcam frames group.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Frame {
    Soft,
    Round,
    Neon,
    Thick,
    Floating,
    Accent,
}

impl Frame {
    pub const ALL: [Frame; 6] = [
        Frame::Soft,
        Frame::Round,
        Frame::Neon,
        Frame::Thick,
        Frame::Floating,
        Frame::Accent,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Frame::Soft => "Soft frame",
            Frame::Round => "Round frame",
            Frame::Neon => "Neon frame",
            Frame::Thick => "Thick border",
            Frame::Floating => "Floating",
            Frame::Accent => "Accent frame",
        }
    }

    pub fn line(self) -> &'static str {
        match self {
            Frame::Soft => "Rounded corners, a thin white line and a shadow",
            Frame::Round => "Fully round ends with a white ring: a circle when the picture is cropped square",
            Frame::Neon => "A bright cyan line glowing round it",
            Frame::Thick => "A thick white border, as a photograph's, and a shadow",
            Frame::Floating => "Rounded, no line, a deep soft shadow lifting it off the game",
            Frame::Accent => "Rounded with an orange line, to match the accent titles",
        }
    }

    /// The colour the thumbnail draws its line in.
    pub fn colour(self) -> [u8; 3] {
        match self {
            Frame::Neon => NEON,
            Frame::Accent => ACCENT,
            _ => [255, 255, 255],
        }
    }

    /// The effects it puts on, in order.
    pub fn effects(self) -> Vec<EffectKind> {
        let corners = |radius| EffectKind::Corners(Corners { radius });
        let outline = |width, colour| EffectKind::Outline(Outline { width, colour });
        let shadow = EffectKind::Shadow(Shadow::USUAL);
        match self {
            Frame::Soft => vec![corners(ONE / 5), outline(ONE / 10, Paint::WHITE), shadow],
            Frame::Round => vec![corners(ONE), outline(ONE / 5, Paint::WHITE), shadow],
            Frame::Neon => vec![
                corners(ONE * 15 / 100),
                outline(ONE / 10, Paint::from_rgb(NEON)),
                // A shadow of the line's colour that falls nowhere: a glow.
                EffectKind::Shadow(Shadow {
                    amount: ONE * 9 / 10,
                    softness: ONE * 6 / 10,
                    distance: 0,
                    direction: 0,
                    colour: Paint::from_rgb(NEON),
                }),
            ],
            Frame::Thick => vec![corners(ONE / 20), outline(ONE * 6 / 10, Paint::WHITE), shadow],
            Frame::Floating => vec![
                corners(ONE / 4),
                EffectKind::Shadow(Shadow {
                    amount: ONE * 8 / 10,
                    softness: ONE * 7 / 10,
                    distance: ONE * 4 / 10,
                    direction: ONE / 4,
                    colour: Paint::BLACK,
                }),
            ],
            Frame::Accent => vec![
                corners(ONE / 5),
                outline(ONE * 15 / 100, Paint::from_rgb(ACCENT)),
                shadow,
            ],
        }
    }

    /// The command that puts it on `clip`, one undo step: the effects of
    /// its kinds already there (an earlier frame's corners, outline and
    /// shadow) are taken off first, so trying one frame after another
    /// swaps them. `None` when the clip isn't a picture of `sequence`.
    pub fn command(self, project: &Project, sequence: SequenceId, clip: ClipId) -> Option<Command> {
        let seq = project.sequences.iter().find(|s| s.id == sequence)?;
        let found = seq
            .video_tracks
            .iter()
            .flat_map(|t| t.clips.iter())
            .find(|c| c.id == clip)?;
        let adding = self.effects();
        let same = |kind: &EffectKind| {
            adding
                .iter()
                .any(|a| std::mem::discriminant(a) == std::mem::discriminant(kind))
        };
        let mut kept = found.effects.clone();
        kept.0.retain(|e| !same(&e.kind));
        let mut steps = Vec::new();
        if kept.0.len() != found.effects.0.len() {
            steps.push(Command::SetEffects {
                sequence,
                clip,
                effects: Box::new(kept),
            });
        }
        steps.extend(
            adding
                .into_iter()
                .map(|kind| Command::AddEffect { sequence, clip, kind }),
        );
        Some(Command::Steps(steps))
    }
}

/// The neon frame's cyan.
const NEON: [u8; 3] = [0, 230, 255];

/// The accent frame's orange, the accent titles' own.
const ACCENT: [u8; 3] = [255, 170, 0];

/// A frame by its place in [`Frame::ALL`].
pub fn by_index(index: u32) -> Option<Frame> {
    Frame::ALL.get(index as usize).copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture_project() -> (Project, SequenceId, ClipId) {
        let p = crate::inspector::tests::project_with_a_clip();
        let clip = p.active().unwrap().video_tracks[0].clips[0].id;
        (p.clone(), p.active_sequence, clip)
    }

    #[test]
    fn every_frame_puts_on_its_effects() {
        let (p, sequence, clip) = picture_project();
        for frame in Frame::ALL {
            let done = frame.command(&p, sequence, clip).unwrap().apply(&p).unwrap();
            let effects: Vec<EffectKind> = done.active().unwrap().video_tracks[0].clips[0]
                .effects
                .iter()
                .map(|e| e.kind)
                .collect();
            assert_eq!(effects, frame.effects(), "{}", frame.name());
        }
    }

    #[test]
    fn a_second_frame_replaces_the_first() {
        let (p, sequence, clip) = picture_project();
        let soft = Frame::Soft
            .command(&p, sequence, clip)
            .unwrap()
            .apply(&p)
            .unwrap();
        let neon = Frame::Neon
            .command(&soft, sequence, clip)
            .unwrap()
            .apply(&soft)
            .unwrap();
        let effects: Vec<EffectKind> = neon.active().unwrap().video_tracks[0].clips[0]
            .effects
            .iter()
            .map(|e| e.kind)
            .collect();
        assert_eq!(effects, Frame::Neon.effects());
    }

    #[test]
    fn a_frame_keeps_other_effects() {
        let (p, sequence, clip) = picture_project();
        let blurred = Command::AddEffect {
            sequence,
            clip,
            kind: EffectKind::ALL[0],
        }
        .apply(&p)
        .unwrap();
        let framed = Frame::Floating
            .command(&blurred, sequence, clip)
            .unwrap()
            .apply(&blurred)
            .unwrap();
        let clip = &framed.active().unwrap().video_tracks[0].clips[0];
        assert_eq!(clip.effects.0.len(), 1 + Frame::Floating.effects().len());
        assert_eq!(clip.effects.0[0].kind, EffectKind::ALL[0]);
    }
}
