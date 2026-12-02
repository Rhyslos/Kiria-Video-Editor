//! A clip's picture effects (format 19): an ordered list, each applied to
//! the picture the one before it gave, after the clip's quick colour and
//! before it is placed in the frame. Numbers are whole millionths, like a
//! look's, so preview and export work them out the same.
//!
//! Any setting can change over the clip (format 24): its keyframes are kept
//! at moments of the clip's file, like a look's, and worked out between with
//! the same whole-number steps (`crate::keyframes::value_at`).
//!
//! Effects are set on pictures: clips on video tracks that play a file or
//! a nested timeline. An adjustment layer's effects (on everything below
//! it) come later.

use crate::keyframes::{Ease, Keyframe, value_at};
use crate::look::ONE;
use crate::time::Time;
use diag::AppError;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Which effect of a clip: its own number, unique among that clip's
/// effects (a clip split in two keeps the same numbers on both halves).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct EffectId(pub u32);

/// One effect on a clip.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Effect {
    pub id: EffectId,
    /// Switched off: kept, with its settings, but not applied.
    #[serde(default, skip_serializing_if = "crate::defaults::is_default")]
    pub off: bool,
    pub kind: EffectKind,
    /// Settings that change over the clip (format 24): for each, by its
    /// place in [`EffectKind::numbers`], keyframes at moments of the file.
    #[serde(default, skip_serializing_if = "crate::defaults::is_default")]
    pub keys: EffectKeys,
    /// Where on the picture it applies (format 66): inside a shape, fading
    /// out over its feather, or outside it when inverted; everywhere when
    /// none. Its middle can be keyframed ([`Effect::MASK_X`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mask: Option<crate::grade::Mask>,
}

/// An effect's keyframes: per setting (its place in
/// [`EffectKind::numbers`]), in time order, never two at one moment.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct EffectKeys(pub BTreeMap<u8, Vec<Keyframe>>);

impl EffectKeys {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Setting `index`'s keyframes; empty when it has none.
    pub fn of(&self, index: usize) -> &[Keyframe] {
        u8::try_from(index)
            .ok()
            .and_then(|i| self.0.get(&i))
            .map_or(&[], Vec::as_slice)
    }

    /// Sets setting `index`'s keyframe in `near` (a stretch of the file,
    /// end excluded) to `value`, or adds one at `at`; a new one takes the
    /// ease of the stretch it lands in.
    pub fn set(&mut self, index: usize, at: Time, near: (Time, Time), value: i32) {
        let Ok(index) = u8::try_from(index) else { return };
        let keys = self.0.entry(index).or_default();
        if let Some(key) = keys.iter_mut().find(|k| near.0 <= k.at && k.at < near.1) {
            key.value = value;
            return;
        }
        let place = keys.partition_point(|k| k.at < at);
        let ease = place
            .checked_sub(1)
            .and_then(|i| keys.get(i))
            .map_or(Ease::Linear, |before| before.ease);
        keys.insert(place, Keyframe { at, value, ease });
    }

    /// Removes setting `index`'s keyframes in `near` (end excluded); the
    /// setting stops changing when its last goes.
    pub fn remove(&mut self, index: usize, near: (Time, Time)) {
        let Ok(index) = u8::try_from(index) else { return };
        if let Some(keys) = self.0.get_mut(&index) {
            keys.retain(|k| !(near.0 <= k.at && k.at < near.1));
            if keys.is_empty() {
                self.0.remove(&index);
            }
        }
    }

    /// Sets the ease of setting `index`'s keyframes in `near`.
    pub fn set_ease(&mut self, index: usize, near: (Time, Time), ease: Ease) {
        let Ok(index) = u8::try_from(index) else { return };
        for key in self.0.get_mut(&index).into_iter().flatten() {
            if near.0 <= key.at && key.at < near.1 {
                key.ease = ease;
            }
        }
    }

    /// Takes away every keyframe of the settings in `indices`.
    pub fn clear(&mut self, indices: std::ops::Range<usize>) {
        self.0.retain(|i, _| !indices.contains(&usize::from(*i)));
    }
}

impl Effect {
    /// Where the mask's middle across, then down, are kept among the
    /// effect's keyframes: past any effect's own settings.
    pub const MASK_X: usize = 200;
    pub const MASK_Y: usize = 201;

    /// Whether a mask can go on it: not on effects that draw past the
    /// picture's edges or make room around it, nor on one drawn as copies
    /// of the clip (echo).
    pub fn can_be_masked(kind: &EffectKind) -> bool {
        !matches!(
            kind,
            EffectKind::Outline(_) | EffectKind::Shadow(_) | EffectKind::Backdrop(_) | EffectKind::Echo(_)
        )
    }

    /// Its mask at `at` (a moment of the clip's file): its middle where
    /// keyframed, worked out with the settings' whole-number steps.
    pub fn mask_at(&self, at: Time) -> Option<crate::grade::Mask> {
        let mut mask = self.mask?;
        if let Some(x) = value_at(self.keys.of(Self::MASK_X), at) {
            mask.x = x;
        }
        if let Some(y) = value_at(self.keys.of(Self::MASK_Y), at) {
            mask.y = y;
        }
        Some(mask)
    }

    /// The effect with its mask following `places` (moments of the file,
    /// with the left and top of a box the mask's size around its middle):
    /// keyframes on the mask's middle at each. Unchanged without a mask.
    pub fn mask_following(&self, places: &[(Time, (i32, i32))]) -> Effect {
        let Some(mask) = self.mask else {
            return self.clone();
        };
        let middles: Vec<(Time, (i32, i32))> = places
            .iter()
            .map(|(at, (left, top))| (*at, (left + mask.width / 2, top + mask.height / 2)))
            .collect();
        self.keyed_pair(Self::MASK_X, &middles)
    }

    /// The effect with its box following `places` (moments of the file,
    /// with the box's left and top in millionths of the picture): Left
    /// and Top keyframes at each, in place of the ones between the first
    /// and the last. Unchanged for an effect without a box, or no places.
    pub fn following(&self, places: &[(Time, (i32, i32))]) -> Effect {
        match self.kind.spot_numbers() {
            Some(range) => self.keyed_pair(range.start, places),
            None => self.clone(),
        }
    }

    /// The effect with settings `first` and the one after it keyed at
    /// each of `places` (moments of the file, with the two values), in
    /// place of their keyframes between the first and the last place.
    pub fn keyed_pair(&self, first: usize, places: &[(Time, (i32, i32))]) -> Effect {
        let (Some(start), Some(end)) = (places.first(), places.last()) else {
            return self.clone();
        };
        let mut next = self.clone();
        // Past the last place by a hair, so a keyframe there goes too.
        let through = (start.0, end.0 + Time::from_i128(1, 1_000_000));
        for (index, pick) in [(first, 0usize), (first + 1, 1)] {
            next.keys.remove(index, through);
            for (at, (a, b)) in places {
                let value = if pick == 0 { *a } else { *b };
                next.keys.set(index, *at, (*at, *at), value.clamp(0, ONE));
            }
        }
        next
    }

    /// Its settings at `at` (a moment of the clip's file): the keyframes'
    /// values where a setting has them, kept within the effect's limits.
    pub fn kind_at(&self, at: Time) -> EffectKind {
        if self.keys.is_empty() {
            return self.kind;
        }
        let mut numbers = self.kind.numbers();
        for (index, number) in numbers.iter_mut().enumerate() {
            if let Some(value) = value_at(self.keys.of(index), at) {
                *number = value;
            }
        }
        self.kind.with_numbers(&numbers)
    }
}

/// What an effect does, with its settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EffectKind {
    Vignette(Vignette),
    Grain(Grain),
    Sharpen(Sharpen),
    Glow(Glow),
    Blur(Blur),
    Pixelate(Pixelate),
    Zoom(Zoom),
    Shake(Shake),
    Pan(Pan),
    Stabilise(Stabilise),
    Mirror(Mirror),
    Corners(Corners),
    Outline(Outline),
    Shadow(Shadow),
    Key(Key),
    Letterbox(Letterbox),
    Mono(Amount),
    Sepia(Amount),
    Duotone(Duotone),
    Invert(Amount),
    Split(Split),
    Smear(Smear),
    Radial(Radial),
    Glitch(Glitch),
    Lens(Lens),
    Tile(Tile),
    Kaleidoscope(Kaleidoscope),
    Posterise(Posterise),
    Halftone(Halftone),
    Scanlines(Scanlines),
    Leak(Leak),
    Flare(Flare),
    Speed(Speed),
    Impact(Impact),
    Motion(Motion),
    Flash(Flash),
    Rewind(Rewind),
    Backdrop(Backdrop),
    Pulse(Pulse),
    OldFilm(OldFilm),
    Tape(Tape),
    Crt(Crt),
    Cartoon(Cartoon),
    Neon(Neon),
    Thermal(Amount),
    Night(Amount),
    Gradient(Gradient),
    Pop(Pop),
    Snow(Particles),
    Rain(Particles),
    Confetti(Particles),
    Sparks(Particles),
    Embers(Particles),
    Dust(Particles),
    Dirt(Amount),
    Rays(Rays),
    Ring(Callout),
    Frame(Callout),
    Arrow(Callout),
    Progress(Progress),
    Timer(Timer),
    Wave(Flow),
    Ripple(Ripple),
    Swirl(Twist),
    Bulge(Twist),
    Haze(Flow),
    Frost(Flow),
    Drift(Flow),
    Strobe(Strobe),
    Echo(Echo),
}

impl EffectKind {
    /// Every kind there is, with its usual settings: what is added.
    pub const ALL: [EffectKind; 70] = [
        EffectKind::Vignette(Vignette::USUAL),
        EffectKind::Grain(Grain::USUAL),
        EffectKind::Sharpen(Sharpen::USUAL),
        EffectKind::Glow(Glow::USUAL),
        EffectKind::Blur(Blur::USUAL),
        EffectKind::Pixelate(Pixelate::USUAL),
        EffectKind::Zoom(Zoom::USUAL),
        EffectKind::Shake(Shake::USUAL),
        EffectKind::Pan(Pan::USUAL),
        EffectKind::Stabilise(Stabilise::USUAL),
        EffectKind::Mirror(Mirror::USUAL),
        EffectKind::Corners(Corners::USUAL),
        EffectKind::Outline(Outline::USUAL),
        EffectKind::Shadow(Shadow::USUAL),
        EffectKind::Key(Key::USUAL),
        EffectKind::Letterbox(Letterbox::USUAL),
        EffectKind::Mono(Amount::WHOLLY),
        EffectKind::Sepia(Amount::WHOLLY),
        EffectKind::Duotone(Duotone::USUAL),
        EffectKind::Invert(Amount::WHOLLY),
        EffectKind::Split(Split::USUAL),
        EffectKind::Smear(Smear::USUAL),
        EffectKind::Radial(Radial::USUAL),
        EffectKind::Glitch(Glitch::USUAL),
        EffectKind::Lens(Lens::USUAL),
        EffectKind::Tile(Tile::USUAL),
        EffectKind::Kaleidoscope(Kaleidoscope::USUAL),
        EffectKind::Posterise(Posterise::USUAL),
        EffectKind::Halftone(Halftone::USUAL),
        EffectKind::Scanlines(Scanlines::USUAL),
        EffectKind::Leak(Leak::USUAL),
        EffectKind::Flare(Flare::USUAL),
        EffectKind::Speed(Speed::USUAL),
        EffectKind::Impact(Impact::USUAL),
        EffectKind::Motion(Motion::USUAL),
        EffectKind::Flash(Flash::USUAL),
        EffectKind::Rewind(Rewind::USUAL),
        EffectKind::Backdrop(Backdrop::USUAL),
        EffectKind::Pulse(Pulse::USUAL),
        EffectKind::OldFilm(OldFilm::USUAL),
        EffectKind::Tape(Tape::USUAL),
        EffectKind::Crt(Crt::USUAL),
        EffectKind::Cartoon(Cartoon::USUAL),
        EffectKind::Neon(Neon::USUAL),
        EffectKind::Thermal(Amount { amount: ONE }),
        EffectKind::Night(Amount { amount: ONE }),
        EffectKind::Gradient(Gradient::USUAL),
        EffectKind::Pop(Pop::USUAL),
        EffectKind::Snow(Particles::USUAL),
        EffectKind::Rain(Particles::USUAL),
        EffectKind::Confetti(Particles::USUAL),
        EffectKind::Sparks(Particles::USUAL),
        EffectKind::Embers(Particles::USUAL),
        EffectKind::Dust(Particles::USUAL),
        EffectKind::Dirt(Amount { amount: ONE * 6 / 10 }),
        EffectKind::Rays(Rays::USUAL),
        EffectKind::Ring(Callout::USUAL),
        EffectKind::Frame(Callout::USUAL),
        EffectKind::Arrow(Callout::USUAL),
        EffectKind::Progress(Progress::USUAL),
        EffectKind::Timer(Timer::USUAL),
        EffectKind::Wave(Flow::USUAL),
        EffectKind::Ripple(Ripple::USUAL),
        EffectKind::Swirl(Twist::USUAL),
        EffectKind::Bulge(Twist::USUAL),
        EffectKind::Haze(Flow::USUAL),
        EffectKind::Frost(Flow {
            amount: ONE / 2,
            size: ONE / 4,
            speed: 0,
        }),
        EffectKind::Drift(Flow::USUAL),
        EffectKind::Strobe(Strobe::USUAL),
        EffectKind::Echo(Echo::USUAL),
    ];

    /// Its name, as the interface shows it.
    pub fn name(&self) -> &'static str {
        match self {
            EffectKind::Vignette(_) => "Vignette",
            EffectKind::Grain(_) => "Film grain",
            EffectKind::Sharpen(_) => "Sharpen",
            EffectKind::Glow(_) => "Glow",
            EffectKind::Blur(_) => "Blur",
            EffectKind::Pixelate(_) => "Pixelate",
            EffectKind::Zoom(_) => "Zoom to a point",
            EffectKind::Shake(_) => "Shake",
            EffectKind::Pan(_) => "Smooth pan",
            EffectKind::Stabilise(_) => "Stabilise",
            EffectKind::Mirror(_) => "Mirror",
            EffectKind::Corners(_) => "Rounded corners",
            EffectKind::Outline(_) => "Outline",
            EffectKind::Shadow(_) => "Drop shadow",
            EffectKind::Key(_) => "Chroma key",
            EffectKind::Letterbox(_) => "Letterbox",
            EffectKind::Mono(_) => "Black and white",
            EffectKind::Sepia(_) => "Sepia",
            EffectKind::Duotone(_) => "Duotone",
            EffectKind::Invert(_) => "Invert",
            EffectKind::Split(_) => "Chromatic aberration",
            EffectKind::Smear(_) => "Directional blur",
            EffectKind::Radial(_) => "Radial blur",
            EffectKind::Glitch(_) => "Glitch",
            EffectKind::Lens(_) => "Lens distortion",
            EffectKind::Tile(_) => "Mosaic",
            EffectKind::Kaleidoscope(_) => "Kaleidoscope",
            EffectKind::Posterise(_) => "Posterise",
            EffectKind::Halftone(_) => "Halftone",
            EffectKind::Scanlines(_) => "Scanlines",
            EffectKind::Leak(_) => "Light leak",
            EffectKind::Flare(_) => "Lens flare",
            EffectKind::Speed(_) => "Speed lines",
            EffectKind::Impact(_) => "Impact frame",
            EffectKind::Motion(_) => "Motion blur",
            EffectKind::Flash(_) => "Hit flash",
            EffectKind::Rewind(_) => "Rewind",
            EffectKind::Backdrop(_) => "Blurred background",
            EffectKind::Pulse(_) => "Beat pulse",
            EffectKind::OldFilm(_) => "Old film",
            EffectKind::Tape(_) => "Video tape",
            EffectKind::Crt(_) => "CRT screen",
            EffectKind::Cartoon(_) => "Cartoon",
            EffectKind::Neon(_) => "Neon edges",
            EffectKind::Thermal(_) => "Thermal",
            EffectKind::Night(_) => "Night vision",
            EffectKind::Gradient(_) => "Gradient map",
            EffectKind::Pop(_) => "Colour pop",
            EffectKind::Snow(_) => "Snow",
            EffectKind::Rain(_) => "Rain",
            EffectKind::Confetti(_) => "Confetti",
            EffectKind::Sparks(_) => "Sparks",
            EffectKind::Embers(_) => "Embers",
            EffectKind::Dust(_) => "Dust",
            EffectKind::Dirt(_) => "Lens dirt",
            EffectKind::Rays(_) => "Light rays",
            EffectKind::Ring(_) => "Circle callout",
            EffectKind::Frame(_) => "Box callout",
            EffectKind::Arrow(_) => "Arrow callout",
            EffectKind::Progress(_) => "Progress bar",
            EffectKind::Timer(_) => "Timer",
            EffectKind::Wave(_) => "Wave",
            EffectKind::Ripple(_) => "Ripple",
            EffectKind::Swirl(_) => "Swirl",
            EffectKind::Bulge(_) => "Bulge and pinch",
            EffectKind::Haze(_) => "Heat haze",
            EffectKind::Frost(_) => "Frosted glass",
            EffectKind::Drift(_) => "Noise drift",
            EffectKind::Strobe(_) => "Strobe",
            EffectKind::Echo(_) => "Echo and trails",
        }
    }

    /// Its settings as numbers, in the order the inspector shows them
    /// (the place a keyframe is kept under). A box's are its left, top,
    /// width and height, after the effect's own.
    pub fn numbers(&self) -> Vec<i32> {
        match *self {
            EffectKind::Vignette(v) => vec![v.amount, v.size, v.softness],
            EffectKind::Grain(g) => vec![g.amount, g.size],
            EffectKind::Sharpen(s) => vec![s.amount, s.radius],
            EffectKind::Glow(g) => vec![g.amount, g.threshold, g.radius],
            EffectKind::Blur(b) => vec![b.radius, b.spot.left, b.spot.top, b.spot.width, b.spot.height],
            EffectKind::Pixelate(p) => vec![p.size, p.spot.left, p.spot.top, p.spot.width, p.spot.height],
            EffectKind::Zoom(z) => vec![z.amount, z.x, z.y, z.sharpen],
            EffectKind::Shake(s) => vec![s.amount, s.speed],
            EffectKind::Pan(p) => vec![p.zoom, p.from_x, p.from_y, p.to_x, p.to_y],
            EffectKind::Stabilise(s) => vec![s.smoothing, s.zoom, s.x, s.y],
            EffectKind::Mirror(m) => vec![m.across, m.down],
            EffectKind::Corners(c) => vec![c.radius],
            EffectKind::Outline(o) => vec![o.width, o.colour.red, o.colour.green, o.colour.blue],
            EffectKind::Shadow(s) => vec![
                s.amount,
                s.softness,
                s.distance,
                s.direction,
                s.colour.red,
                s.colour.green,
                s.colour.blue,
            ],
            EffectKind::Key(k) => vec![
                k.tolerance,
                k.softness,
                k.spill,
                k.colour.red,
                k.colour.green,
                k.colour.blue,
            ],
            EffectKind::Letterbox(l) => vec![l.shape],
            EffectKind::Mono(a) | EffectKind::Sepia(a) | EffectKind::Invert(a) => vec![a.amount],
            EffectKind::Duotone(d) => vec![
                d.amount,
                d.shadows.red,
                d.shadows.green,
                d.shadows.blue,
                d.highlights.red,
                d.highlights.green,
                d.highlights.blue,
            ],
            EffectKind::Split(s) => vec![s.amount, s.direction],
            EffectKind::Smear(s) => vec![s.amount, s.direction],
            EffectKind::Radial(r) => vec![r.amount, r.x, r.y],
            EffectKind::Glitch(g) => vec![g.amount, g.often],
            EffectKind::Lens(l) => vec![l.bend],
            EffectKind::Tile(t) => vec![t.count],
            EffectKind::Kaleidoscope(k) => vec![k.segments, k.turn],
            EffectKind::Posterise(p) => vec![p.levels],
            EffectKind::Halftone(h) => vec![h.size, h.amount],
            EffectKind::Scanlines(s) => vec![s.amount, s.size],
            EffectKind::Leak(l) => vec![l.amount, l.speed, l.colour.red, l.colour.green, l.colour.blue],
            EffectKind::Flare(f) => vec![f.amount, f.x, f.y],
            EffectKind::Speed(s) => vec![s.amount, s.x, s.y],
            EffectKind::Impact(i) => vec![i.threshold, i.invert],
            EffectKind::Motion(m) => vec![m.shutter],
            EffectKind::Flash(f) => vec![f.amount, f.length, f.colour.red, f.colour.green, f.colour.blue],
            EffectKind::Rewind(r) => vec![r.amount, r.stamp],
            EffectKind::Backdrop(b) => vec![b.blur, b.dim],
            EffectKind::Pulse(p) => vec![p.zoom, p.flash, p.beat],
            EffectKind::OldFilm(f) => vec![f.amount, f.wear, f.flicker],
            EffectKind::Tape(t) => vec![t.amount, t.bleed],
            EffectKind::Crt(c) => vec![c.amount, c.curve],
            EffectKind::Cartoon(c) => vec![c.amount, c.ink],
            EffectKind::Neon(n) => vec![n.amount, n.width],
            EffectKind::Thermal(a) | EffectKind::Night(a) => vec![a.amount],
            EffectKind::Gradient(g) => vec![
                g.amount,
                g.shadows.red,
                g.shadows.green,
                g.shadows.blue,
                g.middle.red,
                g.middle.green,
                g.middle.blue,
                g.highlights.red,
                g.highlights.green,
                g.highlights.blue,
            ],
            EffectKind::Pop(p) => vec![p.amount, p.hue, p.width],
            EffectKind::Snow(p)
            | EffectKind::Rain(p)
            | EffectKind::Confetti(p)
            | EffectKind::Sparks(p)
            | EffectKind::Embers(p)
            | EffectKind::Dust(p) => vec![p.amount, p.speed],
            EffectKind::Dirt(a) => vec![a.amount],
            EffectKind::Rays(r) => vec![r.amount, r.x, r.y],
            EffectKind::Ring(c) | EffectKind::Frame(c) | EffectKind::Arrow(c) => {
                vec![c.x, c.y, c.size, c.colour.red, c.colour.green, c.colour.blue]
            }
            EffectKind::Progress(b) => vec![b.top, b.colour.red, b.colour.green, b.colour.blue],
            EffectKind::Timer(t) => vec![
                t.x,
                t.y,
                t.size,
                t.count_up,
                t.colour.red,
                t.colour.green,
                t.colour.blue,
            ],
            EffectKind::Wave(f) | EffectKind::Haze(f) | EffectKind::Frost(f) | EffectKind::Drift(f) => {
                vec![f.amount, f.size, f.speed]
            }
            EffectKind::Ripple(r) => vec![r.amount, r.size, r.speed, r.x, r.y],
            EffectKind::Swirl(t) | EffectKind::Bulge(t) => vec![t.amount, t.radius, t.x, t.y],
            EffectKind::Strobe(s) => vec![s.amount, s.rate],
            EffectKind::Echo(e) => vec![e.amount, e.copies, e.delay, e.trails],
        }
    }

    /// The same effect with its settings set from `numbers` (as
    /// [`EffectKind::numbers`] gives them; missing ones kept), each kept
    /// within its limits and a box inside the picture.
    /// The same kind of particles with `settings`; any other kind as it is.
    fn with_particles(&self, settings: Particles) -> EffectKind {
        match self {
            EffectKind::Snow(_) => EffectKind::Snow(settings),
            EffectKind::Rain(_) => EffectKind::Rain(settings),
            EffectKind::Confetti(_) => EffectKind::Confetti(settings),
            EffectKind::Sparks(_) => EffectKind::Sparks(settings),
            EffectKind::Embers(_) => EffectKind::Embers(settings),
            EffectKind::Dust(_) => EffectKind::Dust(settings),
            other => *other,
        }
    }

    pub fn with_numbers(&self, numbers: &[i32]) -> EffectKind {
        let mut n = self.numbers();
        for (into, from) in n.iter_mut().zip(numbers) {
            *into = (*from).clamp(0, ONE);
        }
        let spot = |at: usize| Spot::fitted(n[at], n[at + 1], n[at + 2], n[at + 3]);
        match *self {
            EffectKind::Vignette(_) => EffectKind::Vignette(Vignette {
                amount: n[0],
                size: n[1],
                softness: n[2],
            }),
            EffectKind::Grain(_) => EffectKind::Grain(Grain {
                amount: n[0],
                size: n[1],
            }),
            EffectKind::Sharpen(_) => EffectKind::Sharpen(Sharpen {
                amount: n[0],
                radius: n[1],
            }),
            EffectKind::Glow(_) => EffectKind::Glow(Glow {
                amount: n[0],
                threshold: n[1],
                radius: n[2],
            }),
            EffectKind::Blur(_) => EffectKind::Blur(Blur {
                radius: n[0],
                spot: spot(1),
            }),
            EffectKind::Pixelate(_) => EffectKind::Pixelate(Pixelate {
                size: n[0],
                spot: spot(1),
            }),
            EffectKind::Zoom(_) => EffectKind::Zoom(Zoom {
                amount: n[0],
                x: n[1],
                y: n[2],
                sharpen: n[3],
            }),
            EffectKind::Shake(_) => EffectKind::Shake(Shake {
                amount: n[0],
                speed: n[1],
            }),
            EffectKind::Pan(_) => EffectKind::Pan(Pan {
                zoom: n[0],
                from_x: n[1],
                from_y: n[2],
                to_x: n[3],
                to_y: n[4],
            }),
            EffectKind::Stabilise(_) => EffectKind::Stabilise(Stabilise {
                smoothing: n[0],
                zoom: n[1],
                x: n[2],
                y: n[3],
            }),
            EffectKind::Mirror(_) => EffectKind::Mirror(Mirror {
                across: n[0],
                down: n[1],
            }),
            EffectKind::Corners(_) => EffectKind::Corners(Corners { radius: n[0] }),
            EffectKind::Outline(_) => EffectKind::Outline(Outline {
                width: n[0],
                colour: Paint::from_numbers(&n[1..4]),
            }),
            EffectKind::Shadow(_) => EffectKind::Shadow(Shadow {
                amount: n[0],
                softness: n[1],
                distance: n[2],
                direction: n[3],
                colour: Paint::from_numbers(&n[4..7]),
            }),
            EffectKind::Key(_) => EffectKind::Key(Key {
                tolerance: n[0],
                softness: n[1],
                spill: n[2],
                colour: Paint::from_numbers(&n[3..6]),
            }),
            EffectKind::Letterbox(_) => EffectKind::Letterbox(Letterbox { shape: n[0] }),
            EffectKind::Mono(_) => EffectKind::Mono(Amount { amount: n[0] }),
            EffectKind::Sepia(_) => EffectKind::Sepia(Amount { amount: n[0] }),
            EffectKind::Invert(_) => EffectKind::Invert(Amount { amount: n[0] }),
            EffectKind::Duotone(_) => EffectKind::Duotone(Duotone {
                amount: n[0],
                shadows: Paint::from_numbers(&n[1..4]),
                highlights: Paint::from_numbers(&n[4..7]),
            }),
            EffectKind::Split(_) => EffectKind::Split(Split {
                amount: n[0],
                direction: n[1],
            }),
            EffectKind::Smear(_) => EffectKind::Smear(Smear {
                amount: n[0],
                direction: n[1],
            }),
            EffectKind::Radial(_) => EffectKind::Radial(Radial {
                amount: n[0],
                x: n[1],
                y: n[2],
            }),
            EffectKind::Glitch(_) => EffectKind::Glitch(Glitch {
                amount: n[0],
                often: n[1],
            }),
            EffectKind::Lens(_) => EffectKind::Lens(Lens { bend: n[0] }),
            EffectKind::Tile(_) => EffectKind::Tile(Tile { count: n[0] }),
            EffectKind::Kaleidoscope(_) => EffectKind::Kaleidoscope(Kaleidoscope {
                segments: n[0],
                turn: n[1],
            }),
            EffectKind::Posterise(_) => EffectKind::Posterise(Posterise { levels: n[0] }),
            EffectKind::Halftone(_) => EffectKind::Halftone(Halftone {
                size: n[0],
                amount: n[1],
            }),
            EffectKind::Scanlines(_) => EffectKind::Scanlines(Scanlines {
                amount: n[0],
                size: n[1],
            }),
            EffectKind::Leak(_) => EffectKind::Leak(Leak {
                amount: n[0],
                speed: n[1],
                colour: Paint::from_numbers(&n[2..5]),
            }),
            EffectKind::Flare(_) => EffectKind::Flare(Flare {
                amount: n[0],
                x: n[1],
                y: n[2],
            }),
            EffectKind::Speed(_) => EffectKind::Speed(Speed {
                amount: n[0],
                x: n[1],
                y: n[2],
            }),
            EffectKind::Impact(_) => EffectKind::Impact(Impact {
                threshold: n[0],
                invert: n[1],
            }),
            EffectKind::Motion(_) => EffectKind::Motion(Motion { shutter: n[0] }),
            EffectKind::Flash(_) => EffectKind::Flash(Flash {
                amount: n[0],
                length: n[1],
                colour: Paint::from_numbers(&n[2..5]),
            }),
            EffectKind::Rewind(_) => EffectKind::Rewind(Rewind {
                amount: n[0],
                stamp: n[1],
            }),
            EffectKind::Backdrop(_) => EffectKind::Backdrop(Backdrop {
                blur: n[0],
                dim: n[1],
            }),
            EffectKind::Pulse(_) => EffectKind::Pulse(Pulse {
                zoom: n[0],
                flash: n[1],
                beat: n[2],
            }),
            EffectKind::OldFilm(_) => EffectKind::OldFilm(OldFilm {
                amount: n[0],
                wear: n[1],
                flicker: n[2],
            }),
            EffectKind::Tape(_) => EffectKind::Tape(Tape {
                amount: n[0],
                bleed: n[1],
            }),
            EffectKind::Crt(_) => EffectKind::Crt(Crt {
                amount: n[0],
                curve: n[1],
            }),
            EffectKind::Cartoon(_) => EffectKind::Cartoon(Cartoon {
                amount: n[0],
                ink: n[1],
            }),
            EffectKind::Neon(_) => EffectKind::Neon(Neon {
                amount: n[0],
                width: n[1],
            }),
            EffectKind::Thermal(_) => EffectKind::Thermal(Amount { amount: n[0] }),
            EffectKind::Night(_) => EffectKind::Night(Amount { amount: n[0] }),
            EffectKind::Gradient(_) => EffectKind::Gradient(Gradient {
                amount: n[0],
                shadows: Paint::from_numbers(&n[1..4]),
                middle: Paint::from_numbers(&n[4..7]),
                highlights: Paint::from_numbers(&n[7..10]),
            }),
            EffectKind::Pop(_) => EffectKind::Pop(Pop {
                amount: n[0],
                hue: n[1],
                width: n[2],
            }),
            EffectKind::Snow(_)
            | EffectKind::Rain(_)
            | EffectKind::Confetti(_)
            | EffectKind::Sparks(_)
            | EffectKind::Embers(_)
            | EffectKind::Dust(_) => self.with_particles(Particles {
                amount: n[0],
                speed: n[1],
            }),
            EffectKind::Dirt(_) => EffectKind::Dirt(Amount { amount: n[0] }),
            EffectKind::Rays(_) => EffectKind::Rays(Rays {
                amount: n[0],
                x: n[1],
                y: n[2],
            }),
            EffectKind::Ring(_) | EffectKind::Frame(_) | EffectKind::Arrow(_) => {
                let callout = Callout {
                    x: n[0],
                    y: n[1],
                    size: n[2],
                    colour: Paint::from_numbers(&n[3..6]),
                };
                match self {
                    EffectKind::Ring(_) => EffectKind::Ring(callout),
                    EffectKind::Frame(_) => EffectKind::Frame(callout),
                    _ => EffectKind::Arrow(callout),
                }
            }
            EffectKind::Progress(_) => EffectKind::Progress(Progress {
                top: n[0],
                colour: Paint::from_numbers(&n[1..4]),
            }),
            EffectKind::Timer(_) => EffectKind::Timer(Timer {
                x: n[0],
                y: n[1],
                size: n[2],
                count_up: n[3],
                colour: Paint::from_numbers(&n[4..7]),
            }),
            EffectKind::Wave(_) | EffectKind::Haze(_) | EffectKind::Frost(_) | EffectKind::Drift(_) => {
                let flow = Flow {
                    amount: n[0],
                    size: n[1],
                    speed: n[2],
                };
                match self {
                    EffectKind::Wave(_) => EffectKind::Wave(flow),
                    EffectKind::Haze(_) => EffectKind::Haze(flow),
                    EffectKind::Frost(_) => EffectKind::Frost(flow),
                    _ => EffectKind::Drift(flow),
                }
            }
            EffectKind::Ripple(_) => EffectKind::Ripple(Ripple {
                amount: n[0],
                size: n[1],
                speed: n[2],
                x: n[3],
                y: n[4],
            }),
            EffectKind::Swirl(_) | EffectKind::Bulge(_) => {
                let twist = Twist {
                    amount: n[0],
                    radius: n[1],
                    x: n[2],
                    y: n[3],
                };
                match self {
                    EffectKind::Swirl(_) => EffectKind::Swirl(twist),
                    _ => EffectKind::Bulge(twist),
                }
            }
            EffectKind::Strobe(_) => EffectKind::Strobe(Strobe {
                amount: n[0],
                rate: n[1],
            }),
            EffectKind::Echo(_) => EffectKind::Echo(Echo {
                amount: n[0],
                copies: n[1],
                delay: n[2],
                trails: n[3],
            }),
        }
    }

    /// Where its box's settings are among its numbers, if it has a box.
    pub fn spot_numbers(&self) -> Option<std::ops::Range<usize>> {
        matches!(self, EffectKind::Blur(_) | EffectKind::Pixelate(_)).then_some(1..5)
    }

    /// Whether its settings are within what the interface offers.
    pub fn check(&self) -> diag::Result<()> {
        match self {
            EffectKind::Vignette(v) => shares("Vignette", &[v.amount, v.size, v.softness]),
            EffectKind::Grain(g) => shares("Film grain", &[g.amount, g.size]),
            EffectKind::Sharpen(s) => shares("Sharpen", &[s.amount, s.radius]),
            EffectKind::Glow(g) => shares("Glow", &[g.amount, g.threshold, g.radius]),
            EffectKind::Blur(b) => shares("Blur", &[b.radius]).and_then(|()| b.spot.check("Blur")),
            EffectKind::Pixelate(p) => shares("Pixelate", &[p.size]).and_then(|()| p.spot.check("Pixelate")),
            EffectKind::Zoom(z) => shares("Zoom to a point", &[z.amount, z.x, z.y, z.sharpen]),
            EffectKind::Shake(s) => shares("Shake", &[s.amount, s.speed]),
            EffectKind::Pan(p) => shares("Smooth pan", &[p.from_x, p.from_y, p.to_x, p.to_y, p.zoom]),
            EffectKind::Stabilise(s) => shares("Stabilise", &[s.smoothing, s.zoom, s.x, s.y]),
            EffectKind::Mirror(m) => shares("Mirror", &[m.across, m.down]),
            EffectKind::Corners(c) => shares("Rounded corners", &[c.radius]),
            EffectKind::Outline(o) => shares("Outline", &[o.width]).and_then(|()| o.colour.check("Outline")),
            EffectKind::Shadow(s) => shares("Drop shadow", &[s.amount, s.softness, s.distance, s.direction])
                .and_then(|()| s.colour.check("Drop shadow")),
            EffectKind::Key(k) => shares("Chroma key", &[k.tolerance, k.softness, k.spill])
                .and_then(|()| k.colour.check("Chroma key")),
            EffectKind::Letterbox(l) => shares("Letterbox", &[l.shape]),
            EffectKind::Mono(a) | EffectKind::Sepia(a) | EffectKind::Invert(a) => {
                shares(self.name(), &[a.amount])
            }
            EffectKind::Duotone(d) => shares("Duotone", &[d.amount])
                .and_then(|()| d.shadows.check("Duotone"))
                .and_then(|()| d.highlights.check("Duotone")),
            EffectKind::Split(s) => shares("Chromatic aberration", &[s.amount, s.direction]),
            EffectKind::Smear(s) => shares("Directional blur", &[s.amount, s.direction]),
            EffectKind::Radial(r) => shares("Radial blur", &[r.amount, r.x, r.y]),
            EffectKind::Glitch(g) => shares("Glitch", &[g.amount, g.often]),
            EffectKind::Lens(l) => shares("Lens distortion", &[l.bend]),
            EffectKind::Tile(t) => shares("Mosaic", &[t.count]),
            EffectKind::Kaleidoscope(k) => shares("Kaleidoscope", &[k.segments, k.turn]),
            EffectKind::Posterise(p) => shares("Posterise", &[p.levels]),
            EffectKind::Halftone(h) => shares("Halftone", &[h.size, h.amount]),
            EffectKind::Scanlines(s) => shares("Scanlines", &[s.amount, s.size]),
            EffectKind::Leak(l) => {
                shares("Light leak", &[l.amount, l.speed]).and_then(|()| l.colour.check("Light leak"))
            }
            EffectKind::Flare(f) => shares("Lens flare", &[f.amount, f.x, f.y]),
            EffectKind::Speed(s) => shares("Speed lines", &[s.amount, s.x, s.y]),
            EffectKind::Impact(i) => shares("Impact frame", &[i.threshold, i.invert]),
            EffectKind::Motion(m) => shares("Motion blur", &[m.shutter]),
            EffectKind::Flash(f) => {
                shares("Hit flash", &[f.amount, f.length]).and_then(|()| f.colour.check("Hit flash"))
            }
            EffectKind::Rewind(r) => shares("Rewind", &[r.amount, r.stamp]),
            EffectKind::Backdrop(b) => shares("Blurred background", &[b.blur, b.dim]),
            EffectKind::Pulse(p) => shares("Beat pulse", &[p.zoom, p.flash, p.beat]),
            EffectKind::OldFilm(f) => shares("Old film", &[f.amount, f.wear, f.flicker]),
            EffectKind::Tape(t) => shares("Video tape", &[t.amount, t.bleed]),
            EffectKind::Crt(c) => shares("CRT screen", &[c.amount, c.curve]),
            EffectKind::Cartoon(c) => shares("Cartoon", &[c.amount, c.ink]),
            EffectKind::Neon(n) => shares("Neon edges", &[n.amount, n.width]),
            EffectKind::Thermal(a) => shares("Thermal", &[a.amount]),
            EffectKind::Night(a) => shares("Night vision", &[a.amount]),
            EffectKind::Gradient(g) => shares("Gradient map", &[g.amount])
                .and_then(|()| g.shadows.check("Gradient map"))
                .and_then(|()| g.middle.check("Gradient map"))
                .and_then(|()| g.highlights.check("Gradient map")),
            EffectKind::Pop(p) => shares("Colour pop", &[p.amount, p.hue, p.width]),
            EffectKind::Snow(p)
            | EffectKind::Rain(p)
            | EffectKind::Confetti(p)
            | EffectKind::Sparks(p)
            | EffectKind::Embers(p)
            | EffectKind::Dust(p) => shares(self.name(), &[p.amount, p.speed]),
            EffectKind::Dirt(a) => shares("Lens dirt", &[a.amount]),
            EffectKind::Rays(r) => shares("Light rays", &[r.amount, r.x, r.y]),
            EffectKind::Ring(c) | EffectKind::Frame(c) | EffectKind::Arrow(c) => {
                shares(self.name(), &[c.x, c.y, c.size]).and_then(|()| c.colour.check(self.name()))
            }
            EffectKind::Progress(b) => {
                shares("Progress bar", &[b.top]).and_then(|()| b.colour.check("Progress bar"))
            }
            EffectKind::Timer(t) => {
                shares("Timer", &[t.x, t.y, t.size, t.count_up]).and_then(|()| t.colour.check("Timer"))
            }
            EffectKind::Wave(f) | EffectKind::Haze(f) | EffectKind::Frost(f) | EffectKind::Drift(f) => {
                shares(self.name(), &[f.amount, f.size, f.speed])
            }
            EffectKind::Ripple(r) => shares("Ripple", &[r.amount, r.size, r.speed, r.x, r.y]),
            EffectKind::Swirl(t) | EffectKind::Bulge(t) => {
                shares(self.name(), &[t.amount, t.radius, t.x, t.y])
            }
            EffectKind::Strobe(s) => shares("Strobe", &[s.amount, s.rate]),
            EffectKind::Echo(e) => shares("Echo and trails", &[e.amount, e.copies, e.delay, e.trails]),
        }
    }
}

/// Darkens the picture towards its edges, in an ellipse of its shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Vignette {
    /// How dark the edges go: 0 (not at all) to [`ONE`] (black).
    pub amount: i32,
    /// Where darkening starts, from the middle: 0 (at once) to [`ONE`]
    /// (at the edges' middles), as a share of the way to an edge.
    pub size: i32,
    /// How far past `size` it takes to reach full darkness: from a hard
    /// edge (0) to [`ONE`].
    pub softness: i32,
}

impl Vignette {
    pub const USUAL: Vignette = Vignette {
        amount: ONE / 2,
        size: ONE * 6 / 10,
        softness: ONE / 2,
    };
}

/// Brightness noise like film's, new every frame, strongest in the middle
/// tones.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Grain {
    /// How strong: 0 to [`ONE`].
    pub amount: i32,
    /// How coarse: 0 (fine, a pixel of 1080 lines) to [`ONE`] (four).
    pub size: i32,
}

impl Grain {
    pub const USUAL: Grain = Grain {
        amount: ONE * 3 / 10,
        size: ONE * 3 / 10,
    };
}

/// Crisper detail: the picture pushed away from a slight blur of itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sharpen {
    /// How much: 0 to [`ONE`].
    pub amount: i32,
    /// How fine the detail it works on: 0 (half a pixel of 1080 lines) to
    /// [`ONE`] (three).
    pub radius: i32,
}

impl Sharpen {
    pub const USUAL: Sharpen = Sharpen {
        amount: ONE * 4 / 10,
        radius: ONE * 3 / 10,
    };
}

/// Bright parts spill a soft light around them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Glow {
    /// How strong: 0 to [`ONE`].
    pub amount: i32,
    /// How bright a part must be to glow: 0 (everything) to [`ONE`]
    /// (white only).
    pub threshold: i32,
    /// How far the light spreads: 0 (two pixels of 1080 lines) to [`ONE`]
    /// (sixty).
    pub radius: i32,
}

impl Glow {
    pub const USUAL: Glow = Glow {
        amount: ONE / 2,
        threshold: ONE * 6 / 10,
        radius: ONE * 4 / 10,
    };
}

/// Softens the picture, or a box in it (names and chat to hide).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Blur {
    /// How soft: 0 (two pixels of 1080 lines) to [`ONE`] (a hundred and
    /// twenty).
    pub radius: i32,
    pub spot: Spot,
}

impl Blur {
    pub const USUAL: Blur = Blur {
        radius: ONE * 4 / 10,
        spot: Spot::WHOLE,
    };
}

/// Big square blocks over the picture, or a box in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pixelate {
    /// How big the blocks: 0 (four pixels of 1080 lines) to [`ONE`] (a
    /// hundred).
    pub size: i32,
    pub spot: Spot,
}

impl Pixelate {
    pub const USUAL: Pixelate = Pixelate {
        size: ONE * 3 / 10,
        spot: Spot::WHOLE,
    };
}

/// Moves in on a point of the picture over the clip's length, easing in
/// and out, inside the clip's own frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Zoom {
    /// How far in by the clip's end: 0 (not at all) to [`ONE`] (three times).
    pub amount: i32,
    /// The point moved in on, which stays where it is: shares of the
    /// picture's width and height.
    pub x: i32,
    pub y: i32,
    /// How much detail is brought back as it zooms in (format 44): 0 (none)
    /// to [`ONE`]; it grows with how far in the picture is, so the start
    /// of the clip is left as it is.
    #[serde(default, skip_serializing_if = "crate::defaults::is_default")]
    pub sharpen: i32,
}

impl Zoom {
    pub const USUAL: Zoom = Zoom {
        amount: ONE / 4,
        x: ONE / 2,
        y: ONE / 2,
        sharpen: 0,
    };
}

/// A camera shake: the picture wanders and tilts a little, smoothly,
/// enlarged just enough that its edges stay out of sight.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shake {
    /// How much: 0 to [`ONE`].
    pub amount: i32,
    /// How fast: 0 (slow drift) to [`ONE`] (jitter).
    pub speed: i32,
}

impl Shake {
    pub const USUAL: Shake = Shake {
        amount: ONE * 3 / 10,
        speed: ONE / 2,
    };
}

/// A steadier picture: the view follows the camera's movement smoothed
/// out, enlarged so its edges stay out of sight. The correction comes from
/// analysing the clip (format 27): keyframes on `x` and `y`, the view's
/// middle at each frame, and the `zoom` that leaves room for them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stabilise {
    /// How smooth the camera's path is made: 0 (only jitter taken out) to
    /// [`ONE`] (nearly still). Used when the clip is analysed.
    pub smoothing: i32,
    /// How far in: 0 (not at all) to [`ONE`] (half as large again).
    pub zoom: i32,
    /// Where the view's middle is: shares of the picture's width and
    /// height, the middle at a half. Keyed by the analysis.
    pub x: i32,
    pub y: i32,
}

impl Stabilise {
    pub const USUAL: Stabilise = Stabilise {
        smoothing: ONE / 2,
        zoom: ONE / 10,
        x: ONE / 2,
        y: ONE / 2,
    };

    /// Settings `x` and `y`'s place among its numbers.
    pub const MIDDLE: usize = 2;
}

/// The view slides from one part of the picture to another over the
/// clip's length, easing in and out, enlarged so there is room to move.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pan {
    /// Where the view's middle starts and ends: shares of the picture's
    /// width and height.
    pub from_x: i32,
    pub from_y: i32,
    pub to_x: i32,
    pub to_y: i32,
    /// How far in: 0 (not at all: nothing to move over) to [`ONE`] (twice).
    pub zoom: i32,
}

impl Pan {
    pub const USUAL: Pan = Pan {
        from_x: ONE * 3 / 10,
        from_y: ONE / 2,
        to_x: ONE * 7 / 10,
        to_y: ONE / 2,
        zoom: ONE * 3 / 10,
    };
}

/// The picture turned over, as in a mirror: left for right, top for
/// bottom, or both. Each is on from a half up, so a keyframe flips it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mirror {
    /// Left and right swapped: on at [`ONE`], off at 0.
    pub across: i32,
    /// Top and bottom swapped.
    pub down: i32,
}

impl Mirror {
    pub const USUAL: Mirror = Mirror { across: ONE, down: 0 };

    pub fn is_across(&self) -> bool {
        self.across >= ONE / 2
    }

    pub fn is_down(&self) -> bool {
        self.down >= ONE / 2
    }
}

/// The picture's corners rounded off, see-through outside the curve: a
/// facecam in a soft frame, or a circle when the picture is square.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Corners {
    /// How round: 0 (square) to [`ONE`] (half the shorter side: the ends
    /// fully round).
    pub radius: i32,
}

impl Corners {
    pub const USUAL: Corners = Corners { radius: ONE * 2 / 10 };
}

/// A colour an effect paints with: red, green and blue as shown on screen,
/// each 0 to [`ONE`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Paint {
    pub red: i32,
    pub green: i32,
    pub blue: i32,
}

impl Paint {
    pub const BLACK: Paint = Paint {
        red: 0,
        green: 0,
        blue: 0,
    };
    pub const WHITE: Paint = Paint {
        red: ONE,
        green: ONE,
        blue: ONE,
    };

    /// From 8-bit red, green and blue.
    pub fn from_rgb(rgb: [u8; 3]) -> Paint {
        let share = |v: u8| ((i64::from(v) * i64::from(ONE) + 127) / 255) as i32;
        Paint {
            red: share(rgb[0]),
            green: share(rgb[1]),
            blue: share(rgb[2]),
        }
    }

    /// As 8-bit red, green and blue.
    pub fn rgb(&self) -> [u8; 3] {
        let byte = |v: i32| ((i64::from(v.clamp(0, ONE)) * 255 + i64::from(ONE / 2)) / i64::from(ONE)) as u8;
        [byte(self.red), byte(self.green), byte(self.blue)]
    }

    fn from_numbers(n: &[i32]) -> Paint {
        let at = |i: usize| n.get(i).copied().unwrap_or(0);
        Paint {
            red: at(0),
            green: at(1),
            blue: at(2),
        }
    }

    fn check(&self, effect: &str) -> diag::Result<()> {
        shares(effect, &[self.red, self.green, self.blue])
    }
}

/// A line of colour around the picture's edge, outside it: it follows the
/// rounded corners and anything else see-through.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Outline {
    /// How thick: 0 (one pixel of 1080 lines) to [`ONE`] (forty).
    pub width: i32,
    pub colour: Paint,
}

impl Outline {
    pub const USUAL: Outline = Outline {
        width: ONE * 15 / 100,
        colour: Paint::WHITE,
    };
}

/// A soft shadow cast behind the picture, onto what is below it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shadow {
    /// How dark: 0 (not at all) to [`ONE`] (the colour itself).
    pub amount: i32,
    /// How soft its edge: 0 (sharp) to [`ONE`] (sixty pixels of 1080 lines).
    pub softness: i32,
    /// How far it falls from the picture: 0 to [`ONE`] (a hundred pixels).
    pub distance: i32,
    /// Which way it falls: 0 to [`ONE`] is once round clockwise from the
    /// right (a quarter is straight down).
    pub direction: i32,
    pub colour: Paint,
}

impl Shadow {
    pub const USUAL: Shadow = Shadow {
        amount: ONE * 7 / 10,
        softness: ONE / 4,
        distance: ONE / 5,
        direction: ONE / 8,
        colour: Paint::BLACK,
    };
}

/// A colour (a green or blue screen) made see-through, and its colour
/// taken off what spills onto the rest. Colours are compared by hue and
/// strength, not brightness, so the screen's shadows go too.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Key {
    /// How far from the screen's colour still goes: 0 (only the colour
    /// itself) to [`ONE`] (much of its side of the colour wheel).
    pub tolerance: i32,
    /// How gradually the edge goes from see-through to solid: 0 (hard) to
    /// [`ONE`].
    pub softness: i32,
    /// How much of the screen's colour is taken off what stays (green on
    /// hair and edges): 0 to [`ONE`] (all of it).
    pub spill: i32,
    /// The screen's colour.
    pub colour: Paint,
}

impl Key {
    pub const USUAL: Key = Key {
        tolerance: ONE * 4 / 10,
        softness: ONE * 3 / 10,
        spill: ONE / 2,
        // A lit green screen as a camera records it: 40, 180, 70.
        colour: Paint {
            red: 156_863,
            green: 705_882,
            blue: 274_510,
        },
    };
}

/// Black bars that give the picture another shape: above and below for a
/// wider one, at the sides for a narrower one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Letterbox {
    /// The shape left between the bars: 0 (square, 1 : 1) to [`ONE`]
    /// (three times as wide as tall).
    pub shape: i32,
}

impl Letterbox {
    /// 2.39 : 1, the wide cinema shape.
    pub const USUAL: Letterbox = Letterbox { shape: 695_000 };

    /// How many times as wide as tall the shape is.
    pub fn width_per_height(&self) -> f64 {
        1.0 + 2.0 * f64::from(self.shape.clamp(0, ONE)) / f64::from(ONE)
    }
}

/// An effect with one setting, how much of it: black and white, sepia,
/// invert.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Amount {
    /// 0 (the picture as it was) to [`ONE`] (all the way).
    pub amount: i32,
}

impl Amount {
    pub const WHOLLY: Amount = Amount { amount: ONE };
}

/// The picture's brightness in two colours: its shadows in one, its
/// highlights in the other, and the tones between mixed from them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Duotone {
    /// 0 (the picture as it was) to [`ONE`] (only the two colours).
    pub amount: i32,
    pub shadows: Paint,
    pub highlights: Paint,
}

impl Duotone {
    /// Deep purple shadows, warm orange highlights.
    pub const USUAL: Duotone = Duotone {
        amount: ONE,
        shadows: Paint {
            red: 156_863,
            green: 78_431,
            blue: 431_373,
        },
        highlights: Paint {
            red: ONE,
            green: 666_667,
            blue: 235_294,
        },
    };
}

/// Red and blue drawn apart from green, as a cheap lens does at its edges:
/// a chromatic aberration, or an RGB split.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Split {
    /// How far apart: 0 to [`ONE`] (twenty pixels of 1080 lines each way).
    pub amount: i32,
    /// Which way red goes (blue the other): 0 to [`ONE`] once round
    /// clockwise from the right.
    pub direction: i32,
}

impl Split {
    pub const USUAL: Split = Split {
        amount: ONE / 4,
        direction: 0,
    };
}

/// The picture smeared along one direction, as something moving fast.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Smear {
    /// How far: 0 to [`ONE`] (a hundred and twenty pixels of 1080 lines).
    pub amount: i32,
    /// Which way: 0 to [`ONE`] once round clockwise from the right (a
    /// half is the same as none: a smear goes both ways).
    pub direction: i32,
}

impl Smear {
    pub const USUAL: Smear = Smear {
        amount: ONE * 3 / 10,
        direction: 0,
    };
}

/// The picture smeared towards a point, as when zooming in fast.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Radial {
    /// How far: 0 to [`ONE`] (half the way to the point).
    pub amount: i32,
    /// The point: shares of the picture's width and height.
    pub x: i32,
    pub y: i32,
}

impl Radial {
    pub const USUAL: Radial = Radial {
        amount: ONE * 3 / 10,
        x: ONE / 2,
        y: ONE / 2,
    };
}

/// Bands of the picture torn sideways with their colours apart, new every
/// frame, as a broken signal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Glitch {
    /// How hard: 0 to [`ONE`].
    pub amount: i32,
    /// How often frames and bands glitch: 0 (now and then) to [`ONE`]
    /// (always).
    pub often: i32,
}

impl Glitch {
    pub const USUAL: Glitch = Glitch {
        amount: ONE / 2,
        often: ONE * 4 / 10,
    };
}

/// The picture bent as through a lens: bulging out from the middle (a
/// fisheye) or pinched in towards it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lens {
    /// How it bends: 0 (pinched in all the way) to [`ONE`] (bulging all the
    /// way); a half is straight.
    pub bend: i32,
}

impl Lens {
    /// Bulging halfway: a fisheye.
    pub const USUAL: Lens = Lens { bend: ONE * 3 / 4 };

    /// The bend from -1 (pinched) to 1 (bulging), 0 straight.
    pub fn signed(&self) -> f64 {
        f64::from(self.bend.clamp(0, ONE)) / f64::from(ONE) * 2.0 - 1.0
    }
}

/// The picture repeated in a grid, smaller.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tile {
    /// How many across and down: 0 (one) to [`ONE`] (eight), in whole steps.
    pub count: i32,
}

impl Tile {
    /// Three by three.
    pub const USUAL: Tile = Tile { count: ONE * 2 / 7 };

    /// How many across and down, 1 to 8.
    pub fn across(&self) -> u32 {
        let share = f64::from(self.count.clamp(0, ONE)) / f64::from(ONE);
        (1.0 + (share * 7.0).round()) as u32
    }
}

/// The picture mirrored round its middle in wedges, as in a kaleidoscope.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Kaleidoscope {
    /// How many wedges: 0 (two) to [`ONE`] (sixteen), in even numbers.
    pub segments: i32,
    /// How far the pattern is turned: 0 to [`ONE`] once round.
    pub turn: i32,
}

impl Kaleidoscope {
    /// Six wedges.
    pub const USUAL: Kaleidoscope = Kaleidoscope {
        segments: ONE * 2 / 7,
        turn: 0,
    };

    /// How many wedges, an even number from 2 to 16.
    pub fn wedges(&self) -> u32 {
        let share = f64::from(self.segments.clamp(0, ONE)) / f64::from(ONE);
        2 * (1 + (share * 7.0).round() as u32)
    }
}

/// Few shades of each colour, in flat bands, as a poster printed in few
/// inks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Posterise {
    /// How many shades of each of red, green and blue: 0 (two) to [`ONE`]
    /// (sixteen), in whole steps.
    pub levels: i32,
}

impl Posterise {
    /// Four shades.
    pub const USUAL: Posterise = Posterise { levels: ONE / 7 };

    /// How many shades, 2 to 16.
    pub fn shades(&self) -> u32 {
        let share = f64::from(self.levels.clamp(0, ONE)) / f64::from(ONE);
        2 + (share * 14.0).round() as u32
    }
}

/// The picture as dots of its own colours on black, larger where it is
/// brighter, as printed in a comic.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Halftone {
    /// How far apart the dots are: 0 (four pixels of 1080 lines) to
    /// [`ONE`] (forty).
    pub size: i32,
    /// 0 (the picture as it was) to [`ONE`] (only the dots).
    pub amount: i32,
}

impl Halftone {
    pub const USUAL: Halftone = Halftone {
        size: ONE / 4,
        amount: ONE,
    };
}

/// Dark lines across the picture, as on an old tube screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Scanlines {
    /// How dark the lines: 0 to [`ONE`] (black).
    pub amount: i32,
    /// How far apart: 0 (two pixels of 1080 lines) to [`ONE`] (twelve).
    pub size: i32,
}

impl Scanlines {
    pub const USUAL: Scanlines = Scanlines {
        amount: ONE * 4 / 10,
        size: ONE / 5,
    };
}

/// Soft warm light spilling in from the picture's edges and drifting
/// across it, as light leaking into a film camera.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Leak {
    /// How bright: 0 to [`ONE`].
    pub amount: i32,
    /// How fast it drifts: 0 (still) to [`ONE`] (once across in about two
    /// seconds).
    pub speed: i32,
    pub colour: Paint,
}

impl Leak {
    pub const USUAL: Leak = Leak {
        amount: ONE / 2,
        speed: ONE / 5,
        // A warm orange: 255, 140, 60.
        colour: Paint {
            red: ONE,
            green: 549_020,
            blue: 235_294,
        },
    };
}

/// A bright light in the picture with a streak and a line of rings through
/// the middle, as a camera lens catches the sun.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Flare {
    /// How bright: 0 to [`ONE`].
    pub amount: i32,
    /// Where the light is: shares of the picture's width and height.
    pub x: i32,
    pub y: i32,
}

impl Flare {
    pub const USUAL: Flare = Flare {
        amount: ONE * 6 / 10,
        x: ONE * 3 / 10,
        y: ONE / 4,
    };
}

/// White streaks rushing in from the edges towards a point, new every
/// frame, as in an animated action scene.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Speed {
    /// How many and how far in: 0 to [`ONE`].
    pub amount: i32,
    /// The point they rush towards: shares of the picture's width and
    /// height.
    pub x: i32,
    pub y: i32,
}

impl Speed {
    pub const USUAL: Speed = Speed {
        amount: ONE / 2,
        x: ONE / 2,
        y: ONE / 2,
    };
}

/// The picture in stark black and white for a frame or two, as the instant
/// of a hit in an animated fight.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Impact {
    /// The brightness, as shown, above which it is white: 0 to [`ONE`].
    pub threshold: i32,
    /// Black and white swapped: on at [`ONE`], off at 0.
    pub invert: i32,
}

impl Impact {
    pub const USUAL: Impact = Impact {
        threshold: ONE / 2,
        invert: ONE,
    };

    pub fn is_inverted(&self) -> bool {
        self.invert >= ONE / 2
    }
}

/// The picture smeared along the way it moves while the shutter is open,
/// as a camera films fast movement: moves of its look (keyframes of its
/// place, size and turn) and of the motion effects before it in the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Motion {
    /// How long the shutter is open: 0 (sharp) to [`ONE`] (all of a frame
    /// at 25 frames a second, a 360-degree shutter).
    pub shutter: i32,
}

impl Motion {
    pub const USUAL: Motion = Motion { shutter: ONE / 2 };

    /// How long the shutter is open, in seconds.
    pub fn open_seconds(&self) -> f64 {
        f64::from(self.shutter.clamp(0, ONE)) / f64::from(ONE) / 25.0
    }
}

/// A flash of colour over the picture at the clip's start, fading out, as
/// a hit lands (format 50).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Flash {
    /// How strong at its start: 0 to [`ONE`] (the colour alone).
    pub amount: i32,
    /// How long it takes to fade out: 0 to [`ONE`] (a second).
    pub length: i32,
    pub colour: Paint,
}

impl Flash {
    pub const USUAL: Flash = Flash {
        amount: ONE * 8 / 10,
        length: ONE * 15 / 100,
        colour: Paint::WHITE,
    };

    /// How strong it is `since` seconds into the clip: its amount at the
    /// start, down in a straight line to none at its length. With no
    /// length it shows on the clip's first frame alone.
    pub fn strength(&self, since: f64) -> f64 {
        let amount = f64::from(self.amount.clamp(0, ONE)) / f64::from(ONE);
        let length = (f64::from(self.length.clamp(0, ONE)) / f64::from(ONE)).max(0.001);
        if !(0.0..length).contains(&since) {
            return 0.0;
        }
        amount * (1.0 - since / length)
    }
}

/// The picture as a tape being rewound: lines jittering sideways, a band
/// of noise rolling up, colours apart and faded, and a ◀◀ in the corner
/// (format 50).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rewind {
    /// How strong: 0 to [`ONE`].
    pub amount: i32,
    /// The ◀◀ in the top left corner: on at [`ONE`], off at 0.
    pub stamp: i32,
}

impl Rewind {
    pub const USUAL: Rewind = Rewind {
        amount: ONE * 6 / 10,
        stamp: ONE,
    };

    pub fn has_stamp(&self) -> bool {
        self.stamp >= ONE / 2
    }
}

/// The frame around a picture that doesn't fill it filled with a copy of
/// the picture enlarged to cover the frame, blurred and darkened: a wide
/// recording in a tall frame with no black bars (format 51).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Backdrop {
    /// How blurred: 0 to [`ONE`] (very).
    pub blur: i32,
    /// How much darker than the picture: 0 to [`ONE`] (black).
    pub dim: i32,
}

impl Backdrop {
    pub const USUAL: Backdrop = Backdrop {
        blur: ONE * 6 / 10,
        dim: ONE / 4,
    };
}

/// A punch in and a flash on every beat of the music (format 52). Where
/// the beats are is its Beat setting's keyframes: all of it on each beat,
/// dying away to none (set by "Find the beats", or by hand).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pulse {
    /// How far in it punches on a beat: 0 to [`ONE`] (a quarter larger).
    pub zoom: i32,
    /// How bright it flashes on a beat: 0 to [`ONE`] (white).
    pub flash: i32,
    /// How much of a beat there is now: 0 to [`ONE`], keyframed.
    pub beat: i32,
}

impl Pulse {
    pub const USUAL: Pulse = Pulse {
        zoom: ONE * 4 / 10,
        flash: ONE / 5,
        beat: 0,
    };

    /// Which setting the beats are keyframed on.
    pub const BEAT: usize = 2;

    /// How long a beat takes to die away: a fifth of a second, or less
    /// when beats come closer than that, in seconds.
    pub fn fall(spacing: f64) -> f64 {
        (spacing * 0.6).min(0.2)
    }
}

/// The picture as an old film: faded warm, flickering, the frame weaving a
/// little, with scratches and dust (format 54).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct OldFilm {
    /// How old: 0 to [`ONE`].
    pub amount: i32,
    /// How many scratches and specks of dust: 0 to [`ONE`].
    pub wear: i32,
    /// How much its brightness flickers: 0 to [`ONE`].
    pub flicker: i32,
}

impl OldFilm {
    pub const USUAL: OldFilm = OldFilm {
        amount: ONE * 8 / 10,
        wear: ONE / 2,
        flicker: ONE / 2,
    };
}

/// The picture as a video tape: its colour smeared sideways and soft,
/// lines wobbling, a band of noise along the bottom (format 54).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tape {
    /// How worn: 0 to [`ONE`].
    pub amount: i32,
    /// How far its colour smears: 0 to [`ONE`].
    pub bleed: i32,
}

impl Tape {
    pub const USUAL: Tape = Tape {
        amount: ONE * 7 / 10,
        bleed: ONE / 2,
    };
}

/// The picture on an old CRT screen: bulging glass, scanlines and a grid
/// of red, green and blue, dark corners and a faint rolling bar (format
/// 54).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Crt {
    /// How strong: 0 to [`ONE`].
    pub amount: i32,
    /// How much the glass bulges: 0 (flat) to [`ONE`].
    pub curve: i32,
}

impl Crt {
    pub const USUAL: Crt = Crt {
        amount: ONE * 7 / 10,
        curve: ONE / 2,
    };
}

/// The picture as a cartoon: flat bands of colour with dark ink along its
/// edges (format 55).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cartoon {
    /// How much: 0 to [`ONE`].
    pub amount: i32,
    /// How thick the ink lines are: 0 to [`ONE`].
    pub ink: i32,
}

impl Cartoon {
    pub const USUAL: Cartoon = Cartoon {
        amount: ONE,
        ink: ONE * 3 / 10,
    };
}

/// The picture's edges glowing in their own colours on black, as neon
/// tubes (format 55).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Neon {
    /// How much: 0 to [`ONE`].
    pub amount: i32,
    /// How wide the glowing lines are: 0 to [`ONE`].
    pub width: i32,
}

impl Neon {
    pub const USUAL: Neon = Neon {
        amount: ONE,
        width: ONE * 3 / 10,
    };
}

/// The picture's brightness in three colours, from its shadows through
/// its middle tones to its highlights (format 55).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Gradient {
    /// 0 (the picture as it was) to [`ONE`] (only the colours).
    pub amount: i32,
    pub shadows: Paint,
    pub middle: Paint,
    pub highlights: Paint,
}

impl Gradient {
    /// Deep blue shadows, magenta middle tones, golden highlights.
    pub const USUAL: Gradient = Gradient {
        amount: ONE,
        shadows: Paint {
            red: 39_216,
            green: 31_373,
            blue: 235_294,
        },
        middle: Paint {
            red: 862_745,
            green: 156_863,
            blue: 470_588,
        },
        highlights: Paint {
            red: ONE,
            green: 862_745,
            blue: 431_373,
        },
    };
}

/// The picture grey but for one colour, which stays (format 55).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pop {
    /// How much grey: 0 to [`ONE`].
    pub amount: i32,
    /// The colour kept, as its hue: 0 (red) round to [`ONE`].
    pub hue: i32,
    /// How many hues either side of it are kept: 0 to [`ONE`] (a quarter of
    /// the way round).
    pub width: i32,
}

impl Pop {
    pub const USUAL: Pop = Pop {
        amount: ONE,
        hue: 0,
        width: ONE / 3,
    };
}

/// Particles over the picture: snow, rain, confetti, sparks, embers or
/// dust, by its kind (format 60).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Particles {
    /// How many: 0 to [`ONE`].
    pub amount: i32,
    /// How fast they move: 0 to [`ONE`].
    pub speed: i32,
}

impl Particles {
    pub const USUAL: Particles = Particles {
        amount: ONE / 2,
        speed: ONE / 2,
    };
}

/// Rays of light streaming out from the bright parts of the picture round
/// a point, as sunlight through trees (format 60).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rays {
    /// How bright: 0 to [`ONE`].
    pub amount: i32,
    /// Where the light comes from: shares of the picture's width and height.
    pub x: i32,
    pub y: i32,
}

impl Rays {
    pub const USUAL: Rays = Rays {
        amount: ONE / 2,
        x: ONE / 2,
        y: ONE / 5,
    };
}

/// A callout drawn on over the picture's first half second: a ring, a box
/// or an arrow by its kind, pointing at a place (format 61).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Callout {
    /// Where it points: shares of the picture's width and height.
    pub x: i32,
    pub y: i32,
    /// How large: 0 to [`ONE`] (the picture's height).
    pub size: i32,
    pub colour: Paint,
}

impl Callout {
    pub const USUAL: Callout = Callout {
        x: ONE / 2,
        y: ONE / 2,
        size: ONE / 4,
        // A strong red: 235, 40, 50.
        colour: Paint {
            red: 921_569,
            green: 156_863,
            blue: 196_078,
        },
    };
}

/// A bar along the bottom (or top) filling up over the clip (format 61).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Progress {
    /// Along the top: on at [`ONE`], off (the bottom) at 0.
    pub top: i32,
    pub colour: Paint,
}

impl Progress {
    pub const USUAL: Progress = Progress {
        top: 0,
        colour: Paint::WHITE,
    };
}

/// A digital clock counting down to the clip's end, or up from its start
/// (format 61).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Timer {
    /// Where its middle is: shares of the picture's width and height.
    pub x: i32,
    pub y: i32,
    /// How tall: 0 to [`ONE`] (the picture's height).
    pub size: i32,
    /// Counting up from the start: on at [`ONE`]; down to the end at 0.
    pub count_up: i32,
    pub colour: Paint,
}

impl Timer {
    pub const USUAL: Timer = Timer {
        x: ONE / 2,
        y: ONE / 10,
        size: ONE / 10,
        count_up: 0,
        colour: Paint::WHITE,
    };
}

/// The picture pushed about as it flows: in waves, shimmering as over hot
/// ground, through frosted glass or drifting (format 63), by its kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Flow {
    /// How far: 0 to [`ONE`].
    pub amount: i32,
    /// How large its waves or grains: 0 (fine) to [`ONE`] (large).
    pub size: i32,
    /// How fast it moves: 0 (still) to [`ONE`].
    pub speed: i32,
}

impl Flow {
    pub const USUAL: Flow = Flow {
        amount: ONE / 2,
        size: ONE / 2,
        speed: ONE / 2,
    };
}

/// Rings spreading out from a point, as on water (format 63).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ripple {
    /// How far: 0 to [`ONE`].
    pub amount: i32,
    /// How far apart the rings: 0 (close) to [`ONE`] (far).
    pub size: i32,
    /// How fast they spread: 0 (still) to [`ONE`].
    pub speed: i32,
    /// Where they start: shares of the picture's width and height.
    pub x: i32,
    pub y: i32,
}

impl Ripple {
    pub const USUAL: Ripple = Ripple {
        amount: ONE / 2,
        size: ONE / 2,
        speed: ONE / 2,
        x: ONE / 2,
        y: ONE / 2,
    };
}

/// The picture turned round a point (a swirl) or swollen out from it and
/// drawn in towards it (bulge and pinch), most at the point and none past
/// its radius (format 63).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Twist {
    /// How much: 0 (all the way one way: anticlockwise, or pinched) to
    /// [`ONE`] (all the way the other: clockwise, or bulging); a half is
    /// nothing.
    pub amount: i32,
    /// How far from the point it reaches: 0 to [`ONE`] (the picture's
    /// height).
    pub radius: i32,
    /// The point: shares of the picture's width and height.
    pub x: i32,
    pub y: i32,
}

impl Twist {
    pub const USUAL: Twist = Twist {
        amount: ONE * 3 / 4,
        radius: ONE / 2,
        x: ONE / 2,
        y: ONE / 2,
    };

    /// The amount from -1 to 1, 0 nothing.
    pub fn signed(&self) -> f64 {
        f64::from(self.amount.clamp(0, ONE)) / f64::from(ONE) * 2.0 - 1.0
    }
}

/// The picture flashing dark and back, as under a strobe light (format 63).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Strobe {
    /// How dark it goes: 0 to [`ONE`] (black).
    pub amount: i32,
    /// How many flashes a second: 0 (one) to [`ONE`] (fifteen), in whole
    /// steps.
    pub rate: i32,
}

impl Strobe {
    pub const USUAL: Strobe = Strobe {
        amount: ONE,
        rate: ONE * 3 / 14,
    };

    /// Flashes a second: 1 to 15.
    pub fn per_second(&self) -> f64 {
        1.0 + (f64::from(self.rate.clamp(0, ONE)) / f64::from(ONE) * 14.0).round()
    }

    /// Whether it is dark `since` seconds into the clip: the second half of
    /// each flash, worked out in whole hundred-thousandths of a flash so
    /// preview and export agree.
    pub fn dark(&self, since: f64) -> bool {
        let flashes = (since.max(0.0) * self.per_second() * 100_000.0).round() as i64;
        flashes % 100_000 >= 50_000
    }
}

/// Earlier moments of the clip seen with it: fading copies of what was
/// there (an echo), or only their light, as trails behind what moves
/// (format 64). Not a pass of its own: the engine draws the copies as
/// pictures of the clip at earlier moments.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Echo {
    /// How strong the copies are: 0 to [`ONE`].
    pub amount: i32,
    /// How many: 0 (one) to [`ONE`] (eight), in whole steps.
    pub copies: i32,
    /// How far apart in time: 0 to [`ONE`] (a second).
    pub delay: i32,
    /// Trails, only the copies' light over the picture: on at [`ONE`];
    /// an echo, the picture and its copies mixed, at 0.
    pub trails: i32,
}

impl Echo {
    pub const USUAL: Echo = Echo {
        amount: ONE / 2,
        copies: ONE * 3 / 7,
        delay: ONE / 10,
        trails: 0,
    };

    /// How many copies: 1 to 8.
    pub fn count(&self) -> u32 {
        1 + (f64::from(self.copies.clamp(0, ONE)) / f64::from(ONE) * 7.0).round() as u32
    }

    /// How far apart the copies are in time, to the flick.
    pub fn apart(&self) -> crate::time::Time {
        crate::time::Time::from_ratio(i64::from(self.delay.clamp(0, ONE)), ONE as u64)
            .unwrap_or(crate::time::Time::ZERO)
    }

    pub fn is_trails(&self) -> bool {
        self.trails >= ONE / 2
    }
}

/// Where in the picture an effect applies: a box, its left and top edge and
/// its size, each a share of the picture's width or height in millionths.
/// The whole picture is (0, 0, [`ONE`], [`ONE`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Spot {
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
}

impl Spot {
    pub const WHOLE: Spot = Spot {
        left: 0,
        top: 0,
        width: ONE,
        height: ONE,
    };

    /// A box in the middle, a third of the picture each way: where a box
    /// starts when one is asked for.
    pub const MIDDLE: Spot = Spot {
        left: ONE / 3,
        top: ONE / 3,
        width: ONE / 3,
        height: ONE / 3,
    };

    pub fn is_whole(&self) -> bool {
        *self == Spot::WHOLE
    }

    /// A box from its edges and size, kept inside the picture: pushed back
    /// in past an edge, never less than 1 % across.
    pub fn fitted(left: i32, top: i32, width: i32, height: i32) -> Spot {
        let least = ONE / 100;
        let width = width.clamp(least, ONE);
        let height = height.clamp(least, ONE);
        Spot {
            left: left.clamp(0, ONE - width),
            top: top.clamp(0, ONE - height),
            width,
            height,
        }
    }

    fn check(&self, effect: &str) -> diag::Result<()> {
        shares(effect, &[self.left, self.top, self.width, self.height])?;
        match self.left + self.width <= ONE && self.top + self.height <= ONE {
            true => Ok(()),
            false => Err(out_of_range(effect)),
        }
    }
}

/// Refuses any of `values` outside 0 to [`ONE`].
fn shares(effect: &str, values: &[i32]) -> diag::Result<()> {
    match values.iter().all(|v| (0..=ONE).contains(v)) {
        true => Ok(()),
        false => Err(out_of_range(effect)),
    }
}

/// A clip's effects, in the order they are applied.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Effects(pub Vec<Effect>);

impl Effects {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = &Effect> {
        self.0.iter()
    }

    /// The effects that are applied: those not switched off, in order.
    pub fn applied(&self) -> impl Iterator<Item = &Effect> {
        self.0.iter().filter(|e| !e.off)
    }

    pub fn get(&self, id: EffectId) -> Option<&Effect> {
        self.0.iter().find(|e| e.id == id)
    }

    /// These effects with `kind` added at the end, and its number.
    pub fn with_added(&self, kind: EffectKind) -> (Effects, EffectId) {
        let id = EffectId(self.0.iter().map(|e| e.id.0 + 1).max().unwrap_or(1));
        let mut more = self.0.clone();
        more.push(Effect {
            id,
            off: false,
            kind,
            keys: EffectKeys::default(),
            mask: None,
        });
        (Effects(more), id)
    }

    /// Refuses numbers used twice and settings out of range.
    pub fn check(&self) -> diag::Result<()> {
        let mut seen = std::collections::HashSet::new();
        for effect in &self.0 {
            if !seen.insert(effect.id) {
                return Err(AppError::new("These effects can't be used")
                    .why("Two of them have the same number.")
                    .fix("This is a bug in the app; please report it."));
            }
            effect.kind.check()?;
            if let Some(mask) = &effect.mask {
                mask.check()?;
            }
            let count = effect.kind.numbers().len();
            for (index, keys) in &effect.keys.0 {
                let in_order = keys.windows(2).all(|pair| pair[0].at < pair[1].at);
                let in_range = keys.iter().all(|k| (0..=ONE).contains(&k.value));
                let index = usize::from(*index);
                let a_mask_middle =
                    effect.mask.is_some() && (index == Effect::MASK_X || index == Effect::MASK_Y);
                if (index >= count && !a_mask_middle) || keys.is_empty() || !in_order || !in_range {
                    return Err(out_of_range(effect.kind.name()));
                }
            }
        }
        Ok(())
    }

    /// Whether `other` only takes away, reorders, switches or changes the
    /// settings of these effects: every number in it is one of these.
    pub fn has_every_id_of(&self, other: &Effects) -> bool {
        other.0.iter().all(|e| self.get(e.id).is_some())
    }
}

fn out_of_range(effect: &str) -> AppError {
    AppError::new(format!("That {effect} can't be used"))
        .why("One of its settings is outside what the effect allows.")
        .fix("Choose a value the slider offers.")
}

#[cfg(test)]
mod tests {

    #[test]
    fn a_mask_moves_with_its_keyframes_and_follows_as_a_box_does() {
        let (effects, id) = Effects::default().with_added(EffectKind::Mono(Amount::WHOLLY));
        let mut effect = effects.get(id).unwrap().clone();
        assert_eq!(effect.mask_at(Time::ZERO), None);
        assert_eq!(effect.mask_following(&[(Time::ZERO, (0, 0))]), effect);
        effect.mask = Some(crate::grade::Mask::MIDDLE);
        let places = [
            (Time::ZERO, (100_000, 200_000)),
            (Time::seconds(1), (300_000, 200_000)),
        ];
        let followed = effect.mask_following(&places);
        let half = crate::grade::Mask::MIDDLE.width / 2;
        assert_eq!(followed.mask_at(Time::seconds(1)).unwrap().x, 300_000 + half);
        assert_eq!(followed.mask_at(Time::ZERO).unwrap().x, 100_000 + half);
        let checked = Effects(vec![followed.clone()]);
        assert!(checked.check().is_ok(), "a mask's keyframes are allowed");
        let mut unmasked = followed;
        unmasked.mask = None;
        assert!(Effects(vec![unmasked]).check().is_err(), "but not without a mask");
        assert!(!Effect::can_be_masked(&EffectKind::Outline(Outline::USUAL)));
        assert!(Effect::can_be_masked(&EffectKind::Mono(Amount::WHOLLY)));
    }

    #[test]
    fn a_strobe_is_dark_the_second_half_of_each_flash() {
        let strobe = Strobe {
            amount: ONE,
            rate: ONE * 3 / 14,
        };
        assert_eq!(strobe.per_second(), 4.0);
        assert!(!strobe.dark(0.0));
        assert!(!strobe.dark(0.1));
        assert!(strobe.dark(0.13));
        assert!(!strobe.dark(0.25));
        assert_eq!(
            Strobe {
                amount: ONE,
                rate: ONE
            }
            .per_second(),
            15.0
        );
        assert_eq!(Strobe { amount: ONE, rate: 0 }.per_second(), 1.0);
    }

    #[test]
    fn a_twist_is_nothing_halfway() {
        let twist = Twist {
            amount: ONE / 2,
            ..Twist::USUAL
        };
        assert_eq!(twist.signed(), 0.0);
        assert_eq!(
            Twist {
                amount: 0,
                ..Twist::USUAL
            }
            .signed(),
            -1.0
        );
    }

    use super::*;

    #[test]
    fn a_followed_box_gets_left_and_top_keyframes_over_its_stretch() {
        let (effects, id) = Effects::default().with_added(EffectKind::Blur(Blur {
            radius: 500_000,
            spot: Spot::MIDDLE,
        }));
        let mut blur = effects.get(id).expect("added").clone();
        // A keyframe inside the stretch is replaced; one after it stays.
        blur.keys
            .set(1, Time::seconds(1), (Time::seconds(1), Time::seconds(1)), 1);
        blur.keys
            .set(1, Time::seconds(9), (Time::seconds(9), Time::seconds(9)), 2);
        let places = [
            (Time::ZERO, (100_000, 200_000)),
            (Time::seconds(2), (300_000, 250_000)),
        ];
        let followed = blur.following(&places);
        let left: Vec<(Time, i32)> = followed.keys.of(1).iter().map(|k| (k.at, k.value)).collect();
        assert_eq!(
            left,
            [
                (Time::ZERO, 100_000),
                (Time::seconds(2), 300_000),
                (Time::seconds(9), 2)
            ]
        );
        assert_eq!(followed.keys.of(2).len(), 2);
        assert_eq!(followed.kind_at(Time::seconds(1)).spot_numbers(), Some(1..5));
        // No box, nothing to follow.
        let (plain, id) = Effects::default().with_added(EffectKind::ALL[0]);
        let vignette = plain.get(id).expect("added");
        assert_eq!(&vignette.following(&places), vignette);
    }

    #[test]
    fn effects_get_numbers_of_their_own_and_are_checked() {
        let (one, first) = Effects::default().with_added(EffectKind::ALL[0]);
        let (two, second) = one.with_added(EffectKind::ALL[0]);
        assert_eq!((first, second), (EffectId(1), EffectId(2)));
        assert!(two.check().is_ok());
        assert!(two.has_every_id_of(&one));
        assert!(!one.has_every_id_of(&two), "a new number is not a change");
        let mut twice = two.clone();
        twice.0[1].id = first;
        assert!(twice.check().is_err());
        let mut far = one.clone();
        far.0[0].kind = EffectKind::Vignette(Vignette {
            amount: ONE + 1,
            ..Vignette::USUAL
        });
        assert!(far.check().is_err());
    }

    #[test]
    fn switched_off_effects_are_kept_and_not_applied() {
        let (mut effects, _) = Effects::default().with_added(EffectKind::ALL[0]);
        assert_eq!(effects.applied().count(), 1);
        effects.0[0].off = true;
        assert_eq!(effects.applied().count(), 0);
        assert_eq!(effects.iter().count(), 1);
    }

    #[test]
    fn a_setting_with_keyframes_changes_over_the_clip_in_whole_steps() {
        let blur = EffectKind::Blur(Blur {
            radius: 100_000,
            spot: Spot::MIDDLE,
        });
        let (mut effects, _) = Effects::default().with_added(blur);
        let s = Time::seconds;
        let frame = |at: Time| (at, at + Time::from_ratio(1, 60).unwrap());
        // The box's left edge goes from 10 % to 50 % over the first two
        // seconds of the file.
        let keys = &mut effects.0[0].keys;
        keys.set(1, s(0), frame(s(0)), 100_000);
        keys.set(1, s(2), frame(s(2)), 500_000);
        assert!(effects.check().is_ok());
        let left = |at| match effects.0[0].kind_at(at) {
            EffectKind::Blur(b) => b.spot.left,
            other => panic!("{other:?}"),
        };
        assert_eq!(left(s(0)), 100_000);
        assert_eq!(left(s(1)), 300_000, "halfway");
        assert_eq!(left(s(5)), 500_000, "the last keyframe's after it");
        // Settings without keyframes keep their own value.
        let radius = match effects.0[0].kind_at(s(1)) {
            EffectKind::Blur(b) => b.radius,
            other => panic!("{other:?}"),
        };
        assert_eq!(radius, 100_000);
        // A box pushed past the edge by its keyframes stays inside.
        let keys = &mut effects.0[0].keys;
        keys.set(1, s(2), frame(s(2)), ONE);
        match effects.0[0].kind_at(s(3)) {
            EffectKind::Blur(b) => assert_eq!(b.spot.left + b.spot.width, ONE),
            other => panic!("{other:?}"),
        }
        // Removing the last keyframe of a setting stops it changing.
        let keys = &mut effects.0[0].keys;
        keys.remove(1, frame(s(0)));
        keys.remove(1, frame(s(2)));
        assert!(keys.is_empty());
    }

    #[test]
    fn keyframes_out_of_range_or_for_no_setting_are_refused() {
        let (mut effects, _) = Effects::default().with_added(EffectKind::ALL[0]);
        let frame = (Time::ZERO, Time::from_ratio(1, 60).unwrap());
        effects.0[0].keys.set(7, Time::ZERO, frame, 0);
        assert!(effects.check().is_err(), "a vignette has three settings");
        effects.0[0].keys = EffectKeys::default();
        effects.0[0].keys.set(0, Time::ZERO, frame, ONE + 1);
        assert!(effects.check().is_err());
    }

    #[test]
    fn counts_come_in_whole_steps() {
        assert_eq!(Tile::USUAL.across(), 3);
        assert_eq!(Tile { count: 0 }.across(), 1);
        assert_eq!(Tile { count: ONE }.across(), 8);
        assert_eq!(Kaleidoscope::USUAL.wedges(), 6);
        assert_eq!(Kaleidoscope { segments: 0, turn: 0 }.wedges(), 2);
        assert_eq!(
            Kaleidoscope {
                segments: ONE,
                turn: 0
            }
            .wedges(),
            16
        );
        assert_eq!(Lens { bend: ONE / 2 }.signed(), 0.0);
        assert_eq!(Lens::USUAL.signed(), 0.5);
        assert_eq!(Posterise::USUAL.shades(), 4);
        assert_eq!(Posterise { levels: ONE }.shades(), 16);
    }

    #[test]
    fn numbers_go_out_and_back_unchanged() {
        for kind in EffectKind::ALL {
            assert_eq!(kind.with_numbers(&kind.numbers()), kind, "{}", kind.name());
        }
    }

    #[test]
    fn written_short() {
        let (effects, _) = Effects::default().with_added(EffectKind::ALL[0]);
        assert_eq!(
            ron::to_string(&effects).unwrap(),
            "[(id:1,kind:Vignette((amount:500000,size:600000,softness:500000)))]"
        );
    }
}
