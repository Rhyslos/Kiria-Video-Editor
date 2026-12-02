//! The timeline's picture at a moment, described: which pictures to draw,
//! where, bottom layer first. Plain numbers, worked out without a graphics
//! card, so it can be tested anywhere and read by the viewer, by export and
//! by anything else that needs the picture.

use project::{
    Clip, ClipId, ClipKind, FrameBlend, Look, MediaId, MediaRef, Project, Rate, Sequence, SequenceId, Time,
};
use render::{Area, Colour, Part, Placement};

mod echo;
mod motion;
mod transition;

/// What to draw for one moment of a timeline.
#[derive(Debug, Clone, PartialEq)]
pub struct FrameDescription {
    /// The timeline's picture size.
    pub size: (u32, u32),
    /// Every picture of a file that is seen, in the order they are drawn
    /// (the top one last), whether in the timeline itself or in a timeline
    /// nested in it: what has to be decoded. Empty in a gap: the frame is
    /// black.
    pub layers: Vec<Layer>,
    /// How they are put together, bottom first.
    pub steps: Vec<Step>,
}

/// One thing drawn over what is below it.
#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    /// The picture `layers[i]`.
    Picture(usize),
    /// A nested timeline: its own steps put together into a picture of its
    /// own (see-through where nothing is), then placed as one picture.
    Timeline(Group),
    /// An adjustment layer: everything below it in the same picture,
    /// coloured.
    Adjust(Adjust),
}

/// A nested timeline's picture in the frame.
#[derive(Debug, Clone, PartialEq)]
pub struct Group {
    pub clip: ClipId,
    /// The size it is put together at: the nested timeline's own, scaled
    /// as the frame is (`at_size`).
    pub size: (u32, u32),
    /// What it is made of, bottom first; areas are in its own picture.
    pub steps: Vec<Step>,
    /// Where the shown part of its picture lands in the frame.
    pub area: Area,
    pub part: Part,
    pub opacity: f32,
    pub colour: Colour,
    /// Its picture effects, in order, after its colour.
    pub effects: Vec<render::Effect>,
    /// How it mixes with what is below it.
    pub mode: render::Mode,
}

/// What an adjustment layer does to everything below it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Adjust {
    pub clip: ClipId,
    /// How much of the coloured picture shows over the picture as it was.
    pub opacity: f32,
    pub colour: Colour,
}

impl FrameDescription {
    /// The same picture drawn at another size (a preview smaller than the
    /// timeline's): everything keeps its place in the frame, and nested
    /// timelines are put together at the same scale.
    pub fn at_size(mut self, size: (u32, u32)) -> FrameDescription {
        let x = size.0 as f32 / self.size.0.max(1) as f32;
        let y = size.1 as f32 / self.size.1.max(1) as f32;
        for layer in &mut self.layers {
            layer.area = layer.area.scaled(x, y);
        }
        scale_groups(&mut self.steps, x, y);
        self.size = size;
        self
    }

    /// A frame of `size` that is one picture filling it, as it is: no
    /// colour, effects or blending (a frame put together ahead of time).
    pub fn filled(size: (u32, u32)) -> FrameDescription {
        let whole = Area::fitted(size, size);
        FrameDescription {
            size,
            layers: vec![Layer {
                clip: ClipId(0),
                media: MediaId(0),
                stream: 0,
                source_time: Time::ZERO,
                area: whole,
                part: Part::WHOLE,
                opacity: 1.0,
                colour: Colour::NEUTRAL,
                effects: Vec::new(),
                mode: render::Mode::Normal,
                blend: None,
                title: None,
            }],
            steps: vec![Step::Picture(0)],
        }
    }

    /// Whether anything is drawn that has to come from a nested timeline
    /// or be coloured by an adjustment layer.
    pub fn is_flat(&self) -> bool {
        self.steps.iter().all(|step| matches!(step, Step::Picture(_)))
    }
}

fn scale_groups(steps: &mut [Step], x: f32, y: f32) {
    for step in steps {
        if let Step::Timeline(group) = step {
            group.area = group.area.scaled(x, y);
            group.size = (
                ((group.size.0 as f32 * x).round() as u32).max(1),
                ((group.size.1 as f32 * y).round() as u32).max(1),
            );
            scale_groups(&mut group.steps, x, y);
        }
    }
}

/// One clip's picture in the frame.
#[derive(Debug, Clone, PartialEq)]
pub struct Layer {
    pub clip: ClipId,
    pub media: MediaId,
    /// Which stream of the file holds the picture.
    pub stream: u32,
    /// Time in the file, from its start.
    pub source_time: Time,
    /// Where the shown part of the picture lands in the frame.
    pub area: Area,
    /// The part of the upright picture shown, in 0-1 of its width and height.
    pub part: Part,
    /// 1 hides what is below it, 0 is not seen at all.
    pub opacity: f32,
    /// Its quick colour.
    pub colour: Colour,
    /// Its picture effects, in order, after its colour: drawn upright at
    /// the size it takes in the frame, changed, then placed.
    pub effects: Vec<render::Effect>,
    /// How it mixes with what is below it.
    pub mode: render::Mode,
    /// With frame blending on and the moment between two recorded frames:
    /// the next frame to mix in, and how much of it.
    pub blend: Option<Blend>,
    /// A title's words, drawn instead of a file's picture (its `media` is
    /// none): its area is where the part of the frame they cover lands.
    pub title: Option<Box<crate::title::TitleLayer>>,
}

/// The second picture of a blended layer: the recorded frame after the one
/// on screen at the layer's moment, and its share of the mix.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Blend {
    /// When the next frame starts in the file.
    pub next: Time,
    /// How far the moment is from the frame on screen towards the next
    /// one: above 0 and below 1.
    pub weight: f32,
}

/// Where `at` (in a file recorded at `rate`) lies between two recorded
/// frames: `None` exactly on one (a clip slowed to a speed that suits its
/// frame rate, such as 120 fps at half speed on 60 fps, always is).
pub fn blend_at(at: Time, rate: Rate) -> Option<Blend> {
    let frame = rate.frame_at(at);
    let past = at - rate.frame_start(frame);
    if past <= Time::ZERO {
        return None;
    }
    // past / frame length = past * rate, exactly, then as a share.
    let share = i128::from(past.num()) * i128::from(rate.num());
    let whole = i128::from(past.den()) * i128::from(rate.den());
    let weight = (share as f64 / whole as f64) as f32;
    (weight > 0.0 && weight < 1.0).then_some(Blend {
        next: rate.frame_start(frame + 1),
        weight,
    })
}

impl Layer {
    /// Whether nothing below this layer can be seen in a frame of `frame` pixels.
    pub fn hides_what_is_below(&self, frame: (u32, u32)) -> bool {
        // Any mode but over lets what is below show through.
        self.opacity >= 1.0
            && self.mode == render::Mode::Normal
            && self.area.covers(frame)
            && !self.effects.iter().any(render::Effect::leaves_holes)
    }
}

/// What is seen at `at`: every video track that isn't hidden contributes the
/// clip it has there, lower tracks first. A nested timeline contributes
/// what is seen in it at its moment, put together and placed as one
/// picture; an adjustment layer colours what is below it. Layers that can't
/// be seen, because one above them fills the frame, are left out, so
/// nothing is decoded only to be painted over.
pub fn describe(project: &Project, sequence: &Sequence, at: Time) -> FrameDescription {
    let size = (sequence.settings.width, sequence.settings.height);
    let (nodes, _) = seen(project, sequence, at, 0);
    let mut layers = Vec::new();
    let steps = flatten(nodes, &mut layers);
    FrameDescription { size, layers, steps }
}

/// What is seen in a timeline before it is numbered: a tree.
enum Node {
    Picture(Layer),
    Timeline(Group, Vec<Node>),
    Adjust(Adjust),
}

/// What is seen in `sequence` at `at`, bottom first, and whether it fills
/// its whole frame with nothing see-through.
fn seen(project: &Project, sequence: &Sequence, at: Time, depth: usize) -> (Vec<Node>, bool) {
    let size = (sequence.settings.width, sequence.settings.height);
    let mut nodes = Vec::new();
    let mut opaque = false;
    // From the top down, stopping at the first layer that hides the rest.
    for track in sequence.video_tracks.iter().rev().filter(|track| !track.hidden) {
        // Across a transition: both pictures, never hiding what is below.
        if let Some(across) = project::transitions::across(track, at) {
            let rate = sequence.settings.frame_rate;
            let mut both = transition::layers(project, &across, rate, size, at);
            // Drawn bottom first, gathered top first.
            both.reverse();
            nodes.extend(both.into_iter().map(Node::Picture));
            continue;
        }
        let Some(clip) = track
            .clips
            .iter()
            .find(|clip| clip.start <= at && at < clip.end())
        else {
            continue;
        };
        let hides = match clip.kind {
            ClipKind::File => {
                let Some((media, layer)) = project
                    .media
                    .get(&clip.media)
                    .and_then(|media| Some((media, layer(clip, media, size, at)?)))
                else {
                    continue;
                };
                if layer.opacity <= 0.0 {
                    continue;
                }
                // With its echo's copies, bottom first.
                let drawn = echo::layers(clip, media, size, at, layer);
                let hides = drawn
                    .first()
                    .is_some_and(|bottom| bottom.hides_what_is_below(size));
                nodes.extend(drawn.into_iter().rev().map(Node::Picture));
                hides
            }
            ClipKind::Timeline(id) => {
                let Some((group, inner, inner_opaque)) = nested(project, clip, id, size, at, depth) else {
                    continue;
                };
                let hides = inner_opaque
                    && group.opacity >= 1.0
                    && group.mode == render::Mode::Normal
                    && group.area.covers(size)
                    && !group.effects.iter().any(render::Effect::leaves_holes);
                nodes.push(Node::Timeline(group, inner));
                hides
            }
            ClipKind::Title => {
                if let Some(layer) = title_layer(clip, size, at).filter(|l| l.opacity > 0.0) {
                    nodes.push(Node::Picture(layer));
                }
                // Mostly see-through: what is below always shows.
                false
            }
            ClipKind::Adjustment => {
                let look = clip.look_at(at);
                let adjust = Adjust {
                    clip: clip.id,
                    opacity: faded(clip, at, fraction(look.opacity)),
                    colour: colour(&look),
                };
                if adjust.opacity > 0.0 && !adjust.colour.is_neutral() {
                    nodes.push(Node::Adjust(adjust));
                }
                false
            }
        };
        if hides {
            opaque = true;
            break;
        }
    }
    nodes.reverse();
    // An adjustment layer with nothing below it has nothing to colour.
    let first_picture = nodes
        .iter()
        .position(|node| !matches!(node, Node::Adjust(_)))
        .unwrap_or(nodes.len());
    nodes.drain(..first_picture);
    (nodes, opaque)
}

/// A nested timeline's clip at `at`: its group (without steps yet), what is
/// seen in it at its moment, and whether that fills its frame. Nothing
/// when nothing of it is seen, or it is nested deeper than is followed.
fn nested(
    project: &Project,
    clip: &Clip,
    id: SequenceId,
    frame: (u32, u32),
    at: Time,
    depth: usize,
) -> Option<(Group, Vec<Node>, bool)> {
    if depth >= crate::timeline::DEEPEST {
        return None;
    }
    let inner = project.sequence(id)?;
    let look = clip.look_at(at);
    let opacity = faded(clip, at, fraction(look.opacity));
    if opacity <= 0.0 {
        return None;
    }
    let (nodes, opaque) = seen(project, inner, clip.source_at(at), depth + 1);
    if nodes.is_empty() {
        return None;
    }
    let size = (inner.settings.width.max(1), inner.settings.height.max(1));
    let group = Group {
        clip: clip.id,
        size,
        steps: Vec::new(),
        area: shown_area(&look, size, frame),
        part: shown_part(&look),
        opacity,
        colour: colour(&look),
        effects: in_the_frame(
            effects(clip, at, &|when| shown_area(&clip.look_at(when), size, frame)),
            shown_area(&look, size, frame),
            frame,
        ),
        mode: mode(clip.mode),
    };
    Some((group, nodes, opaque))
}

/// Numbers the pictures in drawing order and turns the tree into steps.
fn flatten(nodes: Vec<Node>, layers: &mut Vec<Layer>) -> Vec<Step> {
    nodes
        .into_iter()
        .map(|node| match node {
            Node::Picture(layer) => {
                layers.push(layer);
                Step::Picture(layers.len() - 1)
            }
            Node::Timeline(group, inner) => Step::Timeline(Group {
                steps: flatten(inner, layers),
                ..group
            }),
            Node::Adjust(adjust) => Step::Adjust(adjust),
        })
        .collect()
}

/// `clip`'s picture at `at`, or nothing when its file has no picture.
fn layer(clip: &Clip, media: &MediaRef, frame: (u32, u32), at: Time) -> Option<Layer> {
    // Its look at this moment: keyframes give the numbers that change.
    layer_seen(clip, media, frame, at, clip.look_at(at), clip.source_at(at))
}

/// `clip`'s picture at `at` with `look`, showing its file at `source_time`.
fn layer_seen(
    clip: &Clip,
    media: &MediaRef,
    frame: (u32, u32),
    at: Time,
    look: Look,
    source_time: Time,
) -> Option<Layer> {
    let video = media.info.video.as_ref()?;
    let part = shown_part(&look);
    let area = shown_area(&look, video.display_size(), frame);
    Some(Layer {
        clip: clip.id,
        media: clip.media,
        stream: clip.stream,
        source_time,
        area,
        part,
        opacity: faded(clip, at, fraction(look.opacity)),
        colour: colour(&look),
        effects: in_the_frame(
            effects(clip, at, &|when| {
                if when == at {
                    area
                } else {
                    shown_area(&clip.look_at(when), video.display_size(), frame)
                }
            }),
            area,
            frame,
        ),
        mode: mode(clip.mode),
        blend: match clip.blend {
            FrameBlend::Blend => blend_at(source_time, video.frame_rate),
            FrameBlend::Off => None,
        },
        title: None,
    })
}

/// `opacity` with `clip`'s picture fades at `at` (timeline time): see-through
/// at its faded ends ([`project::fades::PictureFades::level`]).
fn faded(clip: &Clip, at: Time, opacity: f32) -> f32 {
    if !clip.fades.is_faded() {
        return opacity;
    }
    let from_start = (at - clip.start).as_secs_f64();
    opacity * clip.fades.level(from_start, clip.duration.as_secs_f64()) as f32
}

/// A title's words at `at`: placed as a picture the size of the frame
/// would be, of which only the part they cover (and its look leaves) is
/// drawn. Nothing when that is nothing.
fn title_layer(clip: &Clip, frame: (u32, u32), at: Time) -> Option<Layer> {
    let words = clip.title.as_deref()?;
    let look = clip.look_at(at);
    let covered = crate::title::bounds(words, frame)?;
    let shown = crate::title::overlap(shown_part(&look), covered)?;
    let area = Area::of_part(placement(&look, frame, frame), shown);
    Some(Layer {
        clip: clip.id,
        media: clip.media,
        stream: 0,
        source_time: Time::ZERO,
        area,
        part: Part::WHOLE,
        opacity: faded(clip, at, fraction(look.opacity)),
        colour: colour(&look),
        effects: in_the_frame(
            effects(clip, at, &|when| {
                let look = clip.look_at(when);
                Area::of_part(placement(&look, frame, frame), shown_part(&look))
            }),
            area,
            frame,
        ),
        mode: mode(clip.mode),
        blend: None,
        title: Some(Box::new(crate::title::TitleLayer {
            title: words.clone(),
            frame,
            region: shown,
        })),
    })
}

/// A clip's picture effects that are switched on, as the shaders take them
/// at `at` (a time of the timeline the clip is on). Sizes become reference
/// pixels (of 1080 lines). Grain's pattern follows the moment of the file,
/// so the same frame always has the same grain, in preview and export.
/// `area_at` is where the picture is in the frame at a moment, for motion
/// blur.
fn effects(clip: &Clip, at: Time, area_at: &dyn Fn(Time) -> Area) -> Vec<render::Effect> {
    let mut passes = graded_and_effects(clip, at);
    crate::frame::motion::blur(clip, at, area_at, &mut passes, graded_and_effects);
    passes
}

/// Its grade first, layer by layer, then its effects.
fn graded_and_effects(clip: &Clip, at: Time) -> Vec<render::Effect> {
    let mut passes: Vec<render::Effect> = clip
        .grade
        .applied()
        .map(|layer| render::Effect::Grade(grade_numbers(layer)))
        .collect();
    passes.extend(effect_passes(clip, at));
    passes
}

/// `effects` with an outline's and a shadow's sizes made those of the
/// frame (`frame` pixels, the picture placed at `area`) rather than of the
/// picture: a line around a small facecam is as thick as one around the
/// whole frame. Every other effect keeps sizes of its own picture.
fn in_the_frame(effects: Vec<render::Effect>, area: Area, frame: (u32, u32)) -> Vec<render::Effect> {
    let tall = area.size().1;
    if tall <= 0.0 {
        return effects;
    }
    // Pictures shown tiny would ask for room far larger than themselves.
    let by = (frame.1 as f32 / tall).min(FRAMED_MOST);
    effects
        .into_iter()
        .map(|effect| match effect {
            render::Effect::Outline { width, colour } => render::Effect::Outline {
                width: width * by,
                colour,
            },
            render::Effect::Shadow {
                amount,
                softness,
                offset,
                colour,
            } => render::Effect::Shadow {
                amount,
                softness: softness * by,
                offset: (offset.0 * by, offset.1 * by),
                colour,
            },
            render::Effect::Backdrop { blur, dim, .. } => render::Effect::Backdrop {
                blur,
                dim,
                room: backdrop_room(area, frame),
            },
            other => other,
        })
        .collect()
}

/// How far past a picture placed at `area` in a frame of `frame` pixels a
/// backdrop must reach, across and down, to fill the frame: the wider gap
/// on each axis, in reference pixels of the picture (1080 to its height).
/// None where the picture already fills it.
fn backdrop_room(area: Area, frame: (u32, u32)) -> (f32, f32) {
    let corners = [
        area.origin,
        (area.origin.0 + area.across.0, area.origin.1 + area.across.1),
        (area.origin.0 + area.down.0, area.origin.1 + area.down.1),
        (
            area.origin.0 + area.across.0 + area.down.0,
            area.origin.1 + area.across.1 + area.down.1,
        ),
    ];
    let most = |f: fn(&(f32, f32)) -> f32, max: bool| {
        corners
            .iter()
            .map(f)
            .fold(if max { f32::MIN } else { f32::MAX }, |a, b| {
                if max { a.max(b) } else { a.min(b) }
            })
    };
    let (left, right) = (most(|c| c.0, false), most(|c| c.0, true));
    let (top, bottom) = (most(|c| c.1, false), most(|c| c.1, true));
    let gap = |near: f32, far: f32, side: u32| near.max(side as f32 - far).max(0.0);
    let tall = area.size().1;
    if tall <= 0.0 {
        return (0.0, 0.0);
    }
    let per = 1080.0 / tall;
    // A pixel over, so rounding never leaves a line at the edge.
    let room = |g: f32| if g < 0.5 { 0.0 } else { (g + 1.0) * per };
    (room(gap(left, right, frame.0)), room(gap(top, bottom, frame.1)))
}

/// The most an outline or a shadow is enlarged by for a small picture.
const FRAMED_MOST: f32 = 20.0;

/// A grade layer's curves sampled as the shader takes them, or none when
/// they are straight.
fn curve_samples(curves: &project::Curves) -> Option<[[f32; 4]; render::effects::CURVE_SAMPLES]> {
    if curves.is_plain() {
        return None;
    }
    let mut rows = [[0.0f32; 4]; render::effects::CURVE_SAMPLES];
    for (i, row) in rows.iter_mut().enumerate() {
        let x = i as f64 / (render::effects::CURVE_SAMPLES - 1) as f64;
        *row = curves.all().map(|c| c.at(x) as f32);
    }
    Some(rows)
}

/// A grade layer's numbers as the shader takes them.
pub fn grade_numbers(layer: &project::GradeLayer) -> render::GradeNumbers {
    let p = &layer.primary;
    let wheel = |w: project::Wheel| {
        [
            fraction(w.red),
            fraction(w.green),
            fraction(w.blue),
            fraction(w.brightness),
        ]
    };
    let balance = Colour::from_sliders(0.0, 0.0, 0.0, fraction(p.temperature), fraction(p.tint)).gains;
    render::GradeNumbers {
        shadows_wheel: wheel(p.shadows_wheel),
        midtones_wheel: wheel(p.midtones_wheel),
        highlights_wheel: wheel(p.highlights_wheel),
        overall_wheel: wheel(p.overall_wheel),
        exposure: fraction(p.exposure),
        contrast: fraction(p.contrast),
        pivot: fraction(p.pivot),
        saturation: fraction(p.saturation),
        balance,
        highlights: fraction(p.highlights),
        shadows: fraction(p.shadows),
        curves: curve_samples(&layer.curves),
        limits: limits(layer),
    }
}

/// Where a grade layer applies, as the shader's `limits` rows.
fn limits(layer: &project::GradeLayer) -> [[f32; 4]; 4] {
    let mut rows = [[0.0f32; 4]; 4];
    if let Some(r) = &layer.range {
        rows[0] = [fraction(r.hue), fraction(r.hue_width), fraction(r.softness), 1.0];
        rows[1] = [
            fraction(r.saturation_low),
            fraction(r.saturation_high),
            fraction(r.lightness_low),
            fraction(r.lightness_high),
        ];
    }
    if let Some(m) = &layer.mask {
        let masked = mask_rows(m);
        rows[2] = masked[2];
        rows[3] = masked[3];
    }
    rows
}

/// A clip's own picture effects, as passes.
fn effect_passes(clip: &Clip, at: Time) -> Vec<render::Effect> {
    let seed = (clip.source_at(at).as_secs_f64() * 1200.0)
        .round()
        .rem_euclid(f64::from(1 << 24)) as u32;
    // How far through the clip `at` is, eased in and out (motion effects),
    // and the seconds since its start (shake).
    let since = (at - clip.start).as_secs_f64().max(0.0);
    let length = clip.duration.as_secs_f64();
    let through = if length > 0.0 {
        (since / length).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let eased = (through * through * (3.0 - 2.0 * through)) as f32;
    // Settings that change over the clip are read at the moment of the file.
    let source = clip.source_at(at);
    let mut passes = Vec::new();
    for effect in clip.effects.applied() {
        let kind = effect.kind_at(source);
        // A masked effect's passes go between a mask's start and end.
        let first_pass = passes.len();
        let mask = effect
            .mask_at(source)
            .filter(|_| project::Effect::can_be_masked(&kind));
        let pass = match kind {
            project::EffectKind::Vignette(v) => render::Effect::Vignette {
                amount: fraction(v.amount),
                size: fraction(v.size),
                softness: fraction(v.softness),
            },
            project::EffectKind::Grain(g) => render::Effect::Grain {
                amount: fraction(g.amount),
                size: 1.0 + 3.0 * fraction(g.size),
                seed,
            },
            project::EffectKind::Sharpen(s) => render::Effect::Sharpen {
                amount: fraction(s.amount),
                radius: 0.5 + 2.5 * fraction(s.radius),
            },
            project::EffectKind::Glow(g) => render::Effect::Glow {
                amount: fraction(g.amount),
                threshold: fraction(g.threshold),
                radius: 2.0 + 58.0 * fraction(g.radius),
            },
            project::EffectKind::Blur(b) => render::Effect::Blur {
                radius: 2.0 + 118.0 * fraction(b.radius),
                spot: spot(&b.spot),
            },
            project::EffectKind::Pixelate(p) => render::Effect::Pixelate {
                size: 4.0 + 96.0 * fraction(p.size),
                spot: spot(&p.spot),
            },
            project::EffectKind::Zoom(z) => render::Effect::Move {
                scale: 1.0 + 2.0 * fraction(z.amount) * eased,
                fixed: (fraction(z.x), fraction(z.y)),
                turn: 0.0,
                shift: (0.0, 0.0),
            },
            project::EffectKind::Shake(s) => shake(fraction(s.amount), fraction(s.speed), since),
            project::EffectKind::Stabilise(s) => {
                let scale = 1.0 + 0.5 * fraction(s.zoom);
                // The view's middle, kept where the enlarged picture still
                // covers the whole frame.
                let room = 0.5 - 0.5 / scale;
                let middle = |at: i32| (fraction(at) - 0.5).clamp(-room, room);
                render::Effect::Move {
                    scale,
                    fixed: (0.5, 0.5),
                    turn: 0.0,
                    shift: (middle(s.x), middle(s.y)),
                }
            }
            project::EffectKind::Pan(p) => {
                let scale = 1.0 + fraction(p.zoom);
                // The view's middle, kept where the enlarged picture still
                // covers the whole frame.
                let room = 0.5 / scale;
                let middle = |from: i32, to: i32| {
                    let at = fraction(from) + (fraction(to) - fraction(from)) * eased;
                    at.clamp(room, 1.0 - room) - 0.5
                };
                render::Effect::Move {
                    scale,
                    fixed: (0.5, 0.5),
                    turn: 0.0,
                    shift: (middle(p.from_x, p.to_x), middle(p.from_y, p.to_y)),
                }
            }
            project::EffectKind::Mirror(m) => render::Effect::Mirror {
                across: m.is_across(),
                down: m.is_down(),
            },
            project::EffectKind::Corners(c) => render::Effect::Corners {
                radius: fraction(c.radius),
            },
            project::EffectKind::Outline(o) => render::Effect::Outline {
                width: 1.0 + 39.0 * fraction(o.width),
                colour: paint(o.colour),
            },
            project::EffectKind::Shadow(s) => {
                let distance = 100.0 * fraction(s.distance);
                let (down, across) = (std::f32::consts::TAU * fraction(s.direction)).sin_cos();
                render::Effect::Shadow {
                    amount: fraction(s.amount),
                    softness: 60.0 * fraction(s.softness),
                    offset: (across * distance, down * distance),
                    colour: paint(s.colour),
                }
            }
            project::EffectKind::Key(k) => render::Effect::Key {
                tolerance: fraction(k.tolerance),
                softness: fraction(k.softness),
                spill: fraction(k.spill),
                // Compared as shown, not as light.
                colour: [k.colour.red, k.colour.green, k.colour.blue].map(fraction),
            },
            project::EffectKind::Letterbox(l) => render::Effect::Letterbox {
                ratio: l.width_per_height() as f32,
            },
            project::EffectKind::Mono(a) => render::Effect::Mono {
                amount: fraction(a.amount),
            },
            project::EffectKind::Sepia(a) => render::Effect::Sepia {
                amount: fraction(a.amount),
            },
            project::EffectKind::Invert(a) => render::Effect::Invert {
                amount: fraction(a.amount),
            },
            project::EffectKind::Duotone(d) => render::Effect::Duotone {
                amount: fraction(d.amount),
                shadows: paint(d.shadows),
                highlights: paint(d.highlights),
            },
            project::EffectKind::Split(s) => {
                let distance = 20.0 * fraction(s.amount);
                let (down, across) = (std::f32::consts::TAU * fraction(s.direction)).sin_cos();
                render::Effect::Split {
                    offset: (across * distance, down * distance),
                }
            }
            project::EffectKind::Smear(s) => render::Effect::Smear {
                length: 120.0 * fraction(s.amount),
                angle: std::f32::consts::TAU * fraction(s.direction),
            },
            project::EffectKind::Radial(r) => render::Effect::Radial {
                amount: 0.5 * fraction(r.amount),
                centre: (fraction(r.x), fraction(r.y)),
            },
            project::EffectKind::Glitch(g) => render::Effect::Glitch {
                amount: fraction(g.amount),
                often: fraction(g.often),
                seed,
            },
            project::EffectKind::Lens(l) => render::Effect::Lens {
                bend: l.signed() as f32,
            },
            project::EffectKind::Tile(t) => render::Effect::Tile {
                across: t.across() as f32,
            },
            project::EffectKind::Kaleidoscope(k) => render::Effect::Kaleidoscope {
                wedges: k.wedges() as f32,
                turn: std::f32::consts::TAU * fraction(k.turn),
            },
            project::EffectKind::Posterise(p) => render::Effect::Posterise {
                shades: p.shades() as f32,
            },
            project::EffectKind::Halftone(h) => render::Effect::Halftone {
                size: 4.0 + 36.0 * fraction(h.size),
                amount: fraction(h.amount),
            },
            project::EffectKind::Scanlines(s) => render::Effect::Scanlines {
                amount: fraction(s.amount),
                size: 2.0 + 10.0 * fraction(s.size),
            },
            project::EffectKind::Leak(l) => render::Effect::Leak {
                amount: fraction(l.amount),
                colour: paint(l.colour),
                // At full speed once across in two seconds of the clip.
                phase: (since * f64::from(fraction(l.speed)) * 0.5).fract() as f32,
            },
            project::EffectKind::Flare(f) => render::Effect::Flare {
                amount: fraction(f.amount),
                at: (fraction(f.x), fraction(f.y)),
            },
            project::EffectKind::Speed(s) => render::Effect::Speed {
                amount: fraction(s.amount),
                at: (fraction(s.x), fraction(s.y)),
                seed,
            },
            // How far it reaches is set once the picture's place in the
            // frame is known (`in_the_frame`).
            project::EffectKind::Backdrop(b) => render::Effect::Backdrop {
                blur: 2.0 + 118.0 * fraction(b.blur),
                dim: fraction(b.dim),
                room: (0.0, 0.0),
            },
            project::EffectKind::OldFilm(f) => render::Effect::OldFilm {
                amount: fraction(f.amount),
                wear: fraction(f.wear),
                flicker: fraction(f.flicker),
                seed,
            },
            project::EffectKind::Tape(t) => render::Effect::Tape {
                amount: fraction(t.amount),
                bleed: fraction(t.bleed),
                seed,
            },
            project::EffectKind::Crt(c) => render::Effect::Crt {
                amount: fraction(c.amount),
                curve: fraction(c.curve),
                // A bar rolls down every four seconds.
                roll: (since / 4.0).fract() as f32,
            },
            project::EffectKind::Cartoon(c) => render::Effect::Cartoon {
                amount: fraction(c.amount),
                ink: fraction(c.ink),
            },
            project::EffectKind::Neon(n) => render::Effect::Neon {
                amount: fraction(n.amount),
                width: fraction(n.width),
            },
            project::EffectKind::Thermal(a) => render::Effect::Heat {
                amount: fraction(a.amount),
                night: false,
                seed,
            },
            project::EffectKind::Night(a) => render::Effect::Heat {
                amount: fraction(a.amount),
                night: true,
                seed,
            },
            project::EffectKind::Gradient(g) => render::Effect::Gradient {
                amount: fraction(g.amount),
                shadows: paint(g.shadows),
                middle: paint(g.middle),
                highlights: paint(g.highlights),
            },
            project::EffectKind::Pop(p) => render::Effect::Pop {
                amount: fraction(p.amount),
                hue: fraction(p.hue),
                width: 0.25 * fraction(p.width),
            },
            project::EffectKind::Snow(p)
            | project::EffectKind::Rain(p)
            | project::EffectKind::Confetti(p)
            | project::EffectKind::Sparks(p)
            | project::EffectKind::Embers(p)
            | project::EffectKind::Dust(p) => render::Effect::Particles {
                style: match kind {
                    project::EffectKind::Snow(_) => 0,
                    project::EffectKind::Rain(_) => 1,
                    project::EffectKind::Confetti(_) => 2,
                    project::EffectKind::Sparks(_) => 3,
                    project::EffectKind::Embers(_) => 4,
                    _ => 5,
                },
                amount: fraction(p.amount),
                speed: fraction(p.speed),
                time: since as f32,
            },
            project::EffectKind::Dirt(a) => render::Effect::Dirt {
                amount: fraction(a.amount),
            },
            project::EffectKind::Rays(r) => render::Effect::Rays {
                amount: fraction(r.amount),
                at: (fraction(r.x), fraction(r.y)),
            },
            project::EffectKind::Ring(c) | project::EffectKind::Frame(c) | project::EffectKind::Arrow(c) => {
                render::Effect::Callout {
                    shape: match kind {
                        project::EffectKind::Ring(_) => 0,
                        project::EffectKind::Frame(_) => 1,
                        _ => 2,
                    },
                    at: (fraction(c.x), fraction(c.y)),
                    size: fraction(c.size),
                    // Drawn on over the clip's first half second.
                    drawn: (since / 0.5).min(1.0) as f32,
                    colour: paint(c.colour),
                }
            }
            project::EffectKind::Progress(b) => render::Effect::Progress {
                done: through as f32,
                top: b.top >= 500_000,
                colour: paint(b.colour),
            },
            project::EffectKind::Timer(t) => render::Effect::Timer {
                seconds: if t.count_up >= 500_000 {
                    since.floor() as f32
                } else {
                    (length - since).max(0.0) as f32
                },
                at: (fraction(t.x), fraction(t.y)),
                size: fraction(t.size),
                colour: paint(t.colour),
            },
            project::EffectKind::Wave(f)
            | project::EffectKind::Haze(f)
            | project::EffectKind::Frost(f)
            | project::EffectKind::Drift(f) => render::Effect::Warp {
                style: match kind {
                    project::EffectKind::Wave(_) => 0,
                    project::EffectKind::Haze(_) => 4,
                    project::EffectKind::Frost(_) => 5,
                    _ => 6,
                },
                amount: fraction(f.amount),
                size: fraction(f.size),
                speed: fraction(f.speed),
                at: (0.5, 0.5),
                time: since as f32,
            },
            project::EffectKind::Ripple(r) => render::Effect::Warp {
                style: 1,
                amount: fraction(r.amount),
                size: fraction(r.size),
                speed: fraction(r.speed),
                at: (fraction(r.x), fraction(r.y)),
                time: since as f32,
            },
            project::EffectKind::Swirl(t) | project::EffectKind::Bulge(t) => render::Effect::Warp {
                style: if matches!(kind, project::EffectKind::Swirl(_)) {
                    2
                } else {
                    3
                },
                amount: t.signed() as f32,
                size: fraction(t.radius),
                speed: 0.0,
                at: (fraction(t.x), fraction(t.y)),
                time: 0.0,
            },
            project::EffectKind::Strobe(s) => render::Effect::Wash {
                amount: if s.dark(since) { fraction(s.amount) } else { 0.0 },
                colour: [0.0; 3],
            },
            project::EffectKind::Pulse(p) => render::Effect::Move {
                scale: 1.0 + 0.25 * fraction(p.zoom) * fraction(p.beat),
                fixed: (0.5, 0.5),
                turn: 0.0,
                shift: (0.0, 0.0),
            },
            project::EffectKind::Flash(f) => render::Effect::Wash {
                amount: f.strength(since) as f32,
                colour: paint(f.colour),
            },
            project::EffectKind::Rewind(r) => render::Effect::Rewind {
                amount: fraction(r.amount),
                stamp: r.has_stamp(),
                // The band of noise rolls up the picture every 1.5 seconds.
                roll: (since / 1.5).fract() as f32,
                seed,
            },
            project::EffectKind::Impact(i) => render::Effect::Impact {
                threshold: fraction(i.threshold),
                invert: i.is_inverted(),
            },
            // Drawn as copies of the clip at earlier moments (`echo`).
            project::EffectKind::Echo(_) => continue,
            // Worked out once every pass is known (`motion::blur`).
            project::EffectKind::Motion(_) => render::Effect::Motion {
                back: render::Effect::STILL,
            },
        };
        passes.push(pass);
        if let project::EffectKind::Pulse(p) = kind
            && p.flash > 0
            && p.beat > 0
        {
            passes.push(render::Effect::Wash {
                amount: fraction(p.flash) * fraction(p.beat),
                colour: [1.0, 1.0, 1.0],
            });
        }
        if let (project::EffectKind::Zoom(z), render::Effect::Move { scale, .. }) = (kind, pass)
            && z.sharpen > 0
        {
            passes.push(zoom_sharpened(fraction(z.sharpen), scale));
        }
        if let Some(mask) = mask {
            passes.insert(first_pass, render::Effect::MaskStart);
            let rows = mask_rows(&mask);
            passes.push(render::Effect::MaskEnd {
                mask: [rows[2], rows[3]],
            });
        }
    }
    passes
}

/// A mask as a grade's limit rows take it (rows 2 and 3).
fn mask_rows(m: &project::grade::Mask) -> [[f32; 4]; 4] {
    let mut rows = [[0.0f32; 4]; 4];
    rows[2] = [
        fraction(m.x),
        fraction(m.y),
        fraction(m.width),
        fraction(m.height),
    ];
    let shape = match m.shape {
        project::MaskShape::Ellipse => 1.0,
        project::MaskShape::Rectangle => 2.0,
    };
    let turn = (f64::from(m.turn) / 1_000_000.0).to_radians() as f32;
    rows[3] = [turn, fraction(m.feather), if m.invert { 1.0 } else { 0.0 }, shape];
    rows
}

/// The detail brought back into a picture enlarged `scale` times by a
/// zoom, `sharpen` (0-1) of it: none before it zooms, all of it from twice
/// the size on, over the size of the softening the enlarging brings.
fn zoom_sharpened(sharpen: f32, scale: f32) -> render::Effect {
    render::Effect::Sharpen {
        amount: sharpen * (scale - 1.0).clamp(0.0, 1.0),
        radius: (0.5 * scale).clamp(0.5, 3.0),
    }
}

/// An effect's colour as light: each of red, green and blue as shown,
/// turned into light by the reference display's curve, as the pictures are.
fn paint(colour: project::effects::Paint) -> [f32; 3] {
    [colour.red, colour.green, colour.blue].map(|v| fraction(v).clamp(0.0, 1.0).powf(2.4))
}

/// A blend mode as the compositor takes it.
fn mode(mode: project::BlendMode) -> render::Mode {
    match mode {
        project::BlendMode::Normal => render::Mode::Normal,
        project::BlendMode::Add => render::Mode::Add,
        project::BlendMode::Screen => render::Mode::Screen,
        project::BlendMode::Multiply => render::Mode::Multiply,
        project::BlendMode::Lighten => render::Mode::Lighten,
    }
}

/// A camera shake `since` seconds into the clip: a smooth wander and tilt
/// (sums of slow waves, the same at the same moment every time), the
/// picture enlarged just enough to keep its edges out of sight.
fn shake(amount: f32, speed: f32, since: f64) -> render::Effect {
    let t = since * f64::from(0.5 + 5.5 * speed);
    let wave = |a: f64, b: f64, c: f64| {
        ((t * 2.1 + a).sin() * 0.5 + (t * 3.7 + b).sin() * 0.3 + (t * 7.9 + c).sin() * 0.2) as f32
    };
    render::Effect::Move {
        scale: 1.0 + amount * 0.1,
        fixed: (0.5, 0.5),
        turn: amount * 0.02 * wave(2.0, 0.4, 1.1),
        shift: (
            amount * 0.03 * wave(0.0, 1.3, 2.1),
            amount * 0.03 * wave(4.2, 0.7, 3.3),
        ),
    }
}

/// A box of a picture as the shaders take it: its edges, 0-1.
fn spot(spot: &project::effects::Spot) -> render::Spot {
    render::Spot {
        left: fraction(spot.left),
        top: fraction(spot.top),
        right: fraction(spot.left + spot.width),
        bottom: fraction(spot.top + spot.height),
    }
}

/// One of a look's whole numbers (millionths) as a fraction.
fn fraction(value: i32) -> f32 {
    (f64::from(value) / f64::from(project::look::ONE)) as f32
}

/// Where a clip's whole picture sits in a frame of `frame` pixels: fitted,
/// then sized, moved and turned as its look says.
pub fn placement(look: &Look, picture: (u32, u32), frame: (u32, u32)) -> Placement {
    let fitted = Area::fitted(picture, frame);
    let (w, h) = fitted.size();
    let scale = fraction(look.scale);
    let (fw, fh) = (frame.0 as f32, frame.1 as f32);
    Placement {
        centre: (fw * (0.5 + fraction(look.x)), fh * (0.5 + fraction(look.y))),
        size: (w * scale, h * scale),
        degrees: fraction(look.turn),
    }
}

/// Where what is seen of a clip's picture lands in a frame of `frame`
/// pixels: its place, with what its look cuts off left out. What is drawn,
/// and what an outline around the picture follows.
pub fn shown_area(look: &Look, picture: (u32, u32), frame: (u32, u32)) -> Area {
    Area::of_part(placement(look, picture, frame), shown_part(look))
}

/// The part of the picture left after what its look cuts off each side.
pub fn shown_part(look: &Look) -> Part {
    let (left, top) = (fraction(look.crop_left), fraction(look.crop_top));
    Part {
        left,
        top,
        width: (1.0 - left - fraction(look.crop_right)).max(0.01),
        height: (1.0 - top - fraction(look.crop_bottom)).max(0.01),
    }
}

/// A look's quick colour as the compositor takes it.
pub fn colour(look: &Look) -> Colour {
    if !look.is_coloured() {
        return Colour::NEUTRAL;
    }
    Colour::from_sliders(
        fraction(look.exposure),
        fraction(look.contrast),
        fraction(look.saturation),
        fraction(look.temperature),
        fraction(look.tint),
    )
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use project::{
        Command, Fingerprint, MediaInfo, MediaKind, Rate, SequenceSettings, TrackId, TrackKind, VideoStream,
    };

    fn media(name: &str, (width, height): (u32, u32), rotation: u16) -> MediaRef {
        MediaRef {
            id: MediaId(0),
            path: name.into(),
            fingerprint: Fingerprint {
                size: 1,
                sample_hash: String::new(),
            },
            kind: MediaKind::Video,
            duration: Time::seconds(10),
            info: MediaInfo {
                container: String::new(),
                video: Some(VideoStream {
                    index: 0,
                    codec: "h264".into(),
                    width,
                    height,
                    frame_rate: Rate::FPS_60,
                    rotation,
                    variable_frame_rate: false,
                }),
                audio: Vec::new(),
                stated_length: None,
            },
        }
    }

    /// A ten-second 1080p clip on V1 from the timeline's start.
    pub(crate) fn project_with_a_long_clip() -> Project {
        import(
            &Project::new("T", SequenceSettings::GAME_CLIP),
            media("a.mkv", (1920, 1080), 0),
        )
    }

    fn import(project: &Project, media: MediaRef) -> Project {
        Command::Import {
            sequence: project.active_sequence,
            media,
        }
        .apply(project)
        .unwrap()
    }

    /// Adds a second video track and puts a copy of the first clip of `from`
    /// (a track index) on it, from `start` for `seconds`.
    fn stack(project: &Project, from_clip: usize, start: i64, seconds: i64) -> (Project, TrackId) {
        let mut with_track = Command::AddTrack {
            sequence: project.active_sequence,
            kind: TrackKind::Video,
            name: "V2".into(),
        }
        .apply(project)
        .unwrap();
        let sequence = with_track.active().unwrap();
        let track = sequence.video_tracks.last().unwrap().id;
        let mut clip = sequence.video_tracks[0].clips[from_clip].clone();
        clip.id = with_track.allocate_id();
        clip.start = Time::seconds(start);
        clip.duration = Time::seconds(seconds);
        clip.link = None;
        let placed = Command::PlaceClip {
            sequence: with_track.active_sequence,
            track,
            clip,
        }
        .apply(&with_track)
        .unwrap();
        (placed, track)
    }

    #[test]
    fn a_masked_effect_is_wrapped_in_its_mask_and_one_that_cant_be_is_not() {
        let mut project = project_with_a_long_clip();
        let clip = &mut project.sequences[0].video_tracks[0].clips[0];
        let (effects, _) = clip.effects.with_added(project::EffectKind::ALL[0]);
        let (mut effects, _) =
            effects.with_added(project::EffectKind::Outline(project::effects::Outline::USUAL));
        for effect in effects.0.iter_mut() {
            effect.mask = Some(project::Mask::MIDDLE);
        }
        clip.effects = effects;
        let mut moved = clip.effects.0[0].clone();
        moved.keys.set(
            project::Effect::MASK_X,
            Time::ZERO,
            (Time::ZERO, Time::ZERO),
            100_000,
        );
        clip.effects.0[0] = moved;
        let passes = effect_passes(&project.sequences[0].video_tracks[0].clips[0], Time::seconds(1));
        assert!(matches!(passes[0], render::Effect::MaskStart));
        let render::Effect::MaskEnd { mask } = passes[2] else {
            panic!("{passes:?}");
        };
        assert!((mask[0][0] - 0.1).abs() < 1e-6, "the keyed middle");
        assert!(matches!(passes[3], render::Effect::Outline { .. }), "{passes:?}");
        assert_eq!(passes.len(), 4);
    }

    #[test]
    fn a_gap_is_an_empty_frame_of_the_timelines_size() {
        let project = import(
            &Project::new("T", SequenceSettings::GAME_CLIP),
            media("a.mkv", (1920, 1080), 0),
        );
        let frame = describe(&project, project.active().unwrap(), Time::seconds(30));
        assert_eq!(frame.size, (1920, 1080));
        assert!(frame.layers.is_empty());
    }

    #[test]
    fn one_clip_is_one_layer_at_its_place_in_the_file() {
        let project = import(
            &Project::new("T", SequenceSettings::GAME_CLIP),
            media("a.mkv", (1920, 1080), 0),
        );
        let frame = describe(&project, project.active().unwrap(), Time::seconds(3));
        assert_eq!(frame.layers.len(), 1);
        let layer = &frame.layers[0];
        assert_eq!(layer.source_time, Time::seconds(3));
        assert_eq!(layer.part, Part::WHOLE);
        assert!(layer.hides_what_is_below(frame.size));
    }

    #[test]
    fn a_clips_effects_that_are_on_go_with_its_picture() {
        let project = import(
            &Project::new("T", SequenceSettings::GAME_CLIP),
            media("a.mkv", (1920, 1080), 0),
        );
        let sequence = project.active_sequence;
        let clip = project.active().unwrap().video_tracks[0].clips[0].id;
        let add = |p: &Project| {
            Command::AddEffect {
                sequence,
                clip,
                kind: project::EffectKind::ALL[0],
            }
            .apply(p)
            .unwrap()
        };
        let project = add(&add(&project));
        let mut effects = project.active().unwrap().video_tracks[0].clips[0].effects.clone();
        effects.0[0].off = true;
        let project = Command::SetEffects {
            sequence,
            clip,
            effects: Box::new(effects),
        }
        .apply(&project)
        .unwrap();
        let frame = describe(&project, project.active().unwrap(), Time::seconds(3));
        assert_eq!(
            frame.layers[0].effects,
            [render::Effect::Vignette {
                amount: 0.5,
                size: 0.6,
                softness: 0.5
            }],
            "the one switched off is left out"
        );
    }

    /// The first clip of a one-clip project with `kind` as its one effect,
    /// described at `at` seconds.
    fn moved_at(kind: project::EffectKind, at: f64) -> render::Effect {
        let project = import(
            &Project::new("T", SequenceSettings::GAME_CLIP),
            media("a.mkv", (1920, 1080), 0),
        );
        let sequence = project.active_sequence;
        let clip = project.active().unwrap().video_tracks[0].clips[0].id;
        let project = Command::AddEffect { sequence, clip, kind }
            .apply(&project)
            .unwrap();
        let at = Time::from_ratio((at * 1000.0).round() as i64, 1000).unwrap();
        describe(&project, project.active().unwrap(), at).layers[0].effects[0]
    }

    /// The passes of a ten-second clip with `kinds` added in order, `at`
    /// seconds in.
    fn passes_at(kinds: &[project::EffectKind], at: f64) -> Vec<render::Effect> {
        let mut project = import(
            &Project::new("T", SequenceSettings::GAME_CLIP),
            media("a.mkv", (1920, 1080), 0),
        );
        let sequence = project.active_sequence;
        let clip = project.active().unwrap().video_tracks[0].clips[0].id;
        for kind in kinds {
            project = Command::AddEffect {
                sequence,
                clip,
                kind: *kind,
            }
            .apply(&project)
            .unwrap();
        }
        let at = Time::from_ratio((at * 1000.0).round() as i64, 1000).unwrap();
        describe(&project, project.active().unwrap(), at).layers[0]
            .effects
            .clone()
    }

    #[test]
    fn a_zoom_brings_detail_back_as_it_goes_in() {
        let zoom = project::EffectKind::Zoom(project::effects::Zoom {
            amount: 1_000_000,
            sharpen: 1_000_000,
            ..project::effects::Zoom::USUAL
        });
        let sharpened = |at| match passes_at(&[zoom], at)[..] {
            [
                render::Effect::Move { .. },
                render::Effect::Sharpen { amount, radius },
            ] => (amount, radius),
            ref other => panic!("{other:?}"),
        };
        assert_eq!(sharpened(0.0).0, 0.0, "nothing before it zooms");
        let (middle, middle_radius) = sharpened(5.0);
        assert!(
            (middle - 1.0).abs() < 1e-4,
            "all of it from twice the size: {middle}"
        );
        assert!(sharpened(2.0).0 > 0.0 && sharpened(2.0).0 < middle);
        assert!(sharpened(9.9).1 > middle_radius, "wider as it grows");
        // Without it, the zoom is one pass, as before.
        assert_eq!(passes_at(&[project::EffectKind::ALL[6]], 5.0).len(), 1);
    }

    #[test]
    fn motion_blur_follows_the_moves_before_it_and_nothing_still() {
        let motion = project::EffectKind::Motion(project::effects::Motion::USUAL);
        // A picture that keeps still is left alone.
        assert_eq!(
            passes_at(&[motion], 5.0),
            vec![render::Effect::Motion {
                back: render::Effect::STILL
            }]
        );
        // Panning across: each place was a little to one side, not up or down.
        let pan = project::EffectKind::Pan(project::effects::Pan {
            from_x: 0,
            from_y: 500_000,
            to_x: 1_000_000,
            to_y: 500_000,
            zoom: 1_000_000,
        });
        let back = match passes_at(&[pan, motion], 5.0)[..] {
            [render::Effect::Move { .. }, render::Effect::Motion { back }] => back,
            ref other => panic!("{other:?}"),
        };
        let [a, b, c, d, e, f] = back;
        assert!((a - 1.0).abs() < 1e-4 && b.abs() < 1e-4 && c.abs() < 1e-4 && (d - 1.0).abs() < 1e-4);
        assert!(f.abs() < 1e-5, "not up or down: {f}");
        // The view moves right, so the picture moves left: what was here a
        // moment ago is now a little to the left. In the middle the view
        // moves 0.15 of the file's width a second, the picture twice that
        // in its own width; the shutter is open a fiftieth of a second.
        assert!((e + 0.006).abs() < 1e-4, "{e}");
        // Moves after it are not smeared by it.
        match passes_at(&[motion, pan], 5.0)[..] {
            [render::Effect::Motion { back }, render::Effect::Move { .. }] => {
                assert_eq!(back, render::Effect::STILL)
            }
            ref other => panic!("{other:?}"),
        }
        // At the clip's first frame the shutter opened with it: still.
        match passes_at(&[pan, motion], 0.0)[..] {
            [_, render::Effect::Motion { back }] => assert_eq!(back, render::Effect::STILL),
            ref other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_framed_picture_gets_its_shape_and_lets_what_is_below_show() {
        use project::effects::{Corners, Mirror, Outline, Paint, Shadow};
        let mirror = moved_at(project::EffectKind::Mirror(Mirror::USUAL), 1.0);
        assert_eq!(
            mirror,
            render::Effect::Mirror {
                across: true,
                down: false
            }
        );
        let outline = project::EffectKind::Outline(Outline {
            width: 1_000_000,
            colour: Paint::from_rgb([255, 0, 0]),
        });
        assert_eq!(
            moved_at(outline, 1.0),
            render::Effect::Outline {
                width: 40.0,
                colour: [1.0, 0.0, 0.0]
            }
        );
        // A quarter of the way round falls straight down.
        let shadow = project::EffectKind::Shadow(Shadow {
            distance: 500_000,
            direction: 250_000,
            ..Shadow::USUAL
        });
        let render::Effect::Shadow { offset, colour, .. } = moved_at(shadow, 1.0) else {
            panic!("a shadow");
        };
        assert!(
            offset.0.abs() < 0.001 && (offset.1 - 50.0).abs() < 0.001,
            "{offset:?}"
        );
        assert_eq!(colour, [0.0; 3]);
        // A full-frame picture with rounded corners no longer hides the one below.
        let project = import(
            &Project::new("T", SequenceSettings::GAME_CLIP),
            media("a.mkv", (1920, 1080), 0),
        );
        let sequence = project.active_sequence;
        let clip = project.active().unwrap().video_tracks[0].clips[0].id;
        let rounded = Command::AddEffect {
            sequence,
            clip,
            kind: project::EffectKind::Corners(Corners::USUAL),
        }
        .apply(&project)
        .unwrap();
        let frame = describe(&rounded, rounded.active().unwrap(), Time::seconds(3));
        assert!(!frame.layers[0].hides_what_is_below(frame.size));
    }

    #[test]
    fn a_key_compares_colours_as_shown_and_a_letterbox_keeps_its_shape() {
        use project::effects::{Key, Letterbox};
        let render::Effect::Key { colour, .. } = moved_at(project::EffectKind::Key(Key::USUAL), 1.0) else {
            panic!("a key");
        };
        let want = [40.0, 180.0, 70.0].map(|v: f32| v / 255.0);
        assert!(
            colour.iter().zip(want).all(|(a, b)| (a - b).abs() < 0.0001),
            "{colour:?}"
        );
        let render::Effect::Letterbox { ratio } =
            moved_at(project::EffectKind::Letterbox(Letterbox::USUAL), 1.0)
        else {
            panic!("a letterbox");
        };
        assert!((ratio - 2.39).abs() < 0.001, "{ratio}");
    }

    #[test]
    fn colour_looks_take_their_colours_as_light() {
        use project::effects::{Duotone, Split};
        let render::Effect::Duotone { highlights, .. } =
            moved_at(project::EffectKind::Duotone(Duotone::USUAL), 1.0)
        else {
            panic!("a duotone");
        };
        assert_eq!(highlights[0], 1.0);
        assert!((highlights[2] - (60.0f32 / 255.0).powf(2.4)).abs() < 0.0001);
        let split = project::EffectKind::Split(Split {
            amount: 1_000_000,
            direction: 0,
        });
        assert_eq!(
            moved_at(split, 1.0),
            render::Effect::Split { offset: (20.0, 0.0) }
        );
    }

    #[test]
    fn a_glitch_changes_with_the_frame_of_the_file() {
        let glitch = project::EffectKind::Glitch(project::effects::Glitch::USUAL);
        let seed = |at| match moved_at(glitch, at) {
            render::Effect::Glitch { seed, .. } => seed,
            other => panic!("{other:?}"),
        };
        assert_eq!(seed(1.0), seed(1.0));
        assert_ne!(seed(1.0), seed(1.5));
        let kaleidoscope = project::EffectKind::Kaleidoscope(project::effects::Kaleidoscope::USUAL);
        assert_eq!(
            moved_at(kaleidoscope, 1.0),
            render::Effect::Kaleidoscope {
                wedges: 6.0,
                turn: 0.0
            }
        );
        let posterise = project::EffectKind::Posterise(project::effects::Posterise::USUAL);
        assert_eq!(
            moved_at(posterise, 1.0),
            render::Effect::Posterise { shades: 4.0 }
        );
        let lines = project::EffectKind::Scanlines(project::effects::Scanlines {
            amount: 1_000_000,
            size: 1_000_000,
        });
        assert_eq!(
            moved_at(lines, 1.0),
            render::Effect::Scanlines {
                amount: 1.0,
                size: 12.0
            }
        );
        let leak = project::EffectKind::Leak(project::effects::Leak {
            speed: 1_000_000,
            ..project::effects::Leak::USUAL
        });
        let phase = |at| match moved_at(leak, at) {
            render::Effect::Leak { phase, .. } => phase,
            other => panic!("{other:?}"),
        };
        assert!(
            (phase(1.5) - phase(1.0) - 0.25).abs() < 0.01,
            "a quarter across in half a second"
        );
        // A beat pulse punches in and flashes as much as its Beat says.
        let pulse = |beat| {
            let kind = project::EffectKind::Pulse(project::effects::Pulse {
                beat,
                ..project::effects::Pulse::USUAL
            });
            moved_at(kind, 1.0)
        };
        assert_eq!(
            pulse(0),
            render::Effect::Move {
                scale: 1.0,
                fixed: (0.5, 0.5),
                turn: 0.0,
                shift: (0.0, 0.0)
            }
        );
        match pulse(1_000_000) {
            render::Effect::Move { scale, .. } => assert!((scale - 1.1).abs() < 1e-6, "{scale}"),
            other => panic!("{other:?}"),
        }
        // A blurred background reaches the frame's edges, once its place
        // is known.
        let wide = Area::fitted((1920, 1080), (1080, 1920));
        let (across, down) = backdrop_room(wide, (1080, 1920));
        assert_eq!(across, 0.0, "it fills the width");
        let gap = (1920.0 - 607.5) / 2.0;
        assert!((down - (gap + 1.0) * 1080.0 / 607.5).abs() < 1.0, "{down}");
        assert_eq!(
            backdrop_room(Area::fitted((1920, 1080), (1920, 1080)), (1920, 1080)),
            (0.0, 0.0)
        );
        // A flash fades out from the clip's start; a rewind's band rolls.
        let flash = project::EffectKind::Flash(project::effects::Flash {
            amount: 1_000_000,
            length: 500_000,
            ..project::effects::Flash::USUAL
        });
        let strength = |at| match moved_at(flash, at) {
            render::Effect::Wash { amount, .. } => amount,
            other => panic!("{other:?}"),
        };
        assert!((strength(0.0) - 1.0).abs() < 1e-6);
        assert!((strength(0.25) - 0.5).abs() < 1e-3, "half way out");
        assert_eq!(strength(0.6), 0.0, "gone");
        let rewind = project::EffectKind::Rewind(project::effects::Rewind::USUAL);
        let roll = |at| match moved_at(rewind, at) {
            render::Effect::Rewind { roll, stamp, .. } => {
                assert!(stamp);
                roll
            }
            other => panic!("{other:?}"),
        };
        assert!((roll(0.75) - 0.5).abs() < 1e-3, "half way up in 0.75 s");
        let radial = project::EffectKind::Radial(project::effects::Radial::USUAL);
        assert_eq!(
            moved_at(radial, 1.0),
            render::Effect::Radial {
                amount: 0.15,
                centre: (0.5, 0.5)
            }
        );
    }

    #[test]
    fn an_outline_and_a_shadow_are_as_thick_on_a_small_picture() {
        let frame = (1920, 1080);
        let quarter = Area::fitted(frame, frame).scaled(0.25, 0.25);
        let effects = vec![
            render::Effect::Outline {
                width: 10.0,
                colour: [1.0; 3],
            },
            render::Effect::Shadow {
                amount: 1.0,
                softness: 5.0,
                offset: (2.0, 3.0),
                colour: [0.0; 3],
            },
            HARD_VIGNETTE,
        ];
        let framed = in_the_frame(effects, quarter, frame);
        assert_eq!(
            framed[0],
            render::Effect::Outline {
                width: 40.0,
                colour: [1.0; 3]
            },
            "a quarter as tall: four times its own reference pixels"
        );
        assert_eq!(
            framed[1],
            render::Effect::Shadow {
                amount: 1.0,
                softness: 20.0,
                offset: (8.0, 12.0),
                colour: [0.0; 3]
            }
        );
        assert_eq!(framed[2], HARD_VIGNETTE, "others keep their picture's sizes");
    }

    const HARD_VIGNETTE: render::Effect = render::Effect::Vignette {
        amount: 1.0,
        size: 0.5,
        softness: 0.0,
    };

    #[test]
    fn motion_follows_the_clip_from_its_start_to_its_end() {
        let zoom = project::EffectKind::Zoom(project::effects::Zoom {
            amount: 1_000_000,
            x: 800_000,
            y: 200_000,
            sharpen: 0,
        });
        let scale = |at| match moved_at(zoom, at) {
            render::Effect::Move { scale, fixed, .. } => {
                assert_eq!(fixed, (0.8, 0.2), "about its point");
                scale
            }
            other => panic!("{other:?}"),
        };
        // The clip is ten seconds long.
        assert_eq!(scale(0.0), 1.0, "as it is at the start");
        assert!((scale(5.0) - 2.0).abs() < 1e-5, "halfway in the middle");
        assert!((scale(9.999) - 3.0).abs() < 1e-3, "three times by the end");
        assert!(scale(2.0) < scale(3.0), "growing");
        // A pan stays where the enlarged picture covers the frame.
        let pan = project::EffectKind::Pan(project::effects::Pan {
            from_x: 0,
            from_y: 500_000,
            to_x: 1_000_000,
            to_y: 500_000,
            zoom: 1_000_000,
        });
        match (moved_at(pan, 0.0), moved_at(pan, 9.999)) {
            (render::Effect::Move { shift: a, scale, .. }, render::Effect::Move { shift: b, .. }) => {
                assert_eq!(scale, 2.0);
                assert!(
                    (a.0 + 0.25).abs() < 1e-5 && (b.0 - 0.25).abs() < 1e-3,
                    "{a:?} to {b:?}"
                );
            }
            other => panic!("{other:?}"),
        }
        // A shake is the same at the same moment, and moves.
        let shake = project::EffectKind::ALL[7];
        assert_eq!(moved_at(shake, 1.5), moved_at(shake, 1.5));
        assert_ne!(moved_at(shake, 1.5), moved_at(shake, 1.6));
    }

    #[test]
    fn a_picture_that_mixes_lets_the_one_below_show() {
        let project = import(
            &Project::new("T", SequenceSettings::GAME_CLIP),
            media("a.mkv", (1920, 1080), 0),
        );
        let (project, _) = stack(&project, 0, 0, 5);
        let top = project.active().unwrap().video_tracks[1].clips[0].id;
        let at = Time::seconds(2);
        assert_eq!(
            describe(&project, project.active().unwrap(), at).layers.len(),
            1,
            "hidden below"
        );
        let project = Command::SetBlendMode {
            sequence: project.active_sequence,
            clip: top,
            mode: project::BlendMode::Screen,
        }
        .apply(&project)
        .unwrap();
        let frame = describe(&project, project.active().unwrap(), at);
        assert_eq!(frame.layers.len(), 2, "both drawn");
        assert_eq!(frame.layers[1].mode, render::Mode::Screen);
    }

    #[test]
    fn a_title_is_drawn_over_the_picture_where_its_words_are() {
        let project = import(
            &Project::new("T", SequenceSettings::GAME_CLIP),
            media("a.mkv", (1920, 1080), 0),
        );
        let project = Command::AddTitle {
            sequence: project.active_sequence,
            at: Time::seconds(1),
            length: Time::seconds(3),
            track: None,
            title: Box::new(project::Title::new(project::TitleStyle::LowerThird)),
        }
        .apply(&project)
        .unwrap();
        let sequence = project.active().unwrap();
        let frame = describe(&project, sequence, Time::seconds(2));
        assert_eq!(frame.layers.len(), 2, "the picture still shows under it");
        let words = frame.layers[1].title.as_ref().expect("the title on top");
        let area = frame.layers[1].area;
        // Low on the left, the size of the part of the frame it covers.
        assert!((area.origin.0 - words.region.left * 1920.0).abs() < 0.5);
        assert!(area.origin.1 > 1080.0 * 0.6);
        assert!((area.size().0 - words.region.width * 1920.0).abs() < 0.5);
        assert_eq!(frame.layers[1].part, Part::WHOLE);
        assert!(
            describe(&project, sequence, Time::seconds(5)).layers[0]
                .title
                .is_none()
        );
    }

    #[test]
    fn a_dissolve_shows_both_pictures_holding_their_edge_frames() {
        let project = import(
            &Project::new("T", SequenceSettings::GAME_CLIP),
            media("a.mkv", (1920, 1080), 0),
        );
        let project = import(&project, media("b.mkv", (1920, 1080), 0));
        let sequence = project.active().unwrap();
        let (first, second) = (
            &sequence.video_tracks[0].clips[0],
            &sequence.video_tracks[0].clips[1],
        );
        assert_eq!(second.start, Time::seconds(10));
        let (first, second) = (first.id, second.id);
        let project = Command::SetTransition {
            sequence: project.active_sequence,
            clip: second,
            transition: Some(project::Transition {
                kind: project::TransitionKind::Dissolve,
                length: Time::seconds(2),
            }),
        }
        .apply(&project)
        .unwrap();
        let sequence = project.active().unwrap();
        let half = Time::from_ratio(1, 2).unwrap();
        // A quarter through: the next picture, a quarter seen, holds its
        // first frame (its file has nothing before it).
        let frame = describe(&project, sequence, Time::seconds(9) + half);
        let clips: Vec<ClipId> = frame.layers.iter().map(|l| l.clip).collect();
        assert_eq!(clips, [first, second], "the next one on top");
        assert!((frame.layers[1].opacity - 0.25).abs() < 1e-6);
        assert_eq!(frame.layers[1].source_time, Time::ZERO);
        assert_eq!(frame.layers[0].source_time, Time::seconds(9) + half);
        // Past the cut the last one holds its last frame.
        let frame = describe(&project, sequence, Time::seconds(10) + half);
        let last = Rate::FPS_60.frame_start(599);
        assert_eq!(frame.layers[0].source_time, last);
        assert_eq!(frame.layers[1].source_time, half);
        // Over: one picture.
        let frame = describe(&project, sequence, Time::seconds(11));
        assert_eq!(frame.layers.len(), 1);
    }

    #[test]
    fn a_phone_recording_is_fitted_upright() {
        // Stored lying down, shown turned: 1080 wide and 1920 tall.
        let project = import(
            &Project::new("T", SequenceSettings::GAME_CLIP),
            media("phone.mp4", (1920, 1080), 90),
        );
        let frame = describe(&project, project.active().unwrap(), Time::seconds(1));
        let area = frame.layers[0].area;
        assert_eq!(area.down, (0.0, 1080.0));
        assert!((area.across.0 - 607.5).abs() < 0.01);
    }

    #[test]
    fn a_clip_that_fills_the_frame_hides_the_ones_below() {
        let project = import(
            &Project::new("T", SequenceSettings::GAME_CLIP),
            media("a.mkv", (1920, 1080), 0),
        );
        let (project, _) = stack(&project, 0, 2, 2);
        let sequence = project.active().unwrap();
        let frame = describe(&project, sequence, Time::seconds(3));
        assert_eq!(frame.layers.len(), 1, "the lower clip can't be seen");
        assert_eq!(frame.layers[0].clip, sequence.video_tracks[1].clips[0].id);
        // Outside the upper clip the lower one shows.
        let frame = describe(&project, sequence, Time::seconds(5));
        assert_eq!(frame.layers[0].clip, sequence.video_tracks[0].clips[0].id);
    }

    #[test]
    fn a_clip_with_bars_lets_the_one_below_show_bottom_first() {
        let project = import(
            &Project::new("T", SequenceSettings::GAME_CLIP),
            media("game.mkv", (1920, 1080), 0),
        );
        let project = import(&project, media("wide.mkv", (3440, 1440), 0));
        // The wide clip (second on V1, from 10 s) copied above the first.
        let (project, _) = stack(&project, 1, 2, 2);
        let sequence = project.active().unwrap();
        let frame = describe(&project, sequence, Time::seconds(3));
        assert_eq!(frame.layers.len(), 2);
        assert_eq!(
            frame.layers[0].clip, sequence.video_tracks[0].clips[0].id,
            "bottom first"
        );
        assert_eq!(frame.layers[1].clip, sequence.video_tracks[1].clips[0].id);
    }

    #[test]
    fn a_smaller_preview_keeps_everything_in_its_place() {
        let project = import(
            &Project::new("T", SequenceSettings::GAME_CLIP),
            media("wide.mkv", (3440, 1440), 0),
        );
        let frame = describe(&project, project.active().unwrap(), Time::seconds(1)).at_size((960, 540));
        assert_eq!(frame.size, (960, 540));
        let area = frame.layers[0].area;
        assert_eq!(area.across, (960.0, 0.0));
        assert!((area.down.1 - 960.0 * 1440.0 / 3440.0).abs() < 0.01);
    }

    /// The first clip on V1 given `look`.
    fn with_look(project: &Project, look: Look) -> Project {
        let clip = project.active().unwrap().video_tracks[0].clips[0].id;
        Command::SetLook {
            sequence: project.active_sequence,
            clip,
            look,
        }
        .apply(project)
        .unwrap()
    }

    fn near(a: (f32, f32), b: (f32, f32)) -> bool {
        (a.0 - b.0).abs() < 0.01 && (a.1 - b.1).abs() < 0.01
    }

    #[test]
    fn a_look_sizes_moves_and_cuts_the_picture() {
        let project = import(
            &Project::new("T", SequenceSettings::GAME_CLIP),
            media("cam.mkv", (1920, 1080), 0),
        );
        // A third of the size, towards the bottom right corner.
        let small = Look {
            scale: 300_000,
            x: 320_000,
            y: 280_000,
            ..Look::PLAIN
        };
        let frame_of = |p: &Project| describe(p, p.active().unwrap(), Time::seconds(1));
        let layer = &frame_of(&with_look(&project, small)).layers[0];
        assert!(near(layer.area.across, (576.0, 0.0)) && near(layer.area.down, (0.0, 324.0)));
        // Centre at (0.82 x 1920, 0.78 x 1080).
        assert!(
            near(layer.area.origin, (1574.4 - 288.0, 842.4 - 162.0)),
            "{:?}",
            layer.area
        );
        assert!(!layer.hides_what_is_below((1920, 1080)));

        // A fifth cut off the left: the rest stays where it was.
        let cut = Look {
            crop_left: 200_000,
            ..Look::PLAIN
        };
        let layer = &frame_of(&with_look(&project, cut)).layers[0];
        assert_eq!(layer.part.left, 0.2);
        assert!((layer.part.width - 0.8).abs() < 1e-6);
        assert!(near(layer.area.origin, (384.0, 0.0)) && near(layer.area.across, (1536.0, 0.0)));
        assert!(
            !layer.hides_what_is_below((1920, 1080)),
            "the cut side shows what is below"
        );

        // Larger than the frame still hides what is below; see-through doesn't.
        let large = Look {
            scale: 1_500_000,
            ..Look::PLAIN
        };
        assert!(frame_of(&with_look(&project, large)).layers[0].hides_what_is_below((1920, 1080)));
        let faint = Look {
            opacity: 500_000,
            ..Look::PLAIN
        };
        let layer = &frame_of(&with_look(&project, faint)).layers[0];
        assert_eq!(layer.opacity, 0.5);
        assert!(!layer.hides_what_is_below((1920, 1080)));
        // Nothing to see at all is no layer.
        let gone = Look {
            opacity: 0,
            ..Look::PLAIN
        };
        assert!(frame_of(&with_look(&project, gone)).layers.is_empty());

        // A picture fading in over 4 s from its start (at 0 s): a quarter
        // in at 1 s, times its opacity; at its very start it is not drawn.
        let mut faded = with_look(&project, faint);
        let clip = faded.active().unwrap().video_tracks[0].clips[0].id;
        faded = Command::SetFades {
            sequence: faded.active_sequence,
            fades: vec![(
                clip,
                project::fades::PictureFades {
                    fade_in: Time::seconds(4),
                    ..project::fades::PictureFades::NONE
                },
            )],
        }
        .apply(&faded)
        .unwrap();
        let layer = &frame_of(&faded).layers[0];
        assert!((layer.opacity - 0.125).abs() < 1e-6, "{}", layer.opacity);
        let start = describe(&faded, faded.active().unwrap(), Time::ZERO);
        assert!(start.layers.is_empty(), "see-through at the fade's start");
    }

    #[test]
    fn a_look_turns_the_picture_and_carries_its_quick_colour() {
        let project = import(
            &Project::new("T", SequenceSettings::GAME_CLIP),
            media("cam.mkv", (1920, 1080), 0),
        );
        let turned = Look {
            turn: 90_000_000,
            temperature: 400_000,
            ..Look::PLAIN
        };
        let changed = with_look(&project, turned);
        let layer = &describe(&changed, changed.active().unwrap(), Time::seconds(1)).layers[0];
        // A quarter turn clockwise: the top edge runs down.
        assert!(near(layer.area.across, (0.0, 1920.0)), "{:?}", layer.area);
        assert!(
            !layer.hides_what_is_below((1920, 1080)),
            "a turned picture is taken not to cover"
        );
        assert!(layer.colour.gains[0] > layer.colour.gains[2], "warmer");
        let plain = describe(&project, project.active().unwrap(), Time::seconds(1));
        assert!(plain.layers[0].colour.is_neutral());
    }

    #[test]
    fn hidden_tracks_are_left_out() {
        let project = import(
            &Project::new("T", SequenceSettings::GAME_CLIP),
            media("a.mkv", (1920, 1080), 0),
        );
        let (mut project, _) = stack(&project, 0, 2, 2);
        project.sequences[0].video_tracks[1].hidden = true;
        let sequence = project.active().unwrap();
        let frame = describe(&project, sequence, Time::seconds(3));
        assert_eq!(frame.layers.len(), 1);
        assert_eq!(frame.layers[0].clip, sequence.video_tracks[0].clips[0].id);
    }

    #[test]
    fn blending_mixes_in_the_next_frame_only_between_recorded_frames() {
        let project = import(
            &Project::new("T", SequenceSettings::GAME_CLIP),
            media("a.mkv", (1920, 1080), 0),
        );
        let sequence = project.active().unwrap();
        let clip = sequence.video_tracks[0].clips[0].id;
        let slow = Command::SetSpeed {
            sequence: sequence.id,
            clip,
            speed: project::Speed::new(1, 4).unwrap(),
        }
        .apply(&project)
        .unwrap();
        let blended = Command::SetFrameBlend {
            sequence: sequence.id,
            clip,
            blend: FrameBlend::Blend,
        }
        .apply(&slow)
        .unwrap();
        let at = |p: &Project, frame: i64| {
            let sequence = p.active().unwrap();
            describe(p, sequence, Rate::FPS_60.frame_start(frame)).layers[0].clone()
        };
        // A 60 fps file at a quarter speed on 60 fps: 4 timeline frames a recorded one.
        assert_eq!(at(&blended, 8).blend, None, "on a recorded frame");
        let between = at(&blended, 9).blend.unwrap();
        assert_eq!(between.next, Rate::FPS_60.frame_start(3));
        assert!((between.weight - 0.25).abs() < 1e-6);
        assert!((at(&blended, 11).blend.unwrap().weight - 0.75).abs() < 1e-6);
        assert_eq!(at(&slow, 9).blend, None, "off unless asked for");
    }

    #[test]
    fn a_high_frame_rate_file_slowed_to_suit_it_needs_no_blending() {
        for (fps, num, den) in [(120, 1, 2), (144, 5, 12)] {
            let rate = Rate::whole(fps);
            assert!((0..1000).all(|frame| {
                let at = Rate::FPS_60.frame_start(frame);
                let speed = project::Speed::new(num, den).unwrap();
                blend_at(speed.scale(at), rate).is_none()
            }));
        }
        assert!(blend_at(Time::from_ratio(1, 240).unwrap(), Rate::FPS_120).is_some());
    }

    #[test]
    fn a_nested_timeline_is_one_picture_made_of_its_own_layers() {
        let project = import(
            &Project::new("T", SequenceSettings::GAME_CLIP),
            media("a.mkv", (1920, 1080), 0),
        );
        let outer = project.active_sequence;
        let clip = project.active().unwrap().video_tracks[0].clips[0].id;
        let project = Command::NestClips {
            sequence: outer,
            clips: vec![clip],
            name: "Inner".into(),
        }
        .apply(&project)
        .unwrap();
        let nested = project.active().unwrap().video_tracks[0].clips[0].id;
        // Half size: what is below would show around it.
        let project = with_look(
            &project,
            Look {
                scale: 500_000,
                ..Look::PLAIN
            },
        );
        let frame = describe(&project, project.active().unwrap(), Time::seconds(3));
        assert_eq!(frame.layers.len(), 1, "the file's picture is decoded");
        assert_eq!(frame.layers[0].source_time, Time::seconds(3));
        assert!(!frame.is_flat());
        let [Step::Timeline(group)] = frame.steps.as_slice() else {
            panic!("one nested timeline: {:?}", frame.steps);
        };
        assert_eq!(group.clip, nested);
        assert_eq!(group.size, (1920, 1080));
        assert_eq!(group.steps, vec![Step::Picture(0)]);
        assert!(near(group.area.across, (960.0, 0.0)), "{:?}", group.area);
        // A smaller preview puts the nested timeline together smaller too.
        let small = frame.at_size((960, 540));
        let Step::Timeline(group) = &small.steps[0] else {
            panic!("still nested");
        };
        assert_eq!(group.size, (960, 540));
        assert!(near(small.layers[0].area.across, (960.0, 0.0)));
    }

    #[test]
    fn an_adjustment_layer_colours_what_is_below_it() {
        let project = import(
            &Project::new("T", SequenceSettings::GAME_CLIP),
            media("a.mkv", (1920, 1080), 0),
        );
        let sequence = project.active_sequence;
        let project = Command::AddAdjustment {
            sequence,
            at: Time::seconds(2),
            length: Time::seconds(20),
            track: None,
        }
        .apply(&project)
        .unwrap();
        let layer = project.active().unwrap().video_tracks[1].clips[0].id;
        // As it comes it changes nothing, so it is left out.
        let frame = describe(&project, project.active().unwrap(), Time::seconds(3));
        assert_eq!(frame.steps, vec![Step::Picture(0)]);
        let warm = Command::SetLook {
            sequence,
            clip: layer,
            look: Look {
                temperature: 500_000,
                opacity: 750_000,
                ..Look::PLAIN
            },
        }
        .apply(&project)
        .unwrap();
        let frame = describe(&warm, warm.active().unwrap(), Time::seconds(3));
        let [Step::Picture(0), Step::Adjust(adjust)] = frame.steps.as_slice() else {
            panic!("the picture, then the adjustment: {:?}", frame.steps);
        };
        assert_eq!(adjust.clip, layer);
        assert_eq!(adjust.opacity, 0.75);
        assert!(adjust.colour.gains[0] > adjust.colour.gains[2], "warmer");
        // Over a gap it has nothing to colour.
        let frame = describe(&warm, warm.active().unwrap(), Time::seconds(15));
        assert!(frame.steps.is_empty() && frame.layers.is_empty());
    }
}
