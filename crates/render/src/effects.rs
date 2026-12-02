//! Picture effects: passes that read pictures the compositor made and write
//! one of the same size. A clip's effects run one after another, after its
//! picture is drawn upright at the size it takes in the frame and before
//! it is placed (`engine::compose`). Most effects are one pass; glow is
//! four (what is bright, blurred across, blurred down, added back). Numbers
//! arrive worked out (`Effect`); nothing here knows of projects. Sizes are
//! in reference pixels (one of 1080 lines of the picture), so a preview
//! drawn smaller looks like the export.

use crate::compositor::{
    Frame, Working, pipeline, sampler_entry, smooth_sampler, texture_binding, texture_entry, uniform_buffer,
    uniform_entry,
};

/// One effect with its numbers, as the shaders take them.
// A grade with its sampled curves is the largest by far; a frame has a few
// effects, made once a frame, so the size costs nothing worth a box.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Effect {
    /// Darker towards the edges: `amount` 0-1, from `size` (0-1 of the way
    /// to an edge's middle), reaching it `softness` further on.
    Vignette { amount: f32, size: f32, softness: f32 },
    /// Brightness noise in cells `size` reference pixels across, `amount`
    /// 0-1, new every frame: `seed` picks the frame's pattern.
    Grain { amount: f32, size: f32, seed: u32 },
    /// Detail pushed out from a blur `radius` reference pixels wide, by
    /// `amount` 0-1.
    Sharpen { amount: f32, radius: f32 },
    /// What is brighter than `threshold` (0-1 of light) blurred `radius`
    /// reference pixels wide and added back by `amount`.
    Glow {
        amount: f32,
        threshold: f32,
        radius: f32,
    },
    /// A gaussian blur `radius` reference pixels wide inside `spot`.
    Blur { radius: f32, spot: Spot },
    /// Blocks `size` reference pixels across inside `spot`.
    Pixelate { size: f32, spot: Spot },
    /// The picture moved inside its own frame: enlarged `scale` times
    /// about `fixed` (a point, 0-1, that stays where it is), turned by
    /// `turn` radians and shifted by `shift` (0-1 of its width and height).
    /// What would come from outside it is see-through.
    Move {
        scale: f32,
        fixed: (f32, f32),
        turn: f32,
        shift: (f32, f32),
    },
    /// A grade's primary corrections (`GradeNumbers`), on light.
    Grade(GradeNumbers),
    /// The picture turned over: left for right (`across`), top for bottom
    /// (`down`).
    Mirror { across: bool, down: bool },
    /// The corners rounded off, see-through outside the curve: `radius`
    /// 0-1 of half the shorter side.
    Corners { radius: f32 },
    /// A line `width` reference pixels thick around the picture's edge,
    /// outside it, of `colour` (light, 0-1 each).
    Outline { width: f32, colour: [f32; 3] },
    /// A shadow of `colour` (light) behind the picture, `amount` 0-1 dark,
    /// its edge blurred `softness` reference pixels wide, falling `offset`
    /// reference pixels across and down.
    Shadow {
        amount: f32,
        softness: f32,
        offset: (f32, f32),
        colour: [f32; 3],
    },
    /// A screen's colour made see-through: `colour` as shown (0-1 each,
    /// not light), what is within `tolerance` (0-1) of it by hue and
    /// strength gone, solid again `softness` (0-1) further, and `spill`
    /// (0-1) of its colour taken off what stays.
    Key {
        tolerance: f32,
        softness: f32,
        spill: f32,
        colour: [f32; 3],
    },
    /// Black bars leaving a shape `ratio` times as wide as tall.
    Letterbox { ratio: f32 },
    /// Towards grey of the same brightness, by `amount` 0-1.
    Mono { amount: f32 },
    /// Towards a warm brown of the same brightness, by `amount` 0-1.
    Sepia { amount: f32 },
    /// Towards its brightness in two colours (light), `shadows` for the
    /// dark end and `highlights` for the bright, by `amount` 0-1.
    Duotone {
        amount: f32,
        shadows: [f32; 3],
        highlights: [f32; 3],
    },
    /// Towards its negative (as shown), by `amount` 0-1.
    Invert { amount: f32 },
    /// Red moved `offset` reference pixels across and down, blue the other
    /// way, green left where it is.
    Split { offset: (f32, f32) },
    /// Smeared `length` reference pixels along `angle` (radians, clockwise
    /// from the right), half each way.
    Smear { length: f32, angle: f32 },
    /// Smeared towards `centre` (0-1), `amount` (0-1) of the way there.
    Radial { amount: f32, centre: (f32, f32) },
    /// Bands torn sideways with their colours apart, `amount` 0-1 hard,
    /// `often` 0-1; `seed` picks the frame's pattern.
    Glitch { amount: f32, often: f32, seed: u32 },
    /// Bent as through a lens: `bend` from -1 (pinched in) to 1 (bulging
    /// out), 0 straight. Pinched, what would come from outside the
    /// picture is see-through.
    Lens { bend: f32 },
    /// Repeated `across` times across and down.
    Tile { across: f32 },
    /// Mirrored round its middle in `wedges` wedges, turned `turn` radians.
    Kaleidoscope { wedges: f32, turn: f32 },
    /// `shades` shades of each of red, green and blue, as shown.
    Posterise { shades: f32 },
    /// Dots of its colours on black, `size` reference pixels apart, mixed
    /// in by `amount` 0-1.
    Halftone { size: f32, amount: f32 },
    /// Dark lines `size` reference pixels apart, `amount` 0-1 dark.
    Scanlines { amount: f32, size: f32 },
    /// Soft light of `colour` (light) added in from the edges, `amount`
    /// 0-1, at `phase` (0-1, once across) of its drift.
    Leak {
        amount: f32,
        colour: [f32; 3],
        phase: f32,
    },
    /// A bright light at `at` (0-1) with a streak and rings, `amount` 0-1.
    Flare { amount: f32, at: (f32, f32) },
    /// White streaks rushing in towards `at` (0-1), `amount` 0-1; `seed`
    /// picks the frame's streaks.
    Speed { amount: f32, at: (f32, f32), seed: u32 },
    /// White above `threshold` (brightness as shown, 0-1), black below;
    /// the other way round when `invert`.
    Impact { threshold: f32, invert: bool },
    /// The room around the picture filled with a copy of it enlarged to
    /// cover it, blurred by `blur` reference pixels and darkened by `dim`
    /// (0-1): a wide picture in a tall frame with no black bars. `room` is
    /// how far past the picture it reaches across and down, in reference
    /// pixels (`engine::frame` makes it reach the frame's edges); with no
    /// room it does nothing.
    Backdrop { blur: f32, dim: f32, room: (f32, f32) },
    /// Only what lies inside a shape `done` (0-1) of the way to covering
    /// the whole picture shows, see-through elsewhere: a transition's
    /// reveal. Shapes: 0 a circle from the middle, 1 a clock hand sweeping
    /// round from the top, 2 ten blinds opening, 3 two doors opening from
    /// the middle, 4 a five-pointed star, 5 a heart, 6 a diamond, 7 an ink
    /// blot with a ragged edge.
    Shape { shape: u32, done: f32 },
    /// As an old film, `amount` 0-1: faded warm, flickering by `flicker`
    /// (0-1), its frame weaving a little, with scratches and dust as many
    /// as `wear` (0-1); `seed` picks the frame's.
    OldFilm {
        amount: f32,
        wear: f32,
        flicker: f32,
        seed: u32,
    },
    /// As a video tape, `amount` 0-1: its colour smeared sideways by
    /// `bleed` (0-1), soft, lines wobbling and a band of noise along the
    /// bottom; `seed` picks the frame's.
    Tape { amount: f32, bleed: f32, seed: u32 },
    /// As an old CRT screen, `amount` 0-1: its glass bulging by `curve`
    /// (0-1), the corners dark, scanlines and a grid of red, green and
    /// blue, and a faint bar rolling down, `roll` (0-1) of the way.
    Crt { amount: f32, curve: f32, roll: f32 },
    /// As a cartoon, `amount` 0-1: flat bands of colour with dark ink
    /// lines `ink` (0-1) thick along its edges.
    Cartoon { amount: f32, ink: f32 },
    /// Its edges glowing in their own colours on black, `amount` 0-1,
    /// `width` (0-1) wide.
    Neon { amount: f32, width: f32 },
    /// As a heat camera, `amount` 0-1: cold dark blue to hot white by
    /// brightness. Or, `night`, as night vision: bright green with noise,
    /// dark round the edge; `seed` picks the frame's noise.
    Heat { amount: f32, night: bool, seed: u32 },
    /// Its brightness as shown made colours (light): `shadows` at the
    /// darkest, `middle` half way, `highlights` at the brightest; mixed in
    /// by `amount` 0-1.
    Gradient {
        amount: f32,
        shadows: [f32; 3],
        middle: [f32; 3],
        highlights: [f32; 3],
    },
    /// Grey but where its colour's hue is within `width` (0-1 of the way
    /// round) of `hue` (0-1 round from red), mixed in by `amount` 0-1.
    Pop { amount: f32, hue: f32, width: f32 },
    /// Turned `angle` radians round an upright line `pivot` (0-1) across
    /// it, seen in perspective from in front, and darkened by `shade`
    /// (0-1) as it turns away: a card flipped or a cube's face. What it
    /// leaves is see-through.
    Turn { angle: f32, pivot: f32, shade: f32 },
    /// Stretched `x` times across and `y` times down about its middle;
    /// what it leaves is see-through.
    Squash { x: f32, y: f32 },
    /// Particles over the picture: `style` 0 snow, 1 rain, 2 confetti,
    /// 3 sparks, 4 embers, 5 dust; as many as `amount` (0-1), moving at
    /// `speed` (0-1), `time` seconds into the clip.
    Particles {
        style: u32,
        amount: f32,
        speed: f32,
        time: f32,
    },
    /// Smudges on the lens, lit by the picture's bright parts, `amount` 0-1.
    Dirt { amount: f32 },
    /// Where the next effect's masked stretch starts: the picture as it is
    /// here is kept for [`Effect::MaskEnd`].
    MaskStart,
    /// The picture the passes since [`Effect::MaskStart`] made, mixed with
    /// the one kept there by a mask: `mask` rows as a grade's limits take
    /// them (its middle and size, then turn, feather, inverted and shape),
    /// in shares of the picture as it came. Nothing when the picture
    /// changed size in between.
    MaskEnd { mask: [[f32; 4]; 2] },
    /// The picture pushed about: `style` 0 in waves, 1 in rings from `at`,
    /// 2 swirled round `at`, 3 bulging out from `at` (or pinched in, by a
    /// negative `amount`), 4 shimmering as over hot ground, 5 through
    /// frosted glass, 6 drifting. `amount` is how far (-1 to 1 for a swirl
    /// or bulge), `size` how large its waves or grains or a swirl's or
    /// bulge's radius (0-1), `speed` how fast it moves (0-1), `time`
    /// seconds into the clip. Its edges are kept: nothing is see-through.
    Warp {
        style: u32,
        amount: f32,
        size: f32,
        speed: f32,
        at: (f32, f32),
        time: f32,
    },
    /// Light rays streaming from the bright parts of the picture away
    /// from `at` (0-1), `amount` 0-1.
    Rays { amount: f32, at: (f32, f32) },
    /// A callout drawn over the picture in `colour` (light): `shape` 0 a
    /// ring, 1 a box, 2 an arrow pointing at `at` (0-1); `size` a share of
    /// the picture's height; `drawn` (0-1) of its line drawn so far.
    Callout {
        shape: u32,
        at: (f32, f32),
        size: f32,
        drawn: f32,
        colour: [f32; 3],
    },
    /// A bar along the bottom (or the top, `top`) filled `done` (0-1) of
    /// the way across in `colour` (light).
    Progress { done: f32, top: bool, colour: [f32; 3] },
    /// A clock showing `seconds` as minutes and seconds in lit segments, as
    /// a digital timer, at `at` (0-1, its middle), `size` a share of the
    /// picture's height, in `colour` (light).
    Timer {
        seconds: f32,
        at: (f32, f32),
        size: f32,
        colour: [f32; 3],
    },
    /// Washed with `colour` (light) by `amount` 0-1: a flash.
    Wash { amount: f32, colour: [f32; 3] },
    /// As a tape being rewound, `amount` 0-1: lines jittering sideways, a
    /// band of noise `roll` (0-1) of the way up, colours apart and faded,
    /// and a ◀◀ in the top left corner when `stamp`; `seed` picks the
    /// frame's jitter.
    Rewind {
        amount: f32,
        stamp: bool,
        roll: f32,
        seed: u32,
    },
    /// Only what is brighter (as shown) than `1 - done` shows, see-through
    /// elsewhere, over an edge `softness` (0-1) of brightness wide: a
    /// picture coming in brightest first.
    Reveal { done: f32, softness: f32 },
    /// Smeared along a movement: `back` takes a place in the picture (0-1)
    /// to where what is there was when the shutter opened, as
    /// `(a x + b y + e, c x + d y + f)` from `[a, b, c, d, e, f]`; the
    /// picture is averaged along the way from one to the other.
    Motion { back: [f32; 6] },
}

impl Effect {
    /// A movement that takes every place to itself: nothing to smear.
    pub const STILL: [f32; 6] = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

    /// Whether it may make part of an opaque picture see-through, so what
    /// is below it shows.
    pub fn leaves_holes(&self) -> bool {
        match *self {
            Effect::Corners { .. }
            | Effect::Key { .. }
            | Effect::Reveal { .. }
            | Effect::Shape { .. }
            | Effect::Turn { .. }
            | Effect::Squash { .. } => true,
            // Its edges smear into what is outside it.
            Effect::Motion { back } => back != Effect::STILL,
            Effect::Lens { bend } => bend < 0.0,
            _ => false,
        }
    }

    /// How far past the picture's edges it draws, across and down, in
    /// reference pixels: the picture is given that much room on both sides
    /// first.
    fn reach(&self) -> (f32, f32) {
        let both = |r: f32| (r, r);
        match *self {
            Effect::Outline { width, .. } => both(width + 2.0),
            Effect::Shadow { softness, offset, .. } => both(offset.0.hypot(offset.1) + 2.0 * softness + 2.0),
            Effect::Backdrop { room, .. } => room,
            _ => (0.0, 0.0),
        }
    }

    /// Whether it leaves the picture as it is.
    fn does_nothing(&self) -> bool {
        matches!(*self, Effect::Backdrop { room, .. } if room.0 <= 0.0 && room.1 <= 0.0)
    }
}

/// A grade layer's numbers as the shader takes them: each wheel's red,
/// green, blue and brightness (-1 to 1); exposure in stops; contrast (0
/// leaves it, 1 twice as hard) around `pivot` (a light level); saturation
/// (1 leaves it); the white balance as gains on red, green and blue; and
/// highlights and shadows in stops.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GradeNumbers {
    pub shadows_wheel: [f32; 4],
    pub midtones_wheel: [f32; 4],
    pub highlights_wheel: [f32; 4],
    pub overall_wheel: [f32; 4],
    pub exposure: f32,
    pub contrast: f32,
    pub pivot: f32,
    pub saturation: f32,
    pub balance: [f32; 3],
    pub highlights: f32,
    pub shadows: f32,
    /// Its curves sampled at [`CURVE_SAMPLES`] even places from 0 to 1,
    /// master, red, green and blue at each; none when they are straight.
    pub curves: Option<[[f32; 4]; CURVE_SAMPLES]>,
    /// Where it applies: a colour range and a mask, as the shader's
    /// `limits` rows; all zero applies everywhere.
    pub limits: [[f32; 4]; 4],
}

/// How many places a grade's curves are sampled at.
pub const CURVE_SAMPLES: usize = 33;

/// Straight curves.
const STRAIGHT: [[f32; 4]; CURVE_SAMPLES] = {
    let mut rows = [[0.0; 4]; CURVE_SAMPLES];
    let mut i = 0;
    while i < CURVE_SAMPLES {
        let x = i as f32 / (CURVE_SAMPLES - 1) as f32;
        rows[i] = [x, x, x, x];
        i += 1;
    }
    rows
};

impl GradeNumbers {
    /// One that changes nothing.
    pub const PLAIN: GradeNumbers = GradeNumbers {
        shadows_wheel: [0.0; 4],
        midtones_wheel: [0.0; 4],
        highlights_wheel: [0.0; 4],
        overall_wheel: [0.0; 4],
        exposure: 0.0,
        contrast: 0.0,
        pivot: 0.18,
        saturation: 1.0,
        balance: [1.0; 3],
        highlights: 0.0,
        shadows: 0.0,
        curves: None,
        limits: [[0.0; 4]; 4],
    };

    fn rows(&self) -> [[f32; 4]; 7] {
        [
            self.shadows_wheel,
            self.midtones_wheel,
            self.highlights_wheel,
            self.overall_wheel,
            [self.exposure, self.contrast, self.pivot, self.saturation],
            [self.balance[0], self.balance[1], self.balance[2], self.highlights],
            [
                self.shadows,
                if self.curves.is_some() { 1.0 } else { 0.0 },
                0.0,
                0.0,
            ],
        ]
    }

    fn curve_rows(&self) -> [[f32; 4]; CURVE_SAMPLES] {
        self.curves.unwrap_or(STRAIGHT)
    }
}

/// A box in a picture: its left, top, right and bottom edges, each 0-1 of
/// the way across or down.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spot {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl Spot {
    pub const WHOLE: Spot = Spot {
        left: 0.0,
        top: 0.0,
        right: 1.0,
        bottom: 1.0,
    };

    fn numbers(self) -> [f32; 4] {
        [self.left, self.top, self.right, self.bottom]
    }
}

/// One pass of a shader: which, and its numbers.
// As `Effect`: a grade's pass is the largest, and passes are few.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, Copy)]
enum Pass {
    Vignette {
        amount: f32,
        size: f32,
        softness: f32,
    },
    Grain {
        amount: f32,
        size: f32,
    },
    Sharpen {
        amount: f32,
        radius: f32,
    },
    Bright {
        threshold: f32,
    },
    BlurAcross {
        radius: f32,
    },
    BlurDown {
        radius: f32,
    },
    Add {
        amount: f32,
    },
    Within {
        spot: Spot,
    },
    Pixelate {
        size: f32,
        spot: Spot,
    },
    Move {
        scale: f32,
        fixed: (f32, f32),
        turn: f32,
        shift: (f32, f32),
    },
    Grade(GradeNumbers),
    Mirror {
        across: bool,
        down: bool,
        within: Spot,
    },
    Corners {
        radius: f32,
        within: Spot,
    },
    /// The picture copied into a larger one, into `within`.
    Room {
        within: Spot,
    },
    Outline {
        width: f32,
        colour: [f32; 3],
    },
    /// What the picture covers, filled with a colour at `amount`, moved by
    /// `offset` (reference pixels): a shadow before it is blurred.
    Silhouette {
        amount: f32,
        offset: (f32, f32),
        colour: [f32; 3],
    },
    /// The picture over the second one (its shadow).
    Over,
    Key {
        tolerance: f32,
        softness: f32,
        spill: f32,
        colour: [f32; 3],
    },
    Letterbox {
        ratio: f32,
        within: Spot,
    },
    Mono {
        amount: f32,
    },
    Sepia {
        amount: f32,
    },
    Duotone {
        amount: f32,
        shadows: [f32; 3],
        highlights: [f32; 3],
    },
    Invert {
        amount: f32,
    },
    Split {
        offset: (f32, f32),
    },
    Smear {
        length: f32,
        angle: f32,
    },
    Radial {
        amount: f32,
        centre: (f32, f32),
    },
    Glitch {
        amount: f32,
        often: f32,
    },
    Lens {
        bend: f32,
    },
    Tile {
        across: f32,
    },
    Kaleidoscope {
        wedges: f32,
        turn: f32,
    },
    Posterise {
        shades: f32,
    },
    Halftone {
        size: f32,
        amount: f32,
    },
    Scanlines {
        amount: f32,
        size: f32,
    },
    Leak {
        amount: f32,
        colour: [f32; 3],
        phase: f32,
    },
    Flare {
        amount: f32,
        at: (f32, f32),
    },
    Speed {
        amount: f32,
        at: (f32, f32),
    },
    Impact {
        threshold: f32,
        invert: bool,
    },
    Reveal {
        done: f32,
        softness: f32,
    },
    Motion {
        back: [f32; 6],
    },
    Wash {
        amount: f32,
        colour: [f32; 3],
    },
    Cover {
        dim: f32,
        within: Spot,
    },
    Shape {
        shape: u32,
        done: f32,
    },
    Rewind {
        amount: f32,
        stamp: bool,
        roll: f32,
    },
    OldFilm {
        amount: f32,
        wear: f32,
        flicker: f32,
    },
    Tape {
        amount: f32,
        bleed: f32,
    },
    Crt {
        amount: f32,
        curve: f32,
        roll: f32,
    },
    Turn {
        angle: f32,
        pivot: f32,
        shade: f32,
    },
    Particles {
        style: u32,
        amount: f32,
        speed: f32,
        time: f32,
    },
    Callout {
        shape: u32,
        at: (f32, f32),
        size: f32,
        drawn: f32,
        colour: [f32; 3],
    },
    Progress {
        done: f32,
        top: bool,
        colour: [f32; 3],
    },
    Timer {
        seconds: f32,
        at: (f32, f32),
        size: f32,
        colour: [f32; 3],
    },
    Dirt {
        amount: f32,
    },
    Masked {
        mask: [[f32; 4]; 2],
        within: Spot,
    },
    Warp {
        style: u32,
        amount: f32,
        size: f32,
        speed: f32,
        at: (f32, f32),
        time: f32,
    },
    Rays {
        amount: f32,
        at: (f32, f32),
    },
    Squash {
        x: f32,
        y: f32,
    },
    Cartoon {
        amount: f32,
        ink: f32,
    },
    Neon {
        amount: f32,
        width: f32,
    },
    Heat {
        amount: f32,
        night: bool,
    },
    Gradient {
        amount: f32,
        shadows: [f32; 3],
        middle: [f32; 3],
        highlights: [f32; 3],
    },
    Pop {
        amount: f32,
        hue: f32,
        width: f32,
    },
}

impl Pass {
    fn numbers(self) -> [f32; 4] {
        match self {
            Pass::Vignette {
                amount,
                size,
                softness,
            } => [0.0, amount, size, softness],
            Pass::Grain { amount, size } => [1.0, amount, size, 0.0],
            Pass::Sharpen { amount, radius } => [2.0, amount, radius, 0.0],
            Pass::Bright { threshold } => [3.0, threshold, 0.0, 0.0],
            Pass::BlurAcross { radius } => [4.0, radius, 0.0, 0.0],
            Pass::BlurDown { radius } => [5.0, radius, 0.0, 0.0],
            Pass::Add { amount } => [6.0, amount, 0.0, 0.0],
            Pass::Within { .. } => [7.0, 0.0, 0.0, 0.0],
            Pass::Pixelate { size, .. } => [8.0, size, 0.0, 0.0],
            Pass::Move { scale, fixed, .. } => [9.0, scale, fixed.0, fixed.1],
            Pass::Grade(_) => [10.0, 0.0, 0.0, 0.0],
            Pass::Mirror { across, down, .. } => [
                11.0,
                if across { 1.0 } else { 0.0 },
                if down { 1.0 } else { 0.0 },
                0.0,
            ],
            Pass::Corners { radius, .. } => [12.0, radius, 0.0, 0.0],
            Pass::Room { .. } => [13.0, 0.0, 0.0, 0.0],
            Pass::Outline { width, .. } => [14.0, width, 0.0, 0.0],
            Pass::Silhouette { amount, offset, .. } => [15.0, amount, offset.0, offset.1],
            Pass::Over => [16.0, 0.0, 0.0, 0.0],
            Pass::Key {
                tolerance,
                softness,
                spill,
                ..
            } => [17.0, tolerance, softness, spill],
            Pass::Letterbox { ratio, .. } => [18.0, ratio, 0.0, 0.0],
            Pass::Mono { amount } => [19.0, amount, 0.0, 0.0],
            Pass::Sepia { amount } => [20.0, amount, 0.0, 0.0],
            Pass::Duotone { amount, .. } => [21.0, amount, 0.0, 0.0],
            Pass::Invert { amount } => [22.0, amount, 0.0, 0.0],
            Pass::Split { offset } => [23.0, 0.0, offset.0, offset.1],
            Pass::Smear { length, angle } => [24.0, length, angle, 0.0],
            Pass::Radial { amount, centre } => [25.0, amount, centre.0, centre.1],
            Pass::Glitch { amount, often } => [26.0, amount, often, 0.0],
            Pass::Lens { bend } => [27.0, bend, 0.0, 0.0],
            Pass::Tile { across } => [28.0, across, 0.0, 0.0],
            Pass::Kaleidoscope { wedges, turn } => [29.0, wedges, turn, 0.0],
            Pass::Posterise { shades } => [30.0, shades, 0.0, 0.0],
            Pass::Halftone { size, amount } => [31.0, size, amount, 0.0],
            Pass::Scanlines { amount, size } => [32.0, amount, size, 0.0],
            Pass::Leak { amount, phase, .. } => [33.0, amount, phase, 0.0],
            Pass::Flare { amount, at } => [34.0, amount, at.0, at.1],
            Pass::Speed { amount, at } => [35.0, amount, at.0, at.1],
            Pass::Impact { threshold, invert } => [36.0, threshold, if invert { 1.0 } else { 0.0 }, 0.0],
            Pass::Reveal { done, softness } => [37.0, done, softness, 0.0],
            Pass::Motion { back } => [38.0, back[0], back[1], back[2]],
            Pass::Wash { amount, .. } => [39.0, amount, 0.0, 0.0],
            Pass::Cover { dim, .. } => [41.0, dim, 0.0, 0.0],
            Pass::Shape { shape, done } => [42.0, shape as f32, done, 0.0],
            Pass::OldFilm {
                amount,
                wear,
                flicker,
            } => [43.0, amount, wear, flicker],
            Pass::Tape { amount, bleed } => [44.0, amount, bleed, 0.0],
            Pass::Crt { amount, curve, roll } => [45.0, amount, curve, roll],
            Pass::Cartoon { amount, ink } => [46.0, amount, ink, 0.0],
            Pass::Turn { angle, pivot, shade } => [51.0, angle, pivot, shade],
            Pass::Squash { x, y } => [52.0, x, y, 0.0],
            Pass::Particles {
                style, amount, speed, ..
            } => [53.0, style as f32, amount, speed],
            Pass::Dirt { amount } => [54.0, amount, 0.0, 0.0],
            Pass::Warp {
                style, amount, size, ..
            } => [59.0, style as f32, amount, size],
            Pass::Masked { .. } => [60.0, 0.0, 0.0, 0.0],
            Pass::Callout {
                shape, size, drawn, ..
            } => [56.0, shape as f32, size, drawn],
            Pass::Progress { done, top, .. } => [57.0, done, if top { 1.0 } else { 0.0 }, 0.0],
            Pass::Timer { seconds, size, .. } => [58.0, seconds, size, 0.0],
            Pass::Rays { amount, at } => [55.0, amount, at.0, at.1],
            Pass::Neon { amount, width } => [47.0, amount, width, 0.0],
            Pass::Heat { amount, night } => [48.0, amount, if night { 1.0 } else { 0.0 }, 0.0],
            Pass::Gradient { amount, .. } => [49.0, amount, 0.0, 0.0],
            Pass::Pop { amount, hue, width } => [50.0, amount, hue, width],
            Pass::Rewind { amount, stamp, roll } => [40.0, amount, roll, if stamp { 1.0 } else { 0.0 }],
        }
    }

    /// The colour it paints with, as light.
    fn paint(self) -> [f32; 4] {
        match self {
            Pass::Outline { colour, .. }
            | Pass::Silhouette { colour, .. }
            | Pass::Key { colour, .. }
            | Pass::Duotone { shadows: colour, .. }
            | Pass::Leak { colour, .. }
            | Pass::Wash { colour, .. }
            | Pass::Gradient { shadows: colour, .. }
            | Pass::Callout { colour, .. }
            | Pass::Progress { colour, .. }
            | Pass::Timer { colour, .. } => [colour[0], colour[1], colour[2], 1.0],
            _ => [0.0; 4],
        }
    }

    /// The pass's third row: a box, or a move's turn and shift.
    fn extra(self) -> [f32; 4] {
        match self {
            Pass::Within { spot } | Pass::Pixelate { spot, .. } => spot.numbers(),
            Pass::Mirror { within, .. }
            | Pass::Corners { within, .. }
            | Pass::Room { within }
            | Pass::Cover { within, .. }
            | Pass::Letterbox { within, .. }
            | Pass::Masked { within, .. } => within.numbers(),
            Pass::Move { turn, shift, .. } => [turn, shift.0, shift.1, 0.0],
            Pass::Motion { back } => [back[3], back[4], back[5], 0.0],
            // Particles' time.
            Pass::Particles { time, .. } => [time, 0.0, 0.0, 0.0],
            // A warp's speed, point and time.
            Pass::Warp { speed, at, time, .. } => [speed, at.0, at.1, time],
            // Where a callout points, or a timer's middle.
            Pass::Callout { at, .. } | Pass::Timer { at, .. } => [at.0, at.1, 0.0, 0.0],
            // A duotone's second colour.
            Pass::Duotone { highlights, .. } => [highlights[0], highlights[1], highlights[2], 0.0],
            // A gradient map's middle colour.
            Pass::Gradient { middle, .. } => [middle[0], middle[1], middle[2], 0.0],
            _ => Spot::WHOLE.numbers(),
        }
    }

    /// The pass's curve rows: a grade's curves, straight for every other.
    fn curves(self) -> [[f32; 4]; CURVE_SAMPLES] {
        match self {
            Pass::Grade(numbers) => numbers.curve_rows(),
            _ => STRAIGHT,
        }
    }

    /// The pass's limit rows: where a grade applies, everywhere for others.
    fn limits(self) -> [[f32; 4]; 4] {
        match self {
            Pass::Grade(numbers) => numbers.limits,
            Pass::Masked { mask, .. } => [[0.0; 4], [0.0; 4], mask[0], mask[1]],
            // A gradient map's highlights colour.
            Pass::Gradient { highlights, .. } => [
                [highlights[0], highlights[1], highlights[2], 0.0],
                [0.0; 4],
                [0.0; 4],
                [0.0; 4],
            ],
            _ => [[0.0; 4]; 4],
        }
    }

    /// The pass's grade rows: a grade's numbers, plain for every other.
    fn grade(self) -> [[f32; 4]; 7] {
        match self {
            Pass::Grade(numbers) => numbers.rows(),
            _ => GradeNumbers::PLAIN.rows(),
        }
    }
}

const PASS_BYTES: u64 = 80 + 7 * 16 + CURVE_SAMPLES as u64 * 16 + 4 * 16;

/// The effect passes for pictures made in one working space.
#[derive(Debug)]
pub struct Effects {
    working: Working,
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
}

/// What a clip's effects made: the picture, and how much larger it is than
/// the one they started from on each side, as shares of that one's width
/// and height (0 when nothing draws past its edges).
#[derive(Debug)]
pub struct Applied {
    pub picture: Frame,
    pub grown: (f32, f32),
}

/// The largest side a picture is given when room is made around it.
const LARGEST_PICTURE: u32 = 8192;

/// Where the pictures the passes write come from, and where those no
/// longer needed go (to be drawn into again after the queue is submitted).
pub struct Pictures<'a> {
    pub take: &'a mut dyn FnMut((u32, u32)) -> Frame,
    pub done: &'a mut Vec<Frame>,
}

impl std::fmt::Debug for Pictures<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Pictures({} done)", self.done.len())
    }
}

impl Effects {
    pub fn new(device: &wgpu::Device, working: Working) -> Effects {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("effects"),
            source: wgpu::ShaderSource::Wgsl(include_str!("effects.wgsl").into()),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("effect"),
            entries: &[
                uniform_entry(PASS_BYTES),
                sampler_entry(),
                texture_entry(2),
                texture_entry(3),
            ],
        });
        let pipeline = pipeline(
            device,
            "effect",
            &layout,
            &module,
            ("whole", "effect"),
            working.format(),
            // Every pixel is written as worked out: nothing is blended.
            None,
        );
        Effects {
            working,
            pipeline,
            layout,
            sampler: smooth_sampler(device),
        }
    }

    /// Adds to `encoder` the passes of `effects`, one after another,
    /// starting from `picture` (made by a compositor in this working
    /// space). Returns the picture holding the result, which is larger
    /// than `picture` when an effect draws past its edges; every other
    /// picture used goes to `pictures.done`.
    pub fn apply(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        picture: Frame,
        effects: &[Effect],
        pictures: Pictures<'_>,
    ) -> Applied {
        let Pictures { take, done } = pictures;
        let first = picture.size();
        // Sizes stay those of the picture as it came, whatever room is
        // made around it.
        let reference = first.1.max(1) as f32 / 1080.0;
        let mut now = picture;
        // Where the picture as it came is in `now`, and how much room was
        // made on each side, in pixels.
        let mut within = Spot::WHOLE;
        let mut room = (0u32, 0u32);
        // The picture kept at a mask's start, while a masked effect runs.
        let mut kept: Option<Frame> = None;
        let mut holding = false;
        let mut pass = |encoder: &mut wgpu::CommandEncoder,
                        (from, with): (&Frame, Option<&Frame>),
                        size: (u32, u32),
                        pass: Pass,
                        seed: u32| {
            let mut to = take(size);
            let inputs = (from, with.unwrap_or(from));
            self.pass(device, queue, encoder, inputs, &mut to, (pass, seed, reference));
            to
        };
        for effect in effects {
            if effect.does_nothing() {
                continue;
            }
            let reach = effect.reach();
            if reach.0 > 0.0 || reach.1 > 0.0 {
                let (w, h) = now.size();
                let wanted = |reach: f32| (reach.max(0.0) * reference).ceil() as u32;
                let most =
                    |side: u32, reach: f32| (LARGEST_PICTURE.saturating_sub(side) / 2).min(wanted(reach));
                let more = (most(w, reach.0), most(h, reach.1));
                if more != (0, 0) {
                    let size = (w + 2 * more.0, h + 2 * more.1);
                    let to_new = |at: f32, side: u32, more: u32, new: u32| {
                        (at * side as f32 + more as f32) / new as f32
                    };
                    within = Spot {
                        left: to_new(within.left, w, more.0, size.0),
                        top: to_new(within.top, h, more.1, size.1),
                        right: to_new(within.right, w, more.0, size.0),
                        bottom: to_new(within.bottom, h, more.1, size.1),
                    };
                    let whole_before = Spot {
                        left: more.0 as f32 / size.0 as f32,
                        top: more.1 as f32 / size.1 as f32,
                        right: (more.0 + w) as f32 / size.0 as f32,
                        bottom: (more.1 + h) as f32 / size.1 as f32,
                    };
                    let roomy = pass(
                        encoder,
                        (&now, None),
                        size,
                        Pass::Room { within: whole_before },
                        0,
                    );
                    let old = std::mem::replace(&mut now, roomy);
                    match holding && kept.is_none() {
                        true => kept = Some(old),
                        false => done.push(old),
                    }
                    room = (room.0 + more.0, room.1 + more.1);
                }
            }
            let size = now.size();
            match *effect {
                Effect::MaskStart => {
                    done.extend(kept.take());
                    holding = true;
                    continue;
                }
                Effect::MaskEnd { mask } => {
                    holding = false;
                    if let Some(before) = kept.take() {
                        if before.size() == size {
                            let mixed = pass(
                                encoder,
                                (&now, Some(&before)),
                                size,
                                Pass::Masked { mask, within },
                                0,
                            );
                            done.push(std::mem::replace(&mut now, mixed));
                        }
                        done.push(before);
                    }
                    continue;
                }
                _ => {}
            }
            let next = match *effect {
                Effect::MaskStart | Effect::MaskEnd { .. } => continue,
                Effect::Vignette {
                    amount,
                    size: reach,
                    softness,
                } => pass(
                    encoder,
                    (&now, None),
                    size,
                    Pass::Vignette {
                        amount,
                        size: reach,
                        softness,
                    },
                    0,
                ),
                Effect::Grain {
                    amount,
                    size: cell,
                    seed,
                } => pass(
                    encoder,
                    (&now, None),
                    size,
                    Pass::Grain { amount, size: cell },
                    seed,
                ),
                Effect::Sharpen { amount, radius } => {
                    pass(encoder, (&now, None), size, Pass::Sharpen { amount, radius }, 0)
                }
                Effect::Glow {
                    amount,
                    threshold,
                    radius,
                } => {
                    let lit = pass(encoder, (&now, None), size, Pass::Bright { threshold }, 0);
                    let across = pass(encoder, (&lit, None), size, Pass::BlurAcross { radius }, 0);
                    let down = pass(encoder, (&across, None), size, Pass::BlurDown { radius }, 0);
                    let glowing = pass(encoder, (&now, Some(&down)), size, Pass::Add { amount }, 0);
                    done.extend([lit, across, down]);
                    glowing
                }
                Effect::Blur { radius, spot } => {
                    let across = pass(encoder, (&now, None), size, Pass::BlurAcross { radius }, 0);
                    let down = pass(encoder, (&across, None), size, Pass::BlurDown { radius }, 0);
                    let blurred = pass(encoder, (&now, Some(&down)), size, Pass::Within { spot }, 0);
                    done.extend([across, down]);
                    blurred
                }
                Effect::Pixelate { size: cell, spot } => pass(
                    encoder,
                    (&now, None),
                    size,
                    Pass::Pixelate { size: cell, spot },
                    0,
                ),
                Effect::Move {
                    scale,
                    fixed,
                    turn,
                    shift,
                } => {
                    let moving = Pass::Move {
                        scale,
                        fixed,
                        turn,
                        shift,
                    };
                    pass(encoder, (&now, None), size, moving, 0)
                }
                Effect::Grade(numbers) => pass(encoder, (&now, None), size, Pass::Grade(numbers), 0),
                Effect::Mirror { across, down } => {
                    let mirror = Pass::Mirror { across, down, within };
                    pass(encoder, (&now, None), size, mirror, 0)
                }
                Effect::Corners { radius } => {
                    pass(encoder, (&now, None), size, Pass::Corners { radius, within }, 0)
                }
                Effect::Outline { width, colour } => {
                    pass(encoder, (&now, None), size, Pass::Outline { width, colour }, 0)
                }
                Effect::Shadow {
                    amount,
                    softness,
                    offset,
                    colour,
                } => {
                    let cast = Pass::Silhouette {
                        amount,
                        offset,
                        colour,
                    };
                    let shape = pass(encoder, (&now, None), size, cast, 0);
                    let radius = softness;
                    let across = pass(encoder, (&shape, None), size, Pass::BlurAcross { radius }, 0);
                    let down = pass(encoder, (&across, None), size, Pass::BlurDown { radius }, 0);
                    let over = pass(encoder, (&now, Some(&down)), size, Pass::Over, 0);
                    done.extend([shape, across, down]);
                    over
                }
                Effect::Key {
                    tolerance,
                    softness,
                    spill,
                    colour,
                } => {
                    let key = Pass::Key {
                        tolerance,
                        softness,
                        spill,
                        colour,
                    };
                    pass(encoder, (&now, None), size, key, 0)
                }
                Effect::Letterbox { ratio } => {
                    pass(encoder, (&now, None), size, Pass::Letterbox { ratio, within }, 0)
                }
                Effect::Mono { amount } => pass(encoder, (&now, None), size, Pass::Mono { amount }, 0),
                Effect::Sepia { amount } => pass(encoder, (&now, None), size, Pass::Sepia { amount }, 0),
                Effect::Duotone {
                    amount,
                    shadows,
                    highlights,
                } => {
                    let two = Pass::Duotone {
                        amount,
                        shadows,
                        highlights,
                    };
                    pass(encoder, (&now, None), size, two, 0)
                }
                Effect::Invert { amount } => pass(encoder, (&now, None), size, Pass::Invert { amount }, 0),
                Effect::Split { offset } => pass(encoder, (&now, None), size, Pass::Split { offset }, 0),
                Effect::Smear { length, angle } => {
                    pass(encoder, (&now, None), size, Pass::Smear { length, angle }, 0)
                }
                Effect::Radial { amount, centre } => {
                    pass(encoder, (&now, None), size, Pass::Radial { amount, centre }, 0)
                }
                Effect::Glitch { amount, often, seed } => {
                    pass(encoder, (&now, None), size, Pass::Glitch { amount, often }, seed)
                }
                Effect::Lens { bend } => pass(encoder, (&now, None), size, Pass::Lens { bend }, 0),
                Effect::Tile { across } => pass(encoder, (&now, None), size, Pass::Tile { across }, 0),
                Effect::Kaleidoscope { wedges, turn } => pass(
                    encoder,
                    (&now, None),
                    size,
                    Pass::Kaleidoscope { wedges, turn },
                    0,
                ),
                Effect::Posterise { shades } => {
                    pass(encoder, (&now, None), size, Pass::Posterise { shades }, 0)
                }
                Effect::Halftone { size: dots, amount } => pass(
                    encoder,
                    (&now, None),
                    size,
                    Pass::Halftone { size: dots, amount },
                    0,
                ),
                Effect::Scanlines { amount, size: apart } => pass(
                    encoder,
                    (&now, None),
                    size,
                    Pass::Scanlines { amount, size: apart },
                    0,
                ),
                Effect::Leak {
                    amount,
                    colour,
                    phase,
                } => {
                    let leak = Pass::Leak {
                        amount,
                        colour,
                        phase,
                    };
                    pass(encoder, (&now, None), size, leak, 0)
                }
                Effect::Flare { amount, at } => {
                    pass(encoder, (&now, None), size, Pass::Flare { amount, at }, 0)
                }
                Effect::Speed { amount, at, seed } => {
                    pass(encoder, (&now, None), size, Pass::Speed { amount, at }, seed)
                }
                Effect::Impact { threshold, invert } => {
                    pass(encoder, (&now, None), size, Pass::Impact { threshold, invert }, 0)
                }
                Effect::Reveal {
                    done: so_far,
                    softness,
                } => {
                    let reveal = Pass::Reveal {
                        done: so_far,
                        softness,
                    };
                    pass(encoder, (&now, None), size, reveal, 0)
                }
                Effect::Motion { back } => pass(encoder, (&now, None), size, Pass::Motion { back }, 0),
                Effect::Backdrop { blur, dim, .. } => {
                    let cover = pass(encoder, (&now, None), size, Pass::Cover { dim, within }, 0);
                    // Twice over, so a wide blur has no bands.
                    let radius = blur;
                    let a = pass(encoder, (&cover, None), size, Pass::BlurAcross { radius }, 0);
                    let b = pass(encoder, (&a, None), size, Pass::BlurDown { radius }, 0);
                    let c = pass(encoder, (&b, None), size, Pass::BlurAcross { radius }, 0);
                    let d = pass(encoder, (&c, None), size, Pass::BlurDown { radius }, 0);
                    let over = pass(encoder, (&now, Some(&d)), size, Pass::Over, 0);
                    done.extend([cover, a, b, c, d]);
                    over
                }
                Effect::OldFilm {
                    amount,
                    wear,
                    flicker,
                    seed,
                } => pass(
                    encoder,
                    (&now, None),
                    size,
                    Pass::OldFilm {
                        amount,
                        wear,
                        flicker,
                    },
                    seed,
                ),
                Effect::Tape { amount, bleed, seed } => {
                    pass(encoder, (&now, None), size, Pass::Tape { amount, bleed }, seed)
                }
                Effect::Crt { amount, curve, roll } => {
                    pass(encoder, (&now, None), size, Pass::Crt { amount, curve, roll }, 0)
                }
                Effect::Turn { angle, pivot, shade } => {
                    pass(encoder, (&now, None), size, Pass::Turn { angle, pivot, shade }, 0)
                }
                Effect::Squash { x, y } => pass(encoder, (&now, None), size, Pass::Squash { x, y }, 0),
                Effect::Particles {
                    style,
                    amount,
                    speed,
                    time,
                } => {
                    let falling = Pass::Particles {
                        style,
                        amount,
                        speed,
                        time,
                    };
                    pass(encoder, (&now, None), size, falling, 0)
                }
                Effect::Dirt { amount } => pass(encoder, (&now, None), size, Pass::Dirt { amount }, 0),
                Effect::Warp {
                    style,
                    amount,
                    size: reach,
                    speed,
                    at,
                    time,
                } => {
                    let warp = Pass::Warp {
                        style,
                        amount,
                        size: reach,
                        speed,
                        at,
                        time,
                    };
                    pass(encoder, (&now, None), size, warp, 0)
                }
                Effect::Callout {
                    shape,
                    at,
                    size: big,
                    drawn,
                    colour,
                } => {
                    let callout = Pass::Callout {
                        shape,
                        at,
                        size: big,
                        drawn,
                        colour,
                    };
                    pass(encoder, (&now, None), size, callout, 0)
                }
                Effect::Progress { done, top, colour } => pass(
                    encoder,
                    (&now, None),
                    size,
                    Pass::Progress { done, top, colour },
                    0,
                ),
                Effect::Timer {
                    seconds,
                    at,
                    size: big,
                    colour,
                } => {
                    let timer = Pass::Timer {
                        seconds,
                        at,
                        size: big,
                        colour,
                    };
                    pass(encoder, (&now, None), size, timer, 0)
                }
                Effect::Rays { amount, at } => {
                    pass(encoder, (&now, None), size, Pass::Rays { amount, at }, 0)
                }
                Effect::Cartoon { amount, ink } => {
                    pass(encoder, (&now, None), size, Pass::Cartoon { amount, ink }, 0)
                }
                Effect::Neon { amount, width } => {
                    pass(encoder, (&now, None), size, Pass::Neon { amount, width }, 0)
                }
                Effect::Heat { amount, night, seed } => {
                    pass(encoder, (&now, None), size, Pass::Heat { amount, night }, seed)
                }
                Effect::Gradient {
                    amount,
                    shadows,
                    middle,
                    highlights,
                } => {
                    let map = Pass::Gradient {
                        amount,
                        shadows,
                        middle,
                        highlights,
                    };
                    pass(encoder, (&now, None), size, map, 0)
                }
                Effect::Pop { amount, hue, width } => {
                    pass(encoder, (&now, None), size, Pass::Pop { amount, hue, width }, 0)
                }
                Effect::Shape { shape, done } => {
                    pass(encoder, (&now, None), size, Pass::Shape { shape, done }, 0)
                }
                Effect::Wash { amount, colour } => {
                    pass(encoder, (&now, None), size, Pass::Wash { amount, colour }, 0)
                }
                Effect::Rewind {
                    amount,
                    stamp,
                    roll,
                    seed,
                } => pass(
                    encoder,
                    (&now, None),
                    size,
                    Pass::Rewind { amount, stamp, roll },
                    seed,
                ),
            };
            let old = std::mem::replace(&mut now, next);
            match holding && kept.is_none() {
                true => kept = Some(old),
                false => done.push(old),
            }
        }
        done.extend(kept);
        let grown = (
            room.0 as f32 / first.0.max(1) as f32,
            room.1 as f32 / first.1.max(1) as f32,
        );
        Applied { picture: now, grown }
    }

    /// One pass from `inputs` (the picture, and a second one or the same
    /// again) into `to`.
    fn pass(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        (from, with): (&Frame, &Frame),
        to: &mut Frame,
        (pass, seed, reference): (Pass, u32, f32),
    ) {
        let (w, h) = to.size();
        let linear = if self.working == Working::Linear { 1.0 } else { 0.0 };
        // Each pass its own numbers: they are written when the queue is
        // submitted, after every pass has been recorded. The seed stays
        // below 2^24, where a float holds every whole number.
        let grade = pass.grade();
        let rows = [
            pass.numbers(),
            [linear, w as f32, h as f32, (seed % (1 << 24)) as f32],
            pass.extra(),
            [reference, 0.0, 0.0, 0.0],
            pass.paint(),
            grade[0],
            grade[1],
            grade[2],
            grade[3],
            grade[4],
            grade[5],
            grade[6],
        ];
        let curves = pass.curves();
        let limits = pass.limits();
        let bytes: Vec<u8> = rows
            .as_flattened()
            .iter()
            .chain(curves.as_flattened())
            .chain(limits.as_flattened())
            .flat_map(|n| n.to_ne_bytes())
            .collect();
        let uniforms = uniform_buffer(device, PASS_BYTES);
        queue.write_buffer(&uniforms, 0, &bytes);
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("effect"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniforms.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
                texture_binding(2, from.view()),
                texture_binding(3, with.view()),
            ],
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("effect"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: to.view(),
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.draw(0..4, 0..1);
    }
}
