//! The inspector's Effects section: a picture's effects in the order they
//! are applied, each with its settings, a switch, arrows to move it and a
//! button to take it away; "Add effect" puts a new one at the end.
//!
//! A setting being dragged is kept by the inspector (shown in the viewer at
//! once) and becomes one undo step when let go (`SetEffects`); a click on a
//! switch, an arrow, a remove button or Add is one step at once.
//!
//! Every setting has the keyframe control the look's rows have: the
//! diamond adds a keyframe at the playhead (or removes the one there), the
//! arrows go to the one before or after, a right-click on a filled diamond
//! picks its ease. The values shown are the effect's at the playhead.

use project::effects::{Paint, Spot};
use project::keyframes::Ease;
use project::look::ONE;
use project::{Clip, Command, EffectKind, Effects, Rate, SequenceId, Time};
use ui_kit::Theme;
use ui_kit::inspector::{self, Number, Touched};
use ui_kit::keyframe::{KeyState, Keys};

/// What the section asked for.
#[derive(Debug, Default)]
pub struct Asked {
    /// Finished changes: each one undo step.
    pub commands: Vec<Command>,
    /// The effects as a setting being dragged leaves them, not yet a step.
    pub dragging: Option<Effects>,
    /// Whether a setting is still held: no step yet.
    pub busy: bool,
    /// Where the playhead was asked to go (an arrow beside a keyframe).
    pub seek: Option<Time>,
    /// The effect whose box is to follow what it covers from the playhead.
    pub follow: Option<project::EffectId>,
    /// The Stabilise effect whose correction is to be found.
    pub steady: Option<project::EffectId>,
    /// The Beat pulse whose beats are to be found in the music under it.
    pub beats: Option<project::EffectId>,
    /// "Keep as a recipe": the effects shown, to be named and kept.
    pub keep_recipe: bool,
    /// The effect whose mask is to follow what it covers from the playhead.
    pub follow_mask: Option<project::EffectId>,
}

/// Where the playhead is, for the settings shown and the keyframe controls.
#[derive(Debug, Clone, Copy)]
pub struct At<'a> {
    pub clip: &'a Clip,
    pub playhead: Time,
    pub rate: Rate,
}

/// How a setting's whole millionths are shown.
#[derive(Debug, Clone, Copy)]
enum Show {
    /// 0 to 100 %.
    Percent,
    /// As a size: 0 is 100 %, `ONE` is this many %.
    Size(f64),
    /// As a direction: 0 to 360°.
    Degrees,
    /// On (from a half up) or off: a tick.
    Switch,
    /// A colour: this setting is red, the next two green and blue.
    Colour,
    /// A screen's colour to key out, as a colour.
    Screen,
    /// As a shape: 1 : 1 to 3 : 1.
    Ratio,
    /// -100 % to 100 %, the middle 0.
    Signed,
    /// A count from the first number in steps of the second, as many steps
    /// as the third: whole counts only.
    Steps(f64, f64, f64),
    /// Green or blue of the colour before it: no row of its own.
    ColourPart,
    /// Seconds, 0 to this many.
    Seconds(f64),
}

/// Each setting of an effect, in [`EffectKind::numbers`] order: its label
/// and how it is shown.
fn knobs(kind: &EffectKind) -> &'static [(&'static str, Show)] {
    use Show::{Degrees, Percent, Size, Switch};
    const BOX: [(&str, Show); 4] = [
        ("Left", Percent),
        ("Top", Percent),
        ("Width", Percent),
        ("Height", Percent),
    ];
    match kind {
        EffectKind::Vignette(_) => &[("Amount", Percent), ("Size", Percent), ("Softness", Percent)],
        EffectKind::Grain(_) => &[("Amount", Percent), ("Size", Percent)],
        EffectKind::Sharpen(_) => &[("Amount", Percent), ("Size", Percent)],
        EffectKind::Glow(_) => &[("Amount", Percent), ("Threshold", Percent), ("Spread", Percent)],
        EffectKind::Blur(_) => &[("Amount", Percent), BOX[0], BOX[1], BOX[2], BOX[3]],
        EffectKind::Pixelate(_) => &[("Block size", Percent), BOX[0], BOX[1], BOX[2], BOX[3]],
        EffectKind::Zoom(_) => &[
            ("Zoom at end", Size(300.0)),
            ("Point across", Percent),
            ("Point down", Percent),
            ("Keep it sharp", Percent),
        ],
        EffectKind::Shake(_) => &[("Amount", Percent), ("Speed", Percent)],
        EffectKind::Stabilise(_) => &[
            ("Smoothing", Percent),
            ("Zoom", Size(150.0)),
            ("View across", Percent),
            ("View down", Percent),
        ],
        EffectKind::Pan(_) => &[
            ("Zoom", Size(200.0)),
            ("From across", Percent),
            ("From down", Percent),
            ("To across", Percent),
            ("To down", Percent),
        ],
        EffectKind::Mirror(_) => &[("Left for right", Switch), ("Top for bottom", Switch)],
        EffectKind::Corners(_) => &[("Roundness", Percent)],
        EffectKind::Outline(_) => &[
            ("Width", Percent),
            ("Colour", Show::Colour),
            ("", Show::ColourPart),
            ("", Show::ColourPart),
        ],
        EffectKind::Shadow(_) => &[
            ("Darkness", Percent),
            ("Softness", Percent),
            ("Distance", Percent),
            ("Direction", Degrees),
            ("Colour", Show::Colour),
            ("", Show::ColourPart),
            ("", Show::ColourPart),
        ],
        EffectKind::Key(_) => &[
            ("Tolerance", Percent),
            ("Softness", Percent),
            ("Spill removal", Percent),
            ("Screen", Show::Screen),
            ("", Show::ColourPart),
            ("", Show::ColourPart),
        ],
        EffectKind::Letterbox(_) => &[("Shape", Show::Ratio)],
        EffectKind::Mono(_) | EffectKind::Sepia(_) | EffectKind::Invert(_) => &[("Amount", Percent)],
        EffectKind::Duotone(_) => &[
            ("Amount", Percent),
            ("Shadows", Show::Colour),
            ("", Show::ColourPart),
            ("", Show::ColourPart),
            ("Highlights", Show::Colour),
            ("", Show::ColourPart),
            ("", Show::ColourPart),
        ],
        EffectKind::Split(_) | EffectKind::Smear(_) => &[("Amount", Percent), ("Direction", Degrees)],
        EffectKind::Radial(_) => &[
            ("Amount", Percent),
            ("Point across", Percent),
            ("Point down", Percent),
        ],
        EffectKind::Glitch(_) => &[("Amount", Percent), ("How often", Percent)],
        EffectKind::Lens(_) => &[("Bend", Show::Signed)],
        EffectKind::Tile(_) => &[("Across", Show::Steps(1.0, 1.0, 7.0))],
        EffectKind::Kaleidoscope(_) => &[("Wedges", Show::Steps(2.0, 2.0, 7.0)), ("Turn", Degrees)],
        EffectKind::Posterise(_) => &[("Shades", Show::Steps(2.0, 1.0, 14.0))],
        EffectKind::Halftone(_) => &[("Dot size", Percent), ("Amount", Percent)],
        EffectKind::Scanlines(_) => &[("Darkness", Percent), ("Spacing", Percent)],
        EffectKind::Leak(_) => &[
            ("Amount", Percent),
            ("Drift", Percent),
            ("Colour", Show::Colour),
            ("", Show::ColourPart),
            ("", Show::ColourPart),
        ],
        EffectKind::Flare(_) => &[("Amount", Percent), ("Across", Percent), ("Down", Percent)],
        EffectKind::Speed(_) => &[
            ("Amount", Percent),
            ("Point across", Percent),
            ("Point down", Percent),
        ],
        EffectKind::Impact(_) => &[("Threshold", Percent), ("Inverted", Switch)],
        EffectKind::Motion(_) => &[("Shutter", Degrees)],
        EffectKind::Flash(_) => &[
            ("Amount", Percent),
            ("Fades out in", Show::Seconds(1.0)),
            ("Colour", Show::Colour),
            ("", Show::ColourPart),
            ("", Show::ColourPart),
        ],
        EffectKind::Rewind(_) => &[("Amount", Percent), ("◀◀ in the corner", Switch)],
        EffectKind::Backdrop(_) => &[("Blur", Percent), ("Darker", Percent)],
        EffectKind::Pulse(_) => &[("Punch in", Percent), ("Flash", Percent), ("Beat", Percent)],
        EffectKind::OldFilm(_) => &[("Amount", Percent), ("Scratches", Percent), ("Flicker", Percent)],
        EffectKind::Tape(_) => &[("Amount", Percent), ("Colour smear", Percent)],
        EffectKind::Crt(_) => &[("Amount", Percent), ("Curve", Percent)],
        EffectKind::Cartoon(_) => &[("Amount", Percent), ("Ink", Percent)],
        EffectKind::Neon(_) => &[("Amount", Percent), ("Width", Percent)],
        EffectKind::Thermal(_) | EffectKind::Night(_) => &[("Amount", Percent)],
        EffectKind::Gradient(_) => &[
            ("Amount", Percent),
            ("Shadows", Show::Colour),
            ("", Show::ColourPart),
            ("", Show::ColourPart),
            ("Middle", Show::Colour),
            ("", Show::ColourPart),
            ("", Show::ColourPart),
            ("Highlights", Show::Colour),
            ("", Show::ColourPart),
            ("", Show::ColourPart),
        ],
        EffectKind::Pop(_) => &[("Amount", Percent), ("Colour kept", Degrees), ("Range", Percent)],
        EffectKind::Snow(_)
        | EffectKind::Rain(_)
        | EffectKind::Confetti(_)
        | EffectKind::Sparks(_)
        | EffectKind::Embers(_)
        | EffectKind::Dust(_) => &[("How many", Percent), ("Speed", Percent)],
        EffectKind::Dirt(_) => &[("Amount", Percent)],
        EffectKind::Rays(_) => &[
            ("Amount", Percent),
            ("Light across", Percent),
            ("Light down", Percent),
        ],
        EffectKind::Ring(_) | EffectKind::Frame(_) | EffectKind::Arrow(_) => &[
            ("Across", Percent),
            ("Down", Percent),
            ("Size", Percent),
            ("Colour", Show::Colour),
            ("", Show::ColourPart),
            ("", Show::ColourPart),
        ],
        EffectKind::Progress(_) => &[
            ("Along the top", Switch),
            ("Colour", Show::Colour),
            ("", Show::ColourPart),
            ("", Show::ColourPart),
        ],
        EffectKind::Wave(_) | EffectKind::Haze(_) | EffectKind::Drift(_) => {
            &[("Amount", Percent), ("Size", Percent), ("Speed", Percent)]
        }
        EffectKind::Frost(_) => &[("Amount", Percent), ("Grain", Percent), ("Shimmer", Percent)],
        EffectKind::Ripple(_) => &[
            ("Amount", Percent),
            ("Rings apart", Percent),
            ("Speed", Percent),
            ("Across", Percent),
            ("Down", Percent),
        ],
        EffectKind::Swirl(_) => &[
            ("Turn", Show::Signed),
            ("Radius", Percent),
            ("Across", Percent),
            ("Down", Percent),
        ],
        EffectKind::Bulge(_) => &[
            ("Bulge", Show::Signed),
            ("Radius", Percent),
            ("Across", Percent),
            ("Down", Percent),
        ],
        EffectKind::Echo(_) => &[
            ("Amount", Percent),
            ("Copies", Show::Steps(1.0, 1.0, 7.0)),
            ("Apart", Show::Seconds(1.0)),
            ("Trails", Switch),
        ],
        EffectKind::Strobe(_) => &[
            ("Darkness", Percent),
            ("Flashes a second", Show::Steps(1.0, 1.0, 14.0)),
        ],
        EffectKind::Timer(_) => &[
            ("Across", Percent),
            ("Down", Percent),
            ("Size", Percent),
            ("Count up", Switch),
            ("Colour", Show::Colour),
            ("", Show::ColourPart),
            ("", Show::ColourPart),
        ],
    }
}

/// The screens a key is offered first.
const SCREENS: [([u8; 3], &str); 2] = [([40, 180, 70], "Green screen"), ([30, 80, 200], "Blue screen")];

impl Show {
    fn shown(self, millionths: i32) -> f64 {
        let share = f64::from(millionths) / f64::from(ONE);
        match self {
            Show::Percent | Show::Switch | Show::Colour | Show::Screen | Show::ColourPart => share * 100.0,
            Show::Size(most) => 100.0 + (most - 100.0) * share,
            Show::Degrees => share * 360.0,
            Show::Ratio => 1.0 + 2.0 * share,
            Show::Signed => share * 200.0 - 100.0,
            Show::Steps(from, step, steps) => from + step * (share * steps).round(),
            Show::Seconds(most) => share * most,
        }
    }

    fn millionths(self, shown: f64) -> i32 {
        let share = match self {
            Show::Percent | Show::Switch | Show::Colour | Show::Screen | Show::ColourPart => shown / 100.0,
            Show::Size(most) => (shown - 100.0) / (most - 100.0),
            Show::Degrees => shown / 360.0,
            Show::Ratio => (shown - 1.0) / 2.0,
            Show::Signed => (shown + 100.0) / 200.0,
            Show::Steps(from, step, steps) => ((shown - from) / step).round() / steps,
            Show::Seconds(most) => shown / most,
        };
        (share * f64::from(ONE)).round().clamp(0.0, f64::from(ONE)) as i32
    }

    fn number(self, usual: i32) -> Number {
        let (range, per_point, suffix, decimals) = match self {
            Show::Size(most) => ((100.0, most), (most - 100.0) / 200.0, " %", 0),
            Show::Degrees => ((0.0, 360.0), 1.0, "°", 0),
            Show::Ratio => ((1.0, 3.0), 0.005, " : 1", 2),
            Show::Signed => ((-100.0, 100.0), 0.5, " %", 0),
            Show::Steps(from, step, steps) => ((from, from + step * steps), step / 20.0, "", 0),
            Show::Seconds(most) => ((0.0, most), most / 400.0, " s", 2),
            _ => ((0.0, 100.0), 0.5, " %", 0),
        };
        Number {
            range,
            per_point,
            decimals,
            suffix,
            usual: self.shown(usual),
        }
    }
}

/// The eases a keyframe can have, as the control offers them.
const EASES: [&str; Ease::ALL.len()] = Ease::labels(Ease::ALL);

/// The section for `at.clip`'s effects as `shown` (with a drag in progress).
pub fn section(ui: &mut egui::Ui, theme: &Theme, sequence: SequenceId, at: At<'_>, shown: &Effects) -> Asked {
    let clip = at.clip.id;
    let mut asked = Asked::default();
    let mut changed = shown.clone();
    let mut touched = Touched::default();
    let mut clicked: Option<Effects> = None;
    let mut add: Option<EffectKind> = None;
    let mut seek = None;
    let mut follow = None;
    let mut steady = None;
    let mut beats = None;
    let mut keep_recipe = false;
    let mut follow_mask = None;
    let clicks = inspector::section(ui, theme, "Effects", &summary(shown), !shown.is_empty(), |ui| {
        let count = shown.0.len();
        for i in 0..count {
            let effect = &shown.0[i];
            ui.horizontal(|ui| {
                let mut on = !effect.off;
                if ui
                    .checkbox(&mut on, egui::RichText::new(effect.kind.name()).strong())
                    .on_hover_text(if on {
                        "Switch it off (kept, with its settings)"
                    } else {
                        "Switch it on"
                    })
                    .changed()
                {
                    let mut next = shown.clone();
                    next.0[i].off = !on;
                    clicked = Some(next);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("✕").on_hover_text("Take it away").clicked() {
                        let mut next = shown.clone();
                        next.0.remove(i);
                        clicked = Some(next);
                    }
                    let later = ui.add_enabled(i + 1 < count, egui::Button::new("↓").small());
                    if later
                        .on_hover_text("Apply it later (after the one below)")
                        .clicked()
                    {
                        let mut next = shown.clone();
                        next.0.swap(i, i + 1);
                        clicked = Some(next);
                    }
                    let sooner = ui.add_enabled(i > 0, egui::Button::new("↑").small());
                    if sooner
                        .on_hover_text("Apply it sooner (before the one above)")
                        .clicked()
                    {
                        let mut next = shown.clone();
                        next.0.swap(i, i - 1);
                        clicked = Some(next);
                    }
                });
            });
            ui.add_enabled_ui(!effect.off, |ui| {
                // Each effect's rows apart: two effects may both have a
                // Softness.
                let row = ui
                    .push_id(("effect", effect.id.0), |ui| settings(ui, theme, at, effect))
                    .inner;
                match row {
                    Row::Clicked(next) => {
                        let mut all = shown.clone();
                        all.0[i] = next;
                        clicked = Some(all);
                    }
                    Row::Moved(next, t) => {
                        changed.0[i] = next;
                        touched = touched.and(t);
                    }
                    Row::Seek(to) => seek = Some(to),
                    Row::Follow(id) => follow = Some(id),
                    Row::Steady(id) => steady = Some(id),
                    Row::Beats(id) => beats = Some(id),
                    Row::FollowMask(id) => follow_mask = Some(id),
                    Row::Still => {}
                }
            });
            ui.add_space(4.0);
        }
        if count == 0 {
            inspector::note(
                ui,
                theme,
                "None yet. Effects change this clip's picture, in the order listed. Drag one from the media drawer's Effects, or:",
            );
        }
        ui.horizontal(|ui| {
            ui.menu_button("Add effect", |ui| {
                for kind in EffectKind::ALL {
                    if ui.button(kind.name()).clicked() {
                        add = Some(kind);
                        ui.close();
                    }
                }
            });
            if count > 0
                && ui
                    .button("Keep as a recipe")
                    .on_hover_text(
                        "Keep these effects together, to put on any picture in one step from the media drawer's Recipes",
                    )
                    .clicked()
            {
                keep_recipe = true;
            }
        });
    });
    let set = |effects: Effects| Command::SetEffects {
        sequence,
        clip,
        effects: Box::new(effects),
    };
    asked.seek = seek;
    asked.follow = follow;
    asked.steady = steady;
    asked.beats = beats;
    asked.keep_recipe = keep_recipe;
    asked.follow_mask = follow_mask;
    if clicks.reset {
        asked.commands.push(set(Effects::default()));
    } else if let Some(next) = clicked {
        asked.commands.push(set(next));
    } else if let Some(kind) = add {
        asked.commands.push(Command::AddEffect { sequence, clip, kind });
    } else if touched.changed || touched.busy {
        asked.dragging = Some(changed);
        asked.busy = touched.busy;
    }
    asked
}

/// What happened in one effect's settings.
enum Row {
    Still,
    /// A setting is being dragged (or typed): the effect as it leaves it.
    Moved(project::Effect, Touched),
    /// A keyframe was added, removed or eased, or the whole picture ticked:
    /// one step at once.
    Clicked(project::Effect),
    /// An arrow beside a keyframe: the playhead goes there.
    Seek(Time),
    /// "Follow it from here": this effect's box is to follow what it covers.
    Follow(project::EffectId),
    /// "Analyse the clip": this Stabilise effect's correction is to be found.
    Steady(project::EffectId),
    /// "Find the beats": this Beat pulse's beats are to be found.
    Beats(project::EffectId),
    /// "Follow it from here" under a mask: its middle is to follow what it
    /// covers.
    FollowMask(project::EffectId),
}

/// The settings of one effect at the playhead, each with its keyframe
/// control. A change to a setting that has keyframes is a keyframe at the
/// playhead; one without changes it for the whole clip.
fn settings(ui: &mut egui::Ui, theme: &Theme, at: At<'_>, effect: &project::Effect) -> Row {
    let clip = at.clip;
    let source = clip.source_at(at.playhead);
    let near = clip.frame_in_file(at.playhead, at.rate);
    let here = at.rate.frame_at(at.playhead);
    let on_clip = clip.start <= at.playhead && at.playhead < clip.start + clip.duration;
    let now = effect.kind_at(source).numbers();
    let usual = EffectKind::ALL
        .iter()
        .find(|k| k.name() == effect.kind.name())
        .map_or_else(|| effect.kind.numbers(), EffectKind::numbers);
    let mut next = effect.clone();
    let mut touched = Touched::default();
    let mut result = Row::Still;
    // A box: the whole picture, or its four settings.
    let spot = effect.kind.spot_numbers();
    let whole = spot.clone().is_some_and(|range| {
        let whole = Spot::WHOLE;
        now[range] == [whole.left, whole.top, whole.width, whole.height]
    });
    if matches!(effect.kind, EffectKind::Pulse(_)) {
        let found = !next.keys.of(project::effects::Pulse::BEAT).is_empty();
        if ui
            .button(if found {
                "Find the beats again"
            } else {
                "Find the beats"
            })
            .on_hover_text("Listens to the music under the clip and sets its Beat keyframes on every beat")
            .clicked()
        {
            return Row::Beats(effect.id);
        }
        if !found {
            ui.label(
                egui::RichText::new("No beats yet: it pulses where its Beat keyframes say.")
                    .color(theme.muted)
                    .size(12.0),
            );
        }
    }
    if matches!(effect.kind, EffectKind::Stabilise(_)) && clip.is_file() {
        let analysed = !next.keys.of(project::effects::Stabilise::MIDDLE).is_empty();
        let label = if analysed {
            "Analyse again"
        } else {
            "Analyse the clip"
        };
        if ui
            .button(label)
            .on_hover_text(
                "Finds how the camera moves over the whole clip and sets the view to follow it smoothed out",
            )
            .clicked()
        {
            return Row::Steady(effect.id);
        }
        if !analysed {
            ui.label(
                egui::RichText::new("Not analysed yet: it only zooms in until then.")
                    .color(theme.muted)
                    .size(12.0),
            );
        }
    }
    for (index, (label, show)) in knobs(&effect.kind).iter().enumerate() {
        if let Some(range) = spot.clone()
            && index == range.start
        {
            let mut ticked = whole;
            let box_tip = "Untick to apply it to a box only: to hide a name or the chat";
            if ui
                .checkbox(&mut ticked, "Whole picture")
                .on_hover_text(box_tip)
                .changed()
            {
                let corner = if ticked { Spot::WHOLE } else { Spot::MIDDLE };
                let mut numbers = next.kind.numbers();
                numbers[range.clone()].copy_from_slice(&[
                    corner.left,
                    corner.top,
                    corner.width,
                    corner.height,
                ]);
                next.kind = next.kind.with_numbers(&numbers);
                next.keys.clear(range.clone());
                return Row::Clicked(next);
            }
            if !whole
                && clip.is_file()
                && on_clip
                && ui
                    .button("Follow it from here")
                    .on_hover_text(
                        "Moves the box with what it covers, from the playhead to the clip's end: Left and Top keyframes",
                    )
                    .clicked()
            {
                return Row::Follow(effect.id);
            }
        }
        if whole && spot.as_ref().is_some_and(|r| r.contains(&index)) {
            continue;
        }
        // A tick or a colour: changed at once, for the whole clip.
        match show {
            Show::ColourPart => continue,
            Show::Switch => {
                let mut on = now[index] >= ONE / 2;
                if ui.checkbox(&mut on, *label).changed() {
                    let mut numbers = next.kind.numbers();
                    numbers[index] = if on { ONE } else { 0 };
                    next.kind = next.kind.with_numbers(&numbers);
                    next.keys.clear(index..index + 1);
                    return Row::Clicked(next);
                }
                continue;
            }
            Show::Colour | Show::Screen => {
                let paint = Paint {
                    red: now[index],
                    green: now.get(index + 1).copied().unwrap_or(0),
                    blue: now.get(index + 2).copied().unwrap_or(0),
                };
                let mut rgb = paint.rgb();
                let swatches: &[([u8; 3], &str)] = match show {
                    Show::Screen => &SCREENS,
                    _ => &super::title::SWATCHES,
                };
                if super::title::colour_row(ui, theme, label, swatches, &mut rgb) {
                    let chosen = Paint::from_rgb(rgb);
                    let mut numbers = next.kind.numbers();
                    for (at, value) in (index..).zip([chosen.red, chosen.green, chosen.blue]) {
                        if let Some(number) = numbers.get_mut(at) {
                            *number = value;
                        }
                    }
                    next.kind = next.kind.with_numbers(&numbers);
                    next.keys.clear(index..index + 3);
                    return Row::Clicked(next);
                }
                continue;
            }
            _ => {}
        }
        let keys = next.keys.of(index);
        let frames: Vec<i64> = keys
            .iter()
            .map(|k| at.rate.frame_at(clip.timeline_at(k.at)))
            .collect();
        let key_here = keys.iter().find(|k| near.0 <= k.at && k.at < near.1);
        let state = match (keys.is_empty(), key_here.is_some()) {
            (true, _) => KeyState::Still,
            (false, true) => KeyState::At,
            (false, false) => KeyState::Between,
        };
        let before = frames.iter().rev().find(|f| **f < here).copied();
        let after = frames.iter().find(|f| **f > here).copied();
        let control = Keys {
            state,
            before: before.is_some(),
            after: after.is_some(),
            can: on_clip,
            eases: &EASES,
            ease: key_here.and_then(|k| Ease::ALL.iter().position(|e| *e == k.ease)),
        };
        let mut value = show.shown(now[index]);
        let keyed =
            inspector::keyed_slider(ui, theme, label, &mut value, show.number(usual[index]), &control);
        if keyed.touched.changed {
            let value = show.millionths(value);
            if keys.is_empty() {
                let mut numbers = next.kind.numbers();
                numbers[index] = value;
                next.kind = next.kind.with_numbers(&numbers);
            } else if on_clip {
                next.keys.set(index, source, near, value);
            }
        }
        touched = touched.and(keyed.touched);
        let clicks = keyed.clicks;
        if clicks.toggle && on_clip {
            let mut keyed = effect.clone();
            match state {
                KeyState::At => keyed.keys.remove(index, near),
                _ => keyed.keys.set(index, source, near, now[index]),
            }
            result = Row::Clicked(keyed);
        } else if let Some(ease) = clicks.ease.and_then(|i| Ease::ALL.get(i)) {
            let mut eased = effect.clone();
            eased.keys.set_ease(index, near, *ease);
            result = Row::Clicked(eased);
        } else if let Some(frame) = match (clicks.previous, clicks.next) {
            (true, _) => before,
            (_, true) => after,
            _ => None,
        } {
            result = Row::Seek(at.rate.frame_start(frame));
        }
    }
    if let Row::Still = result
        && project::Effect::can_be_masked(&effect.kind)
    {
        result = mask_settings(ui, theme, at, effect, &mut next, &mut touched);
    }
    match result {
        Row::Still if touched.changed || touched.busy => Row::Moved(next, touched),
        other => other,
    }
}

/// One of a mask's sizes, to change.
type MaskField = fn(&mut project::Mask) -> &mut i32;

/// An effect's mask: none, an ellipse or a rectangle; then its middle
/// (with keyframes, as a setting's), size and feather, whether it is the
/// outside that changes, and following what it covers. Changes `next`
/// and `touched` while a value is dragged; a click is a [`Row`] at once.
fn mask_settings(
    ui: &mut egui::Ui,
    theme: &Theme,
    at: At<'_>,
    effect: &project::Effect,
    next: &mut project::Effect,
    touched: &mut Touched,
) -> Row {
    use project::{Effect, Mask, MaskShape};
    let clip = at.clip;
    let source = clip.source_at(at.playhead);
    let near = clip.frame_in_file(at.playhead, at.rate);
    let here = at.rate.frame_at(at.playhead);
    let on_clip = clip.start <= at.playhead && at.playhead < clip.start + clip.duration;
    let mut row = Row::Still;
    ui.horizontal_wrapped(|ui| {
        inspector::label_cell(ui, theme, "Mask", 86.0);
        ui.spacing_mut().item_spacing.x = 4.0;
        let shapes = [
            (None, "None", "Everywhere on the picture"),
            (Some(MaskShape::Ellipse), "Ellipse", "Only inside an ellipse"),
            (Some(MaskShape::Rectangle), "Rectangle", "Only inside a rectangle"),
        ];
        for (shape, name, tip) in shapes {
            let current = effect.mask.map(|m| m.shape);
            if ui
                .selectable_label(current == shape, name)
                .on_hover_text(tip)
                .clicked()
                && current != shape
            {
                let mut masked = effect.clone();
                masked.mask = shape.map(|shape| Mask {
                    shape,
                    ..effect.mask.unwrap_or(Mask::MIDDLE)
                });
                if shape.is_none() {
                    masked.keys.clear(Effect::MASK_X..Effect::MASK_Y + 1);
                }
                row = Row::Clicked(masked);
            }
        }
    });
    let (Some(mask), Row::Still) = (effect.mask_at(source), &row) else {
        return row;
    };
    let percent = Show::Percent;
    for (index, label) in [(Effect::MASK_X, "Mask across"), (Effect::MASK_Y, "Mask down")] {
        let now = if index == Effect::MASK_X { mask.x } else { mask.y };
        let keys = next.keys.of(index);
        let frames: Vec<i64> = keys
            .iter()
            .map(|k| at.rate.frame_at(clip.timeline_at(k.at)))
            .collect();
        let key_here = keys.iter().find(|k| near.0 <= k.at && k.at < near.1);
        let state = match (keys.is_empty(), key_here.is_some()) {
            (true, _) => KeyState::Still,
            (false, true) => KeyState::At,
            (false, false) => KeyState::Between,
        };
        let before = frames.iter().rev().find(|f| **f < here).copied();
        let after = frames.iter().find(|f| **f > here).copied();
        let control = Keys {
            state,
            before: before.is_some(),
            after: after.is_some(),
            can: on_clip,
            eases: &EASES,
            ease: key_here.and_then(|k| Ease::ALL.iter().position(|e| *e == k.ease)),
        };
        let mut value = percent.shown(now);
        let keyed = inspector::keyed_slider(ui, theme, label, &mut value, percent.number(ONE / 2), &control);
        if keyed.touched.changed {
            let value = percent.millionths(value);
            if keys.is_empty() {
                if let Some(m) = next.mask.as_mut() {
                    match index == Effect::MASK_X {
                        true => m.x = value,
                        false => m.y = value,
                    }
                }
            } else if on_clip {
                next.keys.set(index, source, near, value);
            }
        }
        *touched = touched.and(keyed.touched);
        let clicks = keyed.clicks;
        if clicks.toggle && on_clip {
            let mut keyed = effect.clone();
            match state {
                KeyState::At => keyed.keys.remove(index, near),
                _ => keyed.keys.set(index, source, near, now),
            }
            return Row::Clicked(keyed);
        } else if let Some(ease) = clicks.ease.and_then(|i| Ease::ALL.get(i)) {
            let mut eased = effect.clone();
            eased.keys.set_ease(index, near, *ease);
            return Row::Clicked(eased);
        } else if let Some(frame) = match (clicks.previous, clicks.next) {
            (true, _) => before,
            (_, true) => after,
            _ => None,
        } {
            return Row::Seek(at.rate.frame_start(frame));
        }
    }
    let sizes: [(&str, MaskField); 3] = [
        ("Mask width", |m| &mut m.width),
        ("Mask height", |m| &mut m.height),
        ("Feather", |m| &mut m.feather),
    ];
    for (label, field) in sizes {
        let mut kept = mask;
        let mut value = percent.shown(*field(&mut kept));
        let moved = inspector::slider(ui, theme, label, &mut value, percent.number(ONE / 2));
        if moved.changed
            && let Some(m) = next.mask.as_mut()
        {
            *field(m) = percent.millionths(value);
        }
        *touched = touched.and(moved);
    }
    let mut outside = mask.invert;
    if ui
        .checkbox(&mut outside, "Outside it")
        .on_hover_text("The effect changes the picture outside the shape instead")
        .changed()
    {
        let mut flipped = effect.clone();
        if let Some(m) = flipped.mask.as_mut() {
            m.invert = outside;
        }
        return Row::Clicked(flipped);
    }
    if clip.is_file()
        && on_clip
        && ui
            .button("Follow it from here")
            .on_hover_text("Moves the mask with what it covers, from the playhead to the clip's end: keyframes on its middle")
            .clicked()
    {
        return Row::FollowMask(effect.id);
    }
    Row::Still
}

/// The section's line while folded: the effects that are on, in order.
pub fn summary(effects: &Effects) -> String {
    let on: Vec<&str> = effects.applied().map(|e| e.kind.name()).collect();
    match (on.is_empty(), effects.is_empty()) {
        (_, true) => "None".to_owned(),
        (true, false) => "All switched off".to_owned(),
        (false, _) => on.join(", "),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_setting_has_a_row_and_comes_back_as_it_went() {
        for kind in EffectKind::ALL {
            let numbers = kind.numbers();
            assert_eq!(knobs(&kind).len(), numbers.len(), "{}", kind.name());
            for ((_, show), value) in knobs(&kind).iter().zip(numbers) {
                let back = show.millionths(show.shown(value));
                assert!(
                    (back - value).abs() <= 1,
                    "{}: {value} came back as {back}",
                    kind.name()
                );
            }
        }
        assert_eq!(Show::Size(300.0).shown(ONE), 300.0);
        assert_eq!(Show::Percent.millionths(150.0), ONE, "kept in range");
        assert_eq!(Show::Signed.shown(ONE / 2), 0.0);
        let wedges = Show::Steps(2.0, 2.0, 7.0);
        assert_eq!(wedges.shown(wedges.millionths(7.3)), 8.0, "whole steps only");
    }

    #[test]
    fn the_summary_names_what_is_on() {
        assert_eq!(summary(&Effects::default()), "None");
        let (mut effects, _) = Effects::default().with_added(EffectKind::ALL[0]);
        assert_eq!(summary(&effects), "Vignette");
        effects.0[0].off = true;
        assert_eq!(summary(&effects), "All switched off");
    }
}
