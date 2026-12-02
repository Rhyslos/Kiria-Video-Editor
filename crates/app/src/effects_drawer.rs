//! The media drawer's Effects side: every picture effect in groups, a find
//! box, and the ones used last on top. A row is dragged onto a clip on the
//! timeline (`ui_kit::DraggedEffect`), double-clicked (or its + clicked) to
//! go onto the selected clip, and previewed on the selected clip while the
//! pointer rests on it, with no undo step until it is added. Transitions
//! are in a group of their own: dragged onto a cut
//! (`ui_kit::DraggedTransition`), or double-clicked to go into the
//! selected clip from the one before it. Webcam frames (`frames`) put a
//! few effects on at once, dragged as effects are (numbered from
//! [`FRAMES_FROM`]).

pub mod frames;
mod thumbs;

use frames::Frame;

use std::collections::HashSet;

use project::recipes::{Recipe, Recipes};
use project::{EffectKind, TitleStyle, TransitionKind};
use ui_kit::{DraggedEffect, DraggedTitle, DraggedTransition, Theme};

/// What a title layout is for, in a line.
fn title_line(style: TitleStyle) -> &'static str {
    match style {
        TitleStyle::LowerThird => "A name low on the left, on a dark band",
        TitleStyle::LowerBar => "A name on a dark band with a coloured bar beside it",
        TitleStyle::LowerLine => "A name underlined in colour, no band",
        TitleStyle::LowerRight => "A name low on the right, on a dark band",
        TitleStyle::Banner => "A band across the bottom with a coloured stripe, as on the news",
        TitleStyle::Centred => "Big words in the middle of the picture",
        TitleStyle::EndCard => "Words on a dark card filling the picture",
    }
}

/// What a transition does, in a line.
fn transition_line(kind: TransitionKind) -> &'static str {
    match kind {
        TransitionKind::Dissolve => "The next shot fades in over the last",
        TransitionKind::DipToBlack => "Out to black, then in from it",
        TransitionKind::Wipe => "The next shot is uncovered from the left",
        TransitionKind::Push => "The next shot slides in and pushes the last out",
        TransitionKind::Zoom => "The last grows and fades as the next settles in",
        TransitionKind::Slide => "The next shot slides in over the last",
        TransitionKind::Spin => "The last spins away, the next spins in",
        TransitionKind::WhipPan => "A fast smeared push, as a camera whipped round",
        TransitionKind::LumaFade => "The next shot comes in brightest parts first",
        TransitionKind::Glitch => "Both shots break up in glitches across the cut",
        TransitionKind::DipToWhite => "Out to white, then in from it: a flash between shots",
        TransitionKind::BlurDissolve => "The last blurs away as the next comes in out of a blur",
        TransitionKind::Iris => "A circle grows from the middle, uncovering the next shot",
        TransitionKind::ClockWipe => "A hand sweeps round from the top, as a clock's",
        TransitionKind::Blinds => "The next shot opens in strips, as blinds",
        TransitionKind::BarnDoors => "The next shot opens from the middle out, as doors",
        TransitionKind::Star => "A star grows from the middle, uncovering the next shot",
        TransitionKind::Heart => "A heart grows from the middle, uncovering the next shot",
        TransitionKind::Diamond => "A diamond grows from the middle, uncovering the next shot",
        TransitionKind::ZoomBlur => "Rushes into the shot, blurred, and out into the next",
        TransitionKind::PixelateThrough => "Breaks into blocks and builds the next shot from them",
        TransitionKind::FilmBurn => "The film burns away in orange and white light",
        TransitionKind::LightLeak => "A warm light leaks over the cut as the next fades in",
        TransitionKind::Ink => "A spreading ink blot uncovers the next shot",
        TransitionKind::CubeSpin => "The shots are faces of a cube turning to the left",
        TransitionKind::Flip => "Flips over like a card, the next shot on its back",
        TransitionKind::PageTurn => "Turns away like a page, the next shot under it",
        TransitionKind::Stretch => "Stretches out sideways as the next squeezes in",
        TransitionKind::SpinZoom => "Spins and zooms away, the next spins and zooms in",
        TransitionKind::Crossfade => "One sound out as the next comes in, as loud throughout",
        TransitionKind::CrossfadeStraight => "Straight out and in: for two takes of the same sound",
        TransitionKind::CrossfadeSmooth => "Out and in gently at both ends",
        TransitionKind::DipToSilence => "Out to silence by the cut, then in from it",
        TransitionKind::TapeStop => "The last slows to a halt as a stopped tape, the next comes in",
        TransitionKind::Muffle => "The last goes muffled as it fades, the next clears as it comes in",
    }
}

/// One row of the drawer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Item {
    Effect(EffectKind),
    Transition(TransitionKind),
    Title(TitleStyle),
    Frame(Frame),
    /// A recipe, by its place among the app's and the person's
    /// ([`EffectsDrawer::recipes_offered`]).
    Recipe(u32),
}

impl Item {
    fn name(self) -> &'static str {
        match self {
            Item::Effect(kind) => kind.name(),
            Item::Transition(kind) => kind.name(),
            Item::Title(style) => style.name(),
            Item::Frame(frame) => frame.name(),
            Item::Recipe(_) => "Recipe",
        }
    }

    fn line(self) -> &'static str {
        match self {
            Item::Effect(kind) => about(&kind).1,
            Item::Transition(kind) => transition_line(kind),
            Item::Title(style) => title_line(style),
            Item::Frame(frame) => frame.line(),
            Item::Recipe(_) => "Effects that go together",
        }
    }
}

/// How many effects "Recently used" keeps.
pub const RECENT: usize = 5;

/// The groups, in the order shown.
const GROUPS: [&str; 10] = [
    "Gaming",
    "Overlays",
    "Motion",
    "Distort",
    "Frame",
    "Keying",
    "Colour",
    "Light and action",
    "Blur and censor",
    "Stylise",
];

/// Which group an effect is in, and a line on what it does.
fn about(kind: &EffectKind) -> (&'static str, &'static str) {
    match kind {
        EffectKind::Zoom(_) => ("Motion", "Moves in on a point over the clip"),
        EffectKind::Shake(_) => ("Motion", "A smooth camera shake"),
        EffectKind::Pan(_) => ("Motion", "Slides across the picture over the clip"),
        EffectKind::Stabilise(_) => ("Motion", "Steadies a shaky camera, after analysing the clip"),
        EffectKind::Motion(_) => (
            "Motion",
            "Smears the picture the way it moves, as a camera's shutter",
        ),
        EffectKind::Blur(_) => ("Blur and censor", "Softens the picture, or a box in it"),
        EffectKind::Pixelate(_) => ("Blur and censor", "Big blocks over the picture, or a box in it"),
        EffectKind::Vignette(_) => ("Stylise", "Darker towards the edges"),
        EffectKind::Grain(_) => ("Stylise", "Film grain that moves every frame"),
        EffectKind::Sharpen(_) => ("Stylise", "Crisper detail"),
        EffectKind::Glow(_) => ("Stylise", "Bright parts spill a soft light"),
        EffectKind::Mirror(_) => ("Frame", "Flips the picture, left for right or upside down"),
        EffectKind::Corners(_) => ("Frame", "Rounds the corners off, or makes a circle for a facecam"),
        EffectKind::Outline(_) => ("Frame", "A coloured line round its edge, as a facecam border"),
        EffectKind::Shadow(_) => ("Frame", "A soft shadow behind it, lifting it off what is below"),
        EffectKind::Letterbox(_) => ("Frame", "Black bars for a wider shape, as in the cinema"),
        EffectKind::Key(_) => ("Keying", "Takes a green or blue screen away, and its spill"),
        EffectKind::Mono(_) => ("Colour", "Grey, as in a black and white film"),
        EffectKind::Sepia(_) => ("Colour", "Warm brown, as an old photograph"),
        EffectKind::Duotone(_) => ("Colour", "Its brightness in two colours of your choice"),
        EffectKind::Invert(_) => ("Colour", "The negative: dark for light, colours turned round"),
        EffectKind::Split(_) => (
            "Stylise",
            "Red and blue drawn apart: an RGB split, as a cheap lens",
        ),
        EffectKind::Glitch(_) => ("Stylise", "Bands torn sideways, colours apart: a broken signal"),
        EffectKind::Lens(_) => ("Stylise", "Bent as through a lens: a fisheye, or pinched in"),
        EffectKind::Tile(_) => ("Stylise", "The picture repeated in a grid"),
        EffectKind::Kaleidoscope(_) => ("Stylise", "Mirrored round its middle in wedges"),
        EffectKind::Posterise(_) => ("Stylise", "Few shades in flat bands, as a printed poster"),
        EffectKind::Halftone(_) => ("Stylise", "Dots of colour on black, as printed in a comic"),
        EffectKind::Scanlines(_) => ("Stylise", "Dark lines across it, as an old CRT screen"),
        EffectKind::Leak(_) => (
            "Light and action",
            "Warm light drifting in from the edges, as on film",
        ),
        EffectKind::Flare(_) => (
            "Light and action",
            "A bright light with a streak and rings: the sun in the lens",
        ),
        EffectKind::Speed(_) => (
            "Light and action",
            "White streaks rushing in, as in an anime fight",
        ),
        EffectKind::Impact(_) => ("Light and action", "Stark black and white for the frame of a hit"),
        EffectKind::Flash(_) => ("Gaming", "A flash of colour as a hit lands, fading out"),
        EffectKind::Rewind(_) => ("Gaming", "A tape rewinding: jittering lines, noise, and ◀◀"),
        EffectKind::Backdrop(_) => (
            "Gaming",
            "Fills a tall frame round a wide picture with a blurred copy of it",
        ),
        EffectKind::Pulse(_) => ("Gaming", "Punches in and flashes on every beat of the music"),
        EffectKind::OldFilm(_) => ("Stylise", "An old film: faded, flickering, scratched and dusty"),
        EffectKind::Tape(_) => (
            "Stylise",
            "A video tape: colour smeared sideways, soft and wobbly",
        ),
        EffectKind::Crt(_) => ("Stylise", "An old TV: bulging glass, scanlines and a colour grid"),
        EffectKind::Cartoon(_) => (
            "Stylise",
            "Flat bands of colour with dark ink lines, as a cartoon",
        ),
        EffectKind::Neon(_) => ("Stylise", "Its edges glowing in their own colours on black"),
        EffectKind::Thermal(_) => ("Colour", "As a heat camera: cold blue to hot white"),
        EffectKind::Night(_) => (
            "Colour",
            "Night vision: bright green, grainy, dark round the edge",
        ),
        EffectKind::Gradient(_) => ("Colour", "Its brightness in three colours of your choice"),
        EffectKind::Pop(_) => ("Colour", "Grey but for one colour, which stays"),
        EffectKind::Snow(_) => ("Overlays", "Snow drifting down, swaying"),
        EffectKind::Rain(_) => ("Overlays", "Rain streaking down"),
        EffectKind::Confetti(_) => ("Overlays", "Coloured confetti tumbling down"),
        EffectKind::Sparks(_) => ("Overlays", "Bright sparks flying up"),
        EffectKind::Embers(_) => ("Overlays", "Glowing embers rising slowly"),
        EffectKind::Dust(_) => ("Overlays", "Fine dust floating in the air"),
        EffectKind::Dirt(_) => ("Overlays", "Smudges on the lens, lit by the picture's light"),
        EffectKind::Rays(_) => ("Overlays", "Rays of light streaming from a bright point"),
        EffectKind::Ring(_) => ("Overlays", "A ring drawn on round something to look at"),
        EffectKind::Frame(_) => ("Overlays", "A box drawn on round something to look at"),
        EffectKind::Arrow(_) => ("Overlays", "An arrow drawn on, pointing at something"),
        EffectKind::Progress(_) => ("Overlays", "A bar along the bottom filling up over the clip"),
        EffectKind::Wave(_) => ("Distort", "Rippling in waves, as seen through water"),
        EffectKind::Ripple(_) => ("Distort", "Rings spreading out from a point, as on a pond"),
        EffectKind::Swirl(_) => ("Distort", "Twisted round a point, as down a plughole"),
        EffectKind::Bulge(_) => ("Distort", "Swollen out from a point, or pinched in"),
        EffectKind::Haze(_) => ("Distort", "Shimmering, as over hot ground"),
        EffectKind::Frost(_) => ("Distort", "Seen through frosted glass"),
        EffectKind::Drift(_) => ("Distort", "Slowly drifting and bending, as in a dream"),
        EffectKind::Strobe(_) => ("Distort", "Flashing dark and back, as under a strobe light"),
        EffectKind::Echo(_) => (
            "Distort",
            "Fading copies of a moment ago, or trails of light behind what moves",
        ),
        EffectKind::Timer(_) => (
            "Overlays",
            "A digital clock counting down to the clip's end, or up",
        ),
        EffectKind::Smear(_) => ("Blur and censor", "Smeared one way, as something moving fast"),
        EffectKind::Radial(_) => ("Blur and censor", "Smeared towards a point, as zooming in fast"),
    }
}

/// What was asked for on the Effects side.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Asked {
    /// Put this effect on the selected picture.
    Add(EffectKind),
    /// Put this transition into the selected picture.
    AddTransition(TransitionKind),
    /// Add a title of this layout at the playhead.
    AddTitle(TitleStyle),
    /// Put this webcam frame's effects on the selected picture.
    AddFrame(Frame),
    /// Put the recipe offered at this place on the selected picture.
    AddRecipe(u32),
    /// Show them as tiles (true) or rows: a setting.
    Tiles(bool),
}

/// The Effects side's own state.
#[derive(Debug, Default)]
pub struct EffectsDrawer {
    /// Words to find effects by.
    pub find: String,
    /// The effect the pointer rests on, previewed on the selected picture.
    pub previewing: Option<EffectKind>,
    /// The webcam frame the pointer rests on, previewed the same way.
    pub previewing_frame: Option<Frame>,
    /// The recipe the pointer rests on, by its place, previewed the same
    /// way.
    pub previewing_recipe: Option<u32>,
    /// The person's own recipes (`project::recipes`), read at start.
    pub recipes: Recipes,
    /// Whether they changed since they were last handed out to be saved.
    recipes_changed: bool,
    /// Their file could not be read: it is left as it is, never written.
    recipes_kept_as_they_are: bool,
    /// A recipe being named: the dialog, and the effects it keeps with the
    /// moment of the clip's file their settings are read at.
    naming: Option<(ui_kit::dialog::NameAsk, project::Effects, project::Time)>,
    /// Shown as a grid of tiles rather than rows (a setting, set by the page).
    pub tiles: bool,
    /// The groups folded away, by title, for the session.
    folded: HashSet<String>,
}

/// Where webcam frames start among the numbers an effect's drag carries:
/// a frame is dragged as `DraggedEffect(FRAMES_FROM + its place)`.
pub const FRAMES_FROM: u32 = 10_000;

/// Where recipes start among the numbers an effect's drag carries.
pub const RECIPES_FROM: u32 = 20_000;

/// What a dragged effect's number stands for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Dropped {
    Effect(EffectKind),
    Frame(Frame),
    Recipe(Recipe),
}

/// An effect, a webcam frame or one of `recipes` (those offered) by the
/// number its drag carries.
pub fn dropped(index: u32, recipes: &[Recipe]) -> Option<Dropped> {
    if let Some(recipe) = index.checked_sub(RECIPES_FROM) {
        return recipes.get(recipe as usize).cloned().map(Dropped::Recipe);
    }
    match index.checked_sub(FRAMES_FROM) {
        Some(frame) => frames::by_index(frame).map(Dropped::Frame),
        None => by_index(index).map(Dropped::Effect),
    }
}

/// What a recipe puts on, in a line.
fn recipe_line(recipe: &Recipe) -> String {
    let names: Vec<&str> = recipe.effects.iter().map(EffectKind::name).collect();
    names.join(", ")
}

/// Whether a recipe matches the words of `find`.
fn recipe_matches(recipe: &Recipe, find: &str) -> bool {
    let text = format!("{} recipes {}", recipe.name, recipe_line(recipe)).to_lowercase();
    find.split_whitespace()
        .all(|word| text.contains(&word.to_lowercase()))
}

/// The command that puts `recipe`'s effects on `clip` after its own, one
/// undo step.
pub fn recipe_command(
    sequence: project::SequenceId,
    clip: project::ClipId,
    recipe: &Recipe,
) -> project::Command {
    project::Command::Steps(
        recipe
            .effects
            .iter()
            .map(|kind| project::Command::AddEffect {
                sequence,
                clip,
                kind: *kind,
            })
            .collect(),
    )
}

impl EffectsDrawer {
    /// The recipes offered: the app's, then the person's.
    pub fn recipes_offered(&self) -> Vec<Recipe> {
        let mut all = project::recipes::built_in();
        all.extend(self.recipes.recipes.iter().cloned());
        all
    }

    /// Reads the person's recipes from the app's data folder; a file that
    /// can't be read is told and left alone.
    pub fn load_recipes(&mut self, data_dir: &std::path::Path) -> Option<diag::AppError> {
        match Recipes::load(data_dir) {
            Ok(recipes) => {
                self.recipes = recipes;
                None
            }
            Err(err) => {
                self.recipes_kept_as_they_are = true;
                Some(err)
            }
        }
    }

    /// The person's recipes, when they changed since this was last asked:
    /// to be written to the app's data folder on a worker.
    pub fn recipes_to_save(&mut self) -> Option<Recipes> {
        let changed = std::mem::take(&mut self.recipes_changed);
        (changed && !self.recipes_kept_as_they_are).then(|| self.recipes.clone())
    }

    /// Asks for a name to keep `effects` (their settings at `at`, a moment
    /// of the clip's file) as a recipe under.
    pub fn ask_recipe_name(&mut self, effects: project::Effects, at: project::Time) {
        let ask = ui_kit::dialog::NameAsk::new("Keep as a recipe", String::new())
            .note("Offered in every project, in the media drawer's Recipes")
            .button("Keep");
        self.naming = Some((ask, effects, at));
    }

    /// The naming dialog, while one is open; a name given keeps the
    /// recipe. Says why not when it can't be kept.
    pub fn recipe_dialog(&mut self, ctx: &egui::Context, theme: &Theme) -> Option<diag::AppError> {
        let (ask, _, _) = self.naming.as_mut()?;
        let answer = ui_kit::dialog::name_dialog(ctx, theme, "recipe-name", ask)?;
        let (_, effects, at) = self.naming.take()?;
        let ui_kit::dialog::NameAnswer::Given(name) = answer else {
            return None;
        };
        match self.recipes.add(&name, &effects, at) {
            Ok(()) => {
                self.recipes_changed = true;
                None
            }
            Err(err) => Some(err),
        }
    }
}

/// Whether a webcam frame matches the words of `find`.
fn frame_matches(frame: Frame, find: &str) -> bool {
    let text = format!("{} webcam facecam frames border {}", frame.name(), frame.line()).to_lowercase();
    find.split_whitespace()
        .all(|word| text.contains(&word.to_lowercase()))
}

/// An effect by its place in [`EffectKind::ALL`], as a drag carries it.
pub fn by_index(index: u32) -> Option<EffectKind> {
    EffectKind::ALL.get(index as usize).copied()
}

/// An effect by its name, as "Recently used" keeps it.
pub fn by_name(name: &str) -> Option<EffectKind> {
    EffectKind::ALL.into_iter().find(|kind| kind.name() == name)
}

/// `recent` with `kind` put first, at most [`RECENT`] long, each once.
pub fn used(recent: &[String], kind: &EffectKind) -> Vec<String> {
    let name = kind.name().to_owned();
    std::iter::once(name.clone())
        .chain(recent.iter().filter(|n| **n != name).cloned())
        .take(RECENT)
        .collect()
}

/// A transition by its place in [`TransitionKind::every`], as a drag
/// carries it.
pub fn transition_by_index(index: u32) -> Option<TransitionKind> {
    TransitionKind::every().nth(index as usize)
}

/// A title layout by its place in [`TitleStyle::ALL`], as a drag carries it.
pub fn title_by_index(index: u32) -> Option<TitleStyle> {
    TitleStyle::ALL.get(index as usize).copied()
}

/// Whether a title layout matches the words of `find`.
fn title_matches(style: TitleStyle, find: &str) -> bool {
    let text = format!("{} titles text words {}", style.name(), title_line(style)).to_lowercase();
    find.split_whitespace()
        .all(|word| text.contains(&word.to_lowercase()))
}

/// Whether a transition matches the words of `find` (its name, its
/// group's or its line).
fn transition_matches(kind: TransitionKind, find: &str) -> bool {
    let group = if kind.is_sound() {
        "sound audio crossfades transitions"
    } else {
        "transitions"
    };
    let text = format!("{} {group} {}", kind.name(), transition_line(kind)).to_lowercase();
    find.split_whitespace()
        .all(|word| text.contains(&word.to_lowercase()))
}

/// Whether `kind` matches the words of `find` (its name, group or line).
fn matches(kind: &EffectKind, find: &str) -> bool {
    let (group, line) = about(kind);
    let text = format!("{} {group} {line}", kind.name()).to_lowercase();
    find.split_whitespace()
        .all(|word| text.contains(&word.to_lowercase()))
}

impl EffectsDrawer {
    /// Draws the Effects side. `selected` says whether a picture is
    /// selected (the + buttons and double-clicks need one); `recent` is
    /// the effects used last, by name.
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        theme: &Theme,
        selected: bool,
        recent: &[String],
    ) -> Option<Asked> {
        self.previewing = None;
        self.previewing_frame = None;
        self.previewing_recipe = None;
        let mut asked = None;
        ui.horizontal(|ui| {
            for (tiles, label, tip) in [
                (false, "☰", "Show them as rows"),
                (true, "▦", "Show them as tiles"),
            ] {
                if ui
                    .selectable_label(self.tiles == tiles, label)
                    .on_hover_text(tip)
                    .clicked()
                    && self.tiles != tiles
                {
                    asked = Some(Asked::Tiles(tiles));
                }
            }
            ui.add(
                egui::TextEdit::singleline(&mut self.find)
                    .hint_text("Find an effect")
                    .desired_width(f32::INFINITY),
            );
        });
        ui.add_space(4.0);
        let hint = if selected {
            "Drag one onto a clip (a transition onto a cut), or double-click to add it to the selected clip. Rest on an effect to preview it."
        } else {
            "Drag one onto a clip on the timeline (a transition onto a cut between two), or select a clip to add and preview them here."
        };
        ui.label(egui::RichText::new(hint).small().color(theme.muted));
        ui.add_space(6.0);
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let finding = !self.find.trim().is_empty();
                let recent: Vec<Item> = recent
                    .iter()
                    .filter_map(|n| by_name(n))
                    .map(Item::Effect)
                    .collect();
                if !finding && !recent.is_empty() {
                    self.group(ui, theme, "Recently used", &recent, selected, &mut asked);
                }
                let mut any = false;
                let transitions: Vec<Item> = TransitionKind::ALL
                    .into_iter()
                    .filter(|k| transition_matches(*k, &self.find))
                    .map(Item::Transition)
                    .collect();
                if !transitions.is_empty() {
                    any = true;
                    self.group(ui, theme, "Transitions", &transitions, selected, &mut asked);
                }
                let crossfades: Vec<Item> = TransitionKind::SOUND
                    .into_iter()
                    .filter(|k| transition_matches(*k, &self.find))
                    .map(Item::Transition)
                    .collect();
                if !crossfades.is_empty() {
                    any = true;
                    self.group(ui, theme, "Sound crossfades", &crossfades, selected, &mut asked);
                }
                let titles: Vec<Item> = TitleStyle::ALL
                    .into_iter()
                    .filter(|s| title_matches(*s, &self.find))
                    .map(Item::Title)
                    .collect();
                if !titles.is_empty() {
                    any = true;
                    self.group(ui, theme, "Titles", &titles, true, &mut asked);
                }
                let frames: Vec<Item> = Frame::ALL
                    .into_iter()
                    .filter(|f| frame_matches(*f, &self.find))
                    .map(Item::Frame)
                    .collect();
                if !frames.is_empty() {
                    any = true;
                    self.group(ui, theme, "Webcam frames", &frames, selected, &mut asked);
                }
                let recipes: Vec<Item> = self
                    .recipes_offered()
                    .iter()
                    .enumerate()
                    .filter(|(_, r)| recipe_matches(r, &self.find))
                    .map(|(i, _)| Item::Recipe(i as u32))
                    .collect();
                if !recipes.is_empty() {
                    any = true;
                    self.group(ui, theme, "Recipes", &recipes, selected, &mut asked);
                }
                for group in GROUPS {
                    let kinds: Vec<Item> = EffectKind::ALL
                        .into_iter()
                        .filter(|k| about(k).0 == group && matches(k, &self.find))
                        .map(Item::Effect)
                        .collect();
                    if !kinds.is_empty() {
                        any = true;
                        self.group(ui, theme, group, &kinds, selected, &mut asked);
                    }
                }
                if !any {
                    ui.label(egui::RichText::new("Nothing here has those words.").color(theme.muted));
                }
            });
        asked
    }

    fn group(
        &mut self,
        ui: &mut egui::Ui,
        theme: &Theme,
        title: &str,
        items: &[Item],
        selected: bool,
        asked: &mut Option<Asked>,
    ) {
        let folded = self.folded.contains(title);
        let arrow = if folded { "▸" } else { "▾" };
        let heading = ui
            .add(
                egui::Label::new(
                    egui::RichText::new(format!("{arrow} {title}"))
                        .small()
                        .strong()
                        .color(theme.muted),
                )
                .sense(egui::Sense::click()),
            )
            .on_hover_text(if folded {
                "Show this group"
            } else {
                "Fold this group away"
            });
        if heading.clicked() {
            if folded {
                self.folded.remove(title);
            } else {
                self.folded.insert(title.to_owned());
            }
        }
        if folded {
            ui.add_space(4.0);
            return;
        }
        if self.tiles {
            let width = ((ui.available_width() - TILE_GAP) / 2.0).floor().max(60.0);
            for pair in items.chunks(2) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = TILE_GAP;
                    for item in pair {
                        if let Some(a) = self.row(ui, theme, *item, selected, egui::vec2(width, TILE_HEIGHT))
                        {
                            *asked = Some(a);
                        }
                    }
                });
            }
        } else {
            for item in items {
                let size = egui::vec2(ui.available_width(), ROW_HEIGHT);
                if let Some(a) = self.row(ui, theme, *item, selected, size) {
                    *asked = Some(a);
                }
            }
        }
        ui.add_space(8.0);
    }

    /// One effect, transition or title: its picture, name and (as a row)
    /// its line; dragged, double-clicked or + to add.
    fn row(
        &mut self,
        ui: &mut egui::Ui,
        theme: &Theme,
        item: Item,
        selected: bool,
        size: egui::Vec2,
    ) -> Option<Asked> {
        let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click_and_drag());
        match item {
            Item::Effect(kind) => {
                let index = EffectKind::ALL.iter().position(|k| *k == kind).unwrap_or(0) as u32;
                response.dnd_set_drag_payload(DraggedEffect(index));
            }
            Item::Transition(kind) => {
                let index = TransitionKind::every().position(|k| k == kind).unwrap_or(0) as u32;
                response.dnd_set_drag_payload(DraggedTransition(index, kind.is_sound()));
            }
            Item::Title(style) => {
                let index = TitleStyle::ALL.iter().position(|s| *s == style).unwrap_or(0) as u32;
                response.dnd_set_drag_payload(DraggedTitle(index));
            }
            Item::Frame(frame) => {
                let index = Frame::ALL.iter().position(|f| *f == frame).unwrap_or(0) as u32;
                response.dnd_set_drag_payload(DraggedEffect(FRAMES_FROM + index));
            }
            Item::Recipe(index) => response.dnd_set_drag_payload(DraggedEffect(RECIPES_FROM + index)),
        }
        let lit = response.hovered() || response.dragged();
        if lit {
            ui.painter().rect_filled(rect, 6.0, theme.line);
        }
        if let Item::Effect(kind) = item
            && response.hovered()
            && selected
            && !response.dragged()
        {
            self.previewing = Some(kind);
        }
        if let Item::Frame(frame) = item
            && response.hovered()
            && selected
            && !response.dragged()
        {
            self.previewing_frame = Some(frame);
        }
        if let Item::Recipe(index) = item
            && response.hovered()
            && selected
            && !response.dragged()
        {
            self.previewing_recipe = Some(index);
        }
        // A recipe's name and line are its own; its picture its first
        // effect's.
        let recipe = match item {
            Item::Recipe(index) => self.recipes_offered().get(index as usize).cloned(),
            _ => None,
        };
        let (name, line) = match &recipe {
            Some(r) => (r.name.clone(), recipe_line(r)),
            None => (item.name().to_owned(), item.line().to_owned()),
        };
        let pictured = recipe
            .as_ref()
            .and_then(|r| r.effects.first().copied())
            .map_or(item, Item::Effect);
        let own = matches!(item, Item::Recipe(index) if index as usize >= project::recipes::built_in().len());
        let painter = ui.painter_at(rect);
        let tile = size.y >= TILE_HEIGHT;
        if tile {
            let picture = egui::Rect::from_min_size(
                rect.min + egui::vec2(4.0, 4.0),
                egui::vec2(rect.width() - 8.0, TILE_HEIGHT - 26.0),
            );
            thumbs::draw(&painter, picture, pictured);
            painter.text(
                egui::pos2(rect.left() + 6.0, rect.bottom() - 6.0),
                egui::Align2::LEFT_BOTTOM,
                &name,
                egui::FontId::proportional(12.5),
                theme.text,
            );
        } else {
            let picture = egui::Rect::from_min_size(
                egui::pos2(rect.left() + 6.0, rect.center().y - THUMB.y / 2.0),
                THUMB,
            );
            thumbs::draw(&painter, picture, pictured);
            let text = rect.shrink2(egui::vec2(10.0, 6.0));
            let left = picture.right() + 10.0;
            painter.text(
                egui::pos2(left, text.top()),
                egui::Align2::LEFT_TOP,
                &name,
                egui::FontId::proportional(14.0),
                theme.text,
            );
            painter.text(
                egui::pos2(left, text.bottom()),
                egui::Align2::LEFT_BOTTOM,
                &line,
                egui::FontId::proportional(11.5),
                theme.muted,
            );
        }
        let response = response.on_hover_text(&line);
        if own {
            response.context_menu(|ui| {
                if ui.button("Remove this recipe").clicked() {
                    self.recipes.remove(&name);
                    self.recipes_changed = true;
                    ui.close();
                }
            });
        }
        let mut asked = None;
        if selected {
            let plus = match tile {
                true => egui::Rect::from_center_size(
                    egui::pos2(rect.right() - 14.0, rect.bottom() - 12.0),
                    egui::vec2(22.0, 22.0),
                ),
                false => egui::Rect::from_center_size(
                    egui::pos2(rect.right() - 18.0, rect.center().y),
                    egui::vec2(24.0, 24.0),
                ),
            };
            let tip = match item {
                Item::Effect(_) | Item::Frame(_) | Item::Recipe(_) => "Add to the selected clip",
                Item::Transition(_) => "Put it into the selected clip, from the clip before it",
                Item::Title(_) => "Add it at the playhead",
            };
            let add = ui
                .interact(plus, response.id.with("add"), egui::Sense::click())
                .on_hover_text(tip);
            if lit || add.hovered() {
                let colour = if add.hovered() { theme.text } else { theme.muted };
                ui.painter().text(
                    plus.center(),
                    egui::Align2::CENTER_CENTER,
                    "+",
                    egui::FontId::proportional(18.0),
                    colour,
                );
            }
            if add.clicked() || response.double_clicked() {
                asked = Some(match item {
                    Item::Effect(kind) => Asked::Add(kind),
                    Item::Transition(kind) => Asked::AddTransition(kind),
                    Item::Title(style) => Asked::AddTitle(style),
                    Item::Frame(frame) => Asked::AddFrame(frame),
                    Item::Recipe(index) => Asked::AddRecipe(index),
                });
            }
        }
        response.on_hover_cursor(egui::CursorIcon::Grab);
        asked
    }
}

/// Height of one effect's row.
const ROW_HEIGHT: f32 = 48.0;

/// A row's picture.
const THUMB: egui::Vec2 = egui::vec2(60.0, 36.0);

/// A tile's height, and the gap between two tiles.
const TILE_HEIGHT: f32 = 92.0;
const TILE_GAP: f32 = 8.0;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_effect_is_in_a_group_and_found_by_its_words() {
        for kind in EffectKind::ALL {
            assert!(GROUPS.contains(&about(&kind).0), "{}", kind.name());
            assert!(matches(&kind, ""), "nothing to find shows everything");
            assert!(matches(&kind, &kind.name().to_uppercase()));
        }
        let censor: Vec<&str> = EffectKind::ALL
            .iter()
            .filter(|k| matches(k, "censor"))
            .map(|k| k.name())
            .collect();
        assert_eq!(censor, ["Blur", "Pixelate", "Directional blur", "Radial blur"]);
        let facecam: Vec<&str> = EffectKind::ALL
            .iter()
            .filter(|k| matches(k, "facecam"))
            .map(|k| k.name())
            .collect();
        assert_eq!(facecam, ["Rounded corners", "Outline"]);
        assert!(matches(&EffectKind::ALL[14], "green screen"));
        assert!(matches(&EffectKind::ALL[20], "rgb split"));
        assert!(matches(&EffectKind::ALL[10], "flip"));
        assert!(!matches(&EffectKind::ALL[0], "nothing like it"));
    }

    #[test]
    fn transitions_travel_by_place_and_are_found_by_their_words() {
        for (i, kind) in TransitionKind::every().enumerate() {
            assert_eq!(transition_by_index(i as u32), Some(kind));
            assert!(transition_matches(kind, "transition"));
        }
        for kind in TransitionKind::SOUND {
            assert!(transition_matches(kind, "crossfade") && transition_matches(kind, "sound"));
        }
        assert!(!transition_matches(TransitionKind::Wipe, "sound"));
        assert!(transition_matches(TransitionKind::DipToBlack, "black"));
        assert!(!transition_matches(TransitionKind::Wipe, "black"));
        assert!(transition_matches(TransitionKind::WhipPan, "camera"));
    }

    #[test]
    fn titles_travel_by_place_and_are_found_by_their_words() {
        for (i, style) in TitleStyle::ALL.iter().enumerate() {
            assert_eq!(title_by_index(i as u32), Some(*style));
            assert!(title_matches(*style, "title"));
            assert!(title_matches(*style, "text"));
        }
        assert!(title_matches(TitleStyle::LowerThird, "name"));
        assert!(!title_matches(TitleStyle::Centred, "band"));
    }

    #[test]
    fn effects_travel_by_place_and_are_kept_by_name() {
        for (i, kind) in EffectKind::ALL.iter().enumerate() {
            assert_eq!(by_index(i as u32), Some(*kind));
            assert_eq!(by_name(kind.name()), Some(*kind));
        }
        assert_eq!(by_index(99), None);
    }

    #[test]
    fn a_recipe_goes_on_after_the_pictures_own_in_one_step() {
        let p = crate::inspector::tests::project_with_a_clip();
        let clip = p.active().unwrap().video_tracks[0].clips[0].id;
        let sequence = p.active_sequence;
        let p = project::Command::AddEffect {
            sequence,
            clip,
            kind: EffectKind::ALL[0],
        }
        .apply(&p)
        .unwrap();
        let recipe = project::recipes::built_in().remove(0);
        let done = recipe_command(sequence, clip, &recipe).apply(&p).unwrap();
        let kinds: Vec<EffectKind> = done.active().unwrap().video_tracks[0].clips[0]
            .effects
            .iter()
            .map(|e| e.kind)
            .collect();
        assert_eq!(kinds[0], EffectKind::ALL[0]);
        assert_eq!(kinds[1..], recipe.effects[..]);
    }

    #[test]
    fn a_kept_recipe_is_offered_after_the_apps_and_saved_once() {
        let mut drawer = EffectsDrawer::default();
        let built_in = project::recipes::built_in().len();
        assert_eq!(drawer.recipes_offered().len(), built_in);
        assert!(drawer.recipes_to_save().is_none());
        let (effects, _) = project::Effects::default().with_added(EffectKind::ALL[0]);
        drawer.recipes.add("Mine", &effects, project::Time::ZERO).unwrap();
        drawer.recipes_changed = true;
        assert_eq!(drawer.recipes_offered()[built_in].name, "Mine");
        assert!(drawer.recipes_to_save().is_some());
        assert!(drawer.recipes_to_save().is_none(), "once");
    }

    #[test]
    fn frames_travel_past_the_effects() {
        assert!(EffectKind::ALL.len() < FRAMES_FROM as usize);
        let recipes = project::recipes::built_in();
        assert_eq!(dropped(0, &recipes), Some(Dropped::Effect(EffectKind::ALL[0])));
        for (i, frame) in Frame::ALL.iter().enumerate() {
            assert_eq!(
                dropped(FRAMES_FROM + i as u32, &recipes),
                Some(Dropped::Frame(*frame))
            );
        }
        assert_eq!(dropped(FRAMES_FROM + 99, &recipes), None);
        assert_eq!(
            dropped(RECIPES_FROM + 1, &recipes),
            Some(Dropped::Recipe(recipes[1].clone()))
        );
        assert_eq!(dropped(RECIPES_FROM + 99, &recipes), None);
        assert!(recipe_matches(&recipes[0], "scanlines"));
        assert!(frame_matches(Frame::Neon, "facecam"));
        assert!(!frame_matches(Frame::Soft, "cyan"));
    }

    #[test]
    fn the_last_used_come_first_each_once() {
        let names = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        let all = EffectKind::ALL;
        let recent = used(&[], &all[0]);
        assert_eq!(recent, names(&["Vignette"]));
        let recent = used(&recent, &all[3]);
        let recent = used(&recent, &all[0]);
        assert_eq!(recent, names(&["Vignette", "Glow"]), "moved up, not repeated");
        let many = all.iter().fold(Vec::new(), |r, k| used(&r, k));
        assert_eq!(many.len(), RECENT);
        assert_eq!(many[0], all[all.len() - 1].name());
    }
}
