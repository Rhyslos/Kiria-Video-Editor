//! The inspector's Sound effects section: a sound clip's voice (made to
//! come through a telephone, a radio or a megaphone, heard from under
//! water, or a robot's), its bitcrusher and a wave through it (chorus,
//! flanger, phaser, tremolo), its tape start, stop and stutter and a
//! reverse reverb swell before it, picked with a click each, one
//! `SetClipFx` undo step for the clip and every other sound clip it sets
//! together (`sound::sound_targets`). Only clips of recordings have them.

use project::clip_fx::{ClipFx, Crush, Modulation, Swell, VoiceStyle};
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

/// One of a clip's tape switches, to flip.
type Field = fn(&mut ClipFx) -> &mut bool;

/// What a wave does, for its button's tooltip.
fn modulation_tip(modulation: Modulation) -> &'static str {
    match modulation {
        Modulation::Off => "No wave through it",
        Modulation::Chorus => "A few copies a little late and wavering: one voice as several",
        Modulation::Flanger => "A sweeping whoosh, as a jet flying over",
        Modulation::Phaser => "A swirl of notches sweeping through the sound",
        Modulation::Tremolo => "Its volume wobbling five times a second",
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
    let mut said: Vec<String> = Vec::new();
    if fx.voice != VoiceStyle::Off {
        said.push(fx.voice.name().to_owned());
    }
    if fx.crush != Crush::Off {
        said.push(format!("lo-fi {}", fx.crush.name().to_lowercase()));
    }
    if fx.modulation != Modulation::Off {
        said.push(fx.modulation.name().to_lowercase());
    }
    for (on, name) in [
        (fx.tape_start, "tape start"),
        (fx.tape_stop, "tape stop"),
        (fx.stutter, "stutter"),
    ] {
        if on {
            said.push(name.to_owned());
        }
    }
    if fx.swell != Swell::Off {
        said.push("reverse swell".to_owned());
    }
    let summary = match said.is_empty() {
        true => "None".to_owned(),
        false => {
            let joined = said.join(", ");
            let mut letters = joined.chars();
            letters.next().map_or(String::new(), |first| {
                first.to_uppercase().chain(letters).collect()
            })
        }
    };
    let changed = !said.is_empty();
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
        ui.horizontal_wrapped(|ui| {
            inspector::label_cell(ui, theme, "Wave", 86.0);
            ui.spacing_mut().item_spacing.x = 4.0;
            for modulation in Modulation::ALL {
                if ui
                    .selectable_label(fx.modulation == modulation, modulation.name())
                    .on_hover_text(modulation_tip(modulation))
                    .clicked()
                    && fx.modulation != modulation
                {
                    picked = Some(ClipFx {
                        modulation,
                        ..fx.clone()
                    });
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            inspector::label_cell(ui, theme, "Tape", 86.0);
            ui.spacing_mut().item_spacing.x = 4.0;
            let toggles: [(bool, &str, &str, Field); 3] = [
                (
                    fx.tape_start,
                    "Start",
                    "Winds up from a halt over its first moments, as a tape started",
                    |f| &mut f.tape_start,
                ),
                (
                    fx.tape_stop,
                    "Stop",
                    "Slows to a halt over its last moments, as a tape stopped",
                    |f| &mut f.tape_stop,
                ),
                (
                    fx.stutter,
                    "Stutter",
                    "Its first eighth of a second four times, then on",
                    |f| &mut f.stutter,
                ),
            ];
            for (on, name, tip, field) in toggles {
                if ui.selectable_label(on, name).on_hover_text(tip).clicked() {
                    let mut next = fx.clone();
                    *field(&mut next) = !on;
                    picked = Some(next);
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            inspector::label_cell(ui, theme, "Swell", 86.0);
            ui.spacing_mut().item_spacing.x = 4.0;
            for swell in Swell::ALL {
                let tip = match swell {
                    Swell::Off => "Nothing before the clip",
                    _ => {
                        "The echo of its first sound played backwards, rising into it before the clip starts"
                    }
                };
                if ui
                    .selectable_label(fx.swell == swell, swell.name())
                    .on_hover_text(tip)
                    .clicked()
                    && fx.swell != swell
                {
                    picked = Some(ClipFx { swell, ..fx.clone() });
                }
            }
        });
    });
    if clicks.reset {
        picked = Some(ClipFx {
            voice: VoiceStyle::Off,
            crush: Crush::Off,
            modulation: Modulation::Off,
            tape_start: false,
            tape_stop: false,
            stutter: false,
            swell: Swell::Off,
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
                modulation: chosen.modulation,
                tape_start: chosen.tape_start,
                tape_stop: chosen.tape_stop,
                stutter: chosen.stutter,
                swell: chosen.swell,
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
