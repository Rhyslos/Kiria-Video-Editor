//! The inspector's Sound effects section: a sound clip's voice (made to
//! come through a telephone, a radio or a megaphone, heard from under
//! water, or a robot's) and its bitcrusher, picked with a click each, one
//! `SetClipFx` undo step for the clip and every other sound clip it sets
//! together (`sound::sound_targets`). Only clips of recordings have them.

use project::clip_fx::{ClipFx, Crush, VoiceStyle};
use project::{Clip, Command, SequenceId};
use ui_kit::Theme;
use ui_kit::inspector;

/// What a voice does, for its button's tooltip.
fn voice_tip(voice: VoiceStyle) -> &'static str {
    match voice {
        VoiceStyle::Off => "As it was recorded",
        VoiceStyle::Telephone => "Through a phone line: thin and a little crackly",
        VoiceStyle::Radio => "Through a small radio",
        VoiceStyle::Megaphone => "Through a loud-hailer: narrow and harsh",
        VoiceStyle::Underwater => "Heard from under water: muffled, only the lows",
        VoiceStyle::Robot => "A robot's voice: buzzing and metallic",
    }
}

/// Draws the section for `targets` (the sound clips it sets, the first
/// shown). Returns the undo step a click asked for.
pub(super) fn section(
    ui: &mut egui::Ui,
    theme: &Theme,
    sequence: SequenceId,
    targets: &[&Clip],
) -> Option<Command> {
    let files: Vec<&Clip> = targets.iter().copied().filter(|c| c.is_file()).collect();
    let first = files.first()?;
    let fx = &first.fx;
    let mut picked: Option<ClipFx> = None;
    let summary = match (fx.voice, fx.crush) {
        (VoiceStyle::Off, Crush::Off) => "None".to_owned(),
        (voice, Crush::Off) => voice.name().to_owned(),
        (VoiceStyle::Off, crush) => format!("Lo-fi {}", crush.name().to_lowercase()),
        (voice, crush) => format!("{}, lo-fi {}", voice.name(), crush.name().to_lowercase()),
    };
    let changed = fx.voice != VoiceStyle::Off || fx.crush != Crush::Off;
    let clicks = inspector::section(ui, theme, "Sound effects", &summary, changed, |ui| {
        ui.horizontal_wrapped(|ui| {
            inspector::label_cell(ui, theme, "Voice", 86.0);
            ui.spacing_mut().item_spacing.x = 4.0;
            for voice in VoiceStyle::ALL {
                if ui
                    .selectable_label(fx.voice == voice, voice.name())
                    .on_hover_text(voice_tip(voice))
                    .clicked()
                    && fx.voice != voice
                {
                    picked = Some(ClipFx { voice, ..fx.clone() });
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            inspector::label_cell(ui, theme, "Lo-fi", 86.0);
            ui.spacing_mut().item_spacing.x = 4.0;
            for crush in Crush::ALL {
                if ui
                    .selectable_label(fx.crush == crush, crush.name())
                    .on_hover_text("Fewer levels and a lower rate, as an old games console played sound")
                    .clicked()
                    && fx.crush != crush
                {
                    picked = Some(ClipFx { crush, ..fx.clone() });
                }
            }
        });
    });
    if clicks.reset {
        picked = Some(ClipFx {
            voice: VoiceStyle::Off,
            crush: Crush::Off,
            ..fx.clone()
        });
    }
    let chosen = picked?;
    let steps: Vec<Command> = files
        .iter()
        .map(|c| Command::SetClipFx {
            sequence,
            clip: c.id,
            fx: Box::new(ClipFx {
                voice: chosen.voice,
                crush: chosen.crush,
                ..c.fx.clone()
            }),
        })
        .collect();
    Some(if steps.len() == 1 {
        steps.into_iter().next()?
    } else {
        Command::Steps(steps)
    })
}
