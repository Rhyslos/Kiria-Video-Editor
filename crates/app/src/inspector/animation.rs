//! The inspector's Animate section: a picture moved in at its start, out
//! at its end or wiggled at the playhead in one click
//! (`project::animations`), lasting the length picked. Each is one undo
//! step of ordinary keyframes, changed afterwards like any others.

use project::animations::Animation;
use project::{Rate, Time};
use ui_kit::Theme;
use ui_kit::inspector;

/// How long an animation lasts. For the session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Length {
    Quarter,
    #[default]
    Half,
    One,
}

impl Length {
    const ALL: [Length; 3] = [Length::Quarter, Length::Half, Length::One];

    fn label(self) -> &'static str {
        match self {
            Length::Quarter => "¼ s",
            Length::Half => "½ s",
            Length::One => "1 s",
        }
    }

    /// As a time on the timeline.
    pub fn time(self) -> Time {
        match self {
            Length::Quarter => Time::from_flicks(705_600_000 / 4),
            Length::Half => Time::from_flicks(705_600_000 / 2),
            Length::One => Time::seconds(1),
        }
    }
}

/// Draws the section. `frames` is how many timeline frames the clip lasts:
/// a single frame has nothing to animate.
pub(super) fn section(
    ui: &mut egui::Ui,
    theme: &Theme,
    length: &mut Length,
    frames: i64,
) -> Option<Animation> {
    let mut picked = None;
    inspector::section(ui, theme, "Animate", "In, out, wiggle", false, |ui| {
        ui.add_enabled_ui(frames > 1, |ui| {
            let mut row = |ui: &mut egui::Ui, label: &str, animations: &[Animation]| {
                ui.horizontal_wrapped(|ui| {
                    inspector::label_cell(ui, theme, label, 86.0);
                    ui.spacing_mut().item_spacing.x = 4.0;
                    for animation in animations {
                        if ui
                            .button(animation.label())
                            .on_hover_text(animation.tip())
                            .clicked()
                        {
                            picked = Some(*animation);
                        }
                    }
                });
            };
            row(ui, "In", &Animation::IN);
            row(ui, "Out", &Animation::OUT);
            row(ui, "Here", &[Animation::Wiggle]);
            ui.horizontal_wrapped(|ui| {
                inspector::label_cell(ui, theme, "Lasting", 86.0);
                ui.spacing_mut().item_spacing.x = 4.0;
                for choice in Length::ALL {
                    ui.selectable_value(length, choice, choice.label());
                }
            });
        });
        ui.label(
            egui::RichText::new(
                "Made of keyframes: change their ease or move them like any others. Doing it again replaces them.",
            )
            .color(theme.muted)
            .size(12.0),
        );
    });
    picked
}

/// How many frames of `rate` `clip` lasts.
pub(super) fn frames(clip: &project::Clip, rate: Rate) -> i64 {
    rate.frame_at(clip.end()) - rate.frame_at(clip.start)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lengths_are_exact_parts_of_a_second() {
        assert_eq!(Length::default(), Length::Half);
        let rate = Rate::FPS_60;
        assert_eq!(rate.frame_at(Length::Half.time()), 30);
        assert_eq!(rate.frame_at(Length::One.time()), 60);
        assert_eq!(rate.frame_at(Length::Quarter.time()), 15);
    }
}
