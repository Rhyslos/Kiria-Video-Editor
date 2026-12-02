//! A transition's two pictures at a moment inside it: the clip it comes
//! from and the clip it goes into, each read past its edge where its file
//! goes on (a clip with a speed ramp, or at the end of its file, holds its
//! edge frame), with their looks changed by how far through it is.

use super::{Layer, layer_seen};
use project::transitions::Across;
use project::{Clip, Look, MediaRef, Project, Rate, Time, TransitionKind};

/// One whole in a look's millionths.
const WHOLE: f64 = 1_000_000.0;

/// The pictures a track shows across a transition at `at`, bottom first.
/// `rate` is the timeline's frame rate, `frame` its picture size.
pub(super) fn layers(
    project: &Project,
    across: &Across,
    rate: Rate,
    frame: (u32, u32),
    at: Time,
) -> Vec<Layer> {
    let done = across.done.clamp(0.0, 1.0);
    let (from_look, to_look) = looks(across.kind, done);
    let seed = (at.as_secs_f64() * 1200.0).round().rem_euclid(f64::from(1 << 24)) as u32;
    let from = from_look.and_then(|change| seen(project, across.from, (rate, frame), at, change, seed));
    let to = to_look.and_then(|change| seen(project, across.to, (rate, frame), at, change, seed));
    // The picture coming in goes over the one leaving, but for Zoom
    // through, where the one leaving fades away over the next, and Page
    // turn, where it turns away off the next.
    let mut layers: Vec<Layer> = match across.kind {
        TransitionKind::Zoom | TransitionKind::PageTurn => [to, from],
        _ => [from, to],
    }
    .into_iter()
    .flatten()
    .collect();
    layers.retain(|layer| layer.opacity > 0.0);
    layers
}

/// How each picture's look changes `done` of the way through: `None` when
/// it isn't seen then.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Change {
    /// Its opacity times this.
    opacity: f64,
    /// Its size times this.
    scale: f64,
    /// Moved across by this much of the frame's width.
    shift: f64,
    /// Its picture cut back from the right to this much of it.
    keep: f64,
    /// Turned this many degrees clockwise.
    turn: f64,
    /// Smeared across this many reference pixels, as by speed.
    smear: f64,
    /// Glitching this hard, 0-1.
    glitch: f64,
    /// Coming in brightest first, this far: `None` when it all shows.
    reveal: Option<f64>,
    /// Shown only inside a shape this far grown (`render::Effect::Shape`'s
    /// shape and how far): `None` when it all shows.
    shape: Option<(u32, f64)>,
    /// Washed white this much, 0-1.
    wash: f64,
    /// Blurred this many reference pixels.
    blur: f64,
    /// Blurred towards the middle this much, 0-1.
    radial: f64,
    /// In blocks this many reference pixels across (none below two).
    blocks: f64,
    /// Burnt this much, 0-1: washed orange, then white.
    burn: f64,
    /// A warm light leaking over it this much, 0-1, and how far it has
    /// drifted.
    leak: (f64, f64),
    /// Turned this many degrees round an upright line this far across
    /// (0-1), darkened as it turns: `None` when flat.
    flat_turn: Option<(f64, f64)>,
    /// Stretched across and down: `None` when as it is.
    squash: Option<(f64, f64)>,
}

impl Change {
    const NONE: Change = Change {
        opacity: 1.0,
        scale: 1.0,
        shift: 0.0,
        keep: 1.0,
        turn: 0.0,
        smear: 0.0,
        glitch: 0.0,
        reveal: None,
        shape: None,
        wash: 0.0,
        blur: 0.0,
        radial: 0.0,
        blocks: 0.0,
        burn: 0.0,
        leak: (0.0, 0.0),
        flat_turn: None,
        squash: None,
    };

    fn applied(&self, mut look: Look) -> Look {
        let scaled = |value: i32, by: f64| (f64::from(value) * by).round() as i32;
        look.opacity = scaled(look.opacity, self.opacity);
        look.scale = scaled(look.scale, self.scale);
        look.x = look.x.saturating_add((self.shift * WHOLE).round() as i32);
        if self.keep < 1.0 {
            // What is left of the picture after its own crop, cut back so
            // only `keep` of the picture's width shows from its left side.
            let right = ((1.0 - self.keep) * WHOLE).round() as i32;
            look.crop_right = look.crop_right.max(right);
        }
        look.turn = look.turn.saturating_add((self.turn * WHOLE).round() as i32);
        look
    }

    /// The passes it adds after the clip's own effects.
    fn passes(&self, seed: u32) -> Vec<render::Effect> {
        let mut passes = Vec::new();
        if self.smear > 0.5 {
            passes.push(render::Effect::Smear {
                length: self.smear as f32,
                angle: 0.0,
            });
        }
        if self.glitch > 0.0 {
            passes.push(render::Effect::Glitch {
                amount: self.glitch as f32,
                often: 1.0,
                seed,
            });
            passes.push(render::Effect::Split {
                offset: ((12.0 * self.glitch) as f32, 0.0),
            });
        }
        if self.blur > 0.5 {
            passes.push(render::Effect::Blur {
                radius: self.blur as f32,
                spot: render::Spot::WHOLE,
            });
        }
        if let Some((degrees, pivot)) = self.flat_turn.filter(|(d, _)| d.abs() > 0.01) {
            passes.push(render::Effect::Turn {
                angle: degrees.to_radians() as f32,
                pivot: pivot as f32,
                shade: 0.6,
            });
        }
        if let Some((x, y)) = self
            .squash
            .filter(|(x, y)| (x - 1.0).abs() > 1e-4 || (y - 1.0).abs() > 1e-4)
        {
            passes.push(render::Effect::Squash {
                x: x as f32,
                y: y as f32,
            });
        }
        if self.radial > 0.0 {
            passes.push(render::Effect::Radial {
                amount: self.radial as f32,
                centre: (0.5, 0.5),
            });
        }
        if self.blocks >= 2.0 {
            passes.push(render::Effect::Pixelate {
                size: self.blocks as f32,
                spot: render::Spot::WHOLE,
            });
        }
        if self.burn > 0.0 {
            let b = self.burn as f32;
            passes.push(render::Effect::Wash {
                amount: b,
                colour: [1.0, 0.45 + 0.55 * b, 0.12 + 0.88 * b],
            });
        }
        if self.leak.0 > 0.0 {
            passes.push(render::Effect::Leak {
                amount: self.leak.0 as f32,
                colour: [1.0, 0.45, 0.12],
                phase: self.leak.1 as f32,
            });
        }
        if self.wash > 0.0 {
            passes.push(render::Effect::Wash {
                amount: self.wash as f32,
                colour: [1.0, 1.0, 1.0],
            });
        }
        if let Some((shape, done)) = self.shape {
            passes.push(render::Effect::Shape {
                shape,
                done: done as f32,
            });
        }
        if let Some(done) = self.reveal {
            passes.push(render::Effect::Reveal {
                done: done as f32,
                softness: 0.15,
            });
        }
        passes
    }
}

/// The change to the picture leaving and the one coming in.
fn looks(kind: TransitionKind, done: f64) -> (Option<Change>, Option<Change>) {
    let some = |change: Change| Some(change);
    match kind {
        // A crossfade is never on a picture (`project::transitions::set`);
        // were one there, it would dissolve.
        TransitionKind::Dissolve
        | TransitionKind::Crossfade
        | TransitionKind::CrossfadeStraight
        | TransitionKind::CrossfadeSmooth
        | TransitionKind::DipToSilence
        | TransitionKind::TapeStop
        | TransitionKind::Muffle => (
            some(Change::NONE),
            some(Change {
                opacity: done,
                ..Change::NONE
            }),
        ),
        TransitionKind::DipToBlack if done < 0.5 => (
            some(Change {
                opacity: 1.0 - 2.0 * done,
                ..Change::NONE
            }),
            None,
        ),
        TransitionKind::DipToBlack => (
            None,
            some(Change {
                opacity: 2.0 * done - 1.0,
                ..Change::NONE
            }),
        ),
        TransitionKind::Wipe if done <= 0.0 => (some(Change::NONE), None),
        TransitionKind::Wipe => (
            some(Change::NONE),
            some(Change {
                keep: done,
                ..Change::NONE
            }),
        ),
        TransitionKind::Push => {
            let eased = ease(done);
            (
                some(Change {
                    shift: -eased,
                    ..Change::NONE
                }),
                some(Change {
                    shift: 1.0 - eased,
                    ..Change::NONE
                }),
            )
        }
        TransitionKind::Zoom => {
            let eased = ease(done);
            (
                some(Change {
                    opacity: 1.0 - eased,
                    scale: 1.0 + eased,
                    ..Change::NONE
                }),
                some(Change {
                    scale: 0.8 + 0.2 * eased,
                    ..Change::NONE
                }),
            )
        }
        TransitionKind::Slide => (
            some(Change::NONE),
            some(Change {
                shift: 1.0 - ease(done),
                ..Change::NONE
            }),
        ),
        // Away turning and shrinking to the middle, then in the same way
        // the other way round.
        TransitionKind::Spin if done < 0.5 => {
            let out = ease(2.0 * done);
            (
                some(Change {
                    turn: 180.0 * out,
                    scale: 1.0 - 0.9 * out,
                    ..Change::NONE
                }),
                None,
            )
        }
        TransitionKind::Spin => {
            let back = 1.0 - ease(2.0 * done - 1.0);
            (
                None,
                some(Change {
                    turn: -180.0 * back,
                    scale: 1.0 - 0.9 * back,
                    ..Change::NONE
                }),
            )
        }
        // A push that is fastest in the middle, smeared by its speed.
        TransitionKind::WhipPan => {
            let moved = whip(done);
            let smear = 140.0 * (std::f64::consts::PI * done).sin().powi(2);
            (
                some(Change {
                    shift: -moved,
                    smear,
                    ..Change::NONE
                }),
                some(Change {
                    shift: 1.0 - moved,
                    smear,
                    ..Change::NONE
                }),
            )
        }
        TransitionKind::LumaFade => (
            some(Change::NONE),
            some(Change {
                reveal: Some(done),
                ..Change::NONE
            }),
        ),
        // Washing out to white by the middle, then in from it.
        TransitionKind::DipToWhite if done < 0.5 => (
            some(Change {
                wash: ease(2.0 * done),
                ..Change::NONE
            }),
            None,
        ),
        TransitionKind::DipToWhite => (
            None,
            some(Change {
                wash: 1.0 - ease(2.0 * done - 1.0),
                ..Change::NONE
            }),
        ),
        // The last blurring away under the next, which sharpens as it
        // comes in.
        TransitionKind::BlurDissolve => (
            some(Change {
                blur: 60.0 * ease(done),
                ..Change::NONE
            }),
            some(Change {
                opacity: ease(done),
                blur: 60.0 * (1.0 - ease(done)),
                ..Change::NONE
            }),
        ),
        TransitionKind::Iris
        | TransitionKind::ClockWipe
        | TransitionKind::Blinds
        | TransitionKind::BarnDoors
        | TransitionKind::Star
        | TransitionKind::Heart
        | TransitionKind::Diamond
        | TransitionKind::Ink => {
            let shape = match kind {
                TransitionKind::Iris => 0,
                TransitionKind::ClockWipe => 1,
                TransitionKind::Blinds => 2,
                TransitionKind::BarnDoors => 3,
                TransitionKind::Star => 4,
                TransitionKind::Heart => 5,
                TransitionKind::Ink => 7,
                _ => 6,
            };
            let grown = match kind {
                // A clock's hand and blinds move evenly.
                TransitionKind::ClockWipe | TransitionKind::Blinds => done,
                _ => ease(done),
            };
            if grown <= 0.0 {
                (some(Change::NONE), None)
            } else if grown >= 1.0 {
                (some(Change::NONE), some(Change::NONE))
            } else {
                (
                    some(Change::NONE),
                    some(Change {
                        shape: Some((shape, grown)),
                        ..Change::NONE
                    }),
                )
            }
        }
        // Rushing in and blurred to the cut, then out of the rush.
        TransitionKind::ZoomBlur if done < 0.5 => {
            let e = ease(2.0 * done);
            (
                some(Change {
                    scale: 1.0 + e,
                    radial: 0.6 * e,
                    ..Change::NONE
                }),
                None,
            )
        }
        TransitionKind::ZoomBlur => {
            let e = 1.0 - ease(2.0 * done - 1.0);
            (
                None,
                some(Change {
                    scale: 1.0 + e,
                    radial: 0.6 * e,
                    ..Change::NONE
                }),
            )
        }
        TransitionKind::PixelateThrough if done < 0.5 => (
            some(Change {
                blocks: 120.0 * ease(2.0 * done),
                ..Change::NONE
            }),
            None,
        ),
        TransitionKind::PixelateThrough => (
            None,
            some(Change {
                blocks: 120.0 * (1.0 - ease(2.0 * done - 1.0)),
                ..Change::NONE
            }),
        ),
        TransitionKind::FilmBurn if done < 0.5 => (
            some(Change {
                burn: ease(2.0 * done),
                ..Change::NONE
            }),
            None,
        ),
        TransitionKind::FilmBurn => (
            None,
            some(Change {
                burn: 1.0 - ease(2.0 * done - 1.0),
                ..Change::NONE
            }),
        ),
        // A dissolve under warm light that is brightest at the cut.
        TransitionKind::LightLeak => {
            let leak = (1.0 - (2.0 * done - 1.0).abs(), done);
            (
                some(Change { leak, ..Change::NONE }),
                some(Change {
                    opacity: ease(done),
                    leak,
                    ..Change::NONE
                }),
            )
        }
        // Faces of a cube turning to the left: their shared edge moves
        // from the right of the frame to the left.
        TransitionKind::CubeSpin => {
            let e = ease(done);
            (
                some(Change {
                    shift: -e,
                    flat_turn: Some((-90.0 * e, 1.0)),
                    ..Change::NONE
                }),
                some(Change {
                    shift: 1.0 - e,
                    flat_turn: Some((90.0 * (1.0 - e), 0.0)),
                    ..Change::NONE
                }),
            )
        }
        // Over like a card: edge on at the cut.
        TransitionKind::Flip if done < 0.5 => (
            some(Change {
                flat_turn: Some((90.0 * ease(2.0 * done), 0.5)),
                ..Change::NONE
            }),
            None,
        ),
        TransitionKind::Flip => (
            None,
            some(Change {
                flat_turn: Some((-90.0 * (1.0 - ease(2.0 * done - 1.0)), 0.5)),
                ..Change::NONE
            }),
        ),
        // The last turns away round its left edge off the next, still under it.
        TransitionKind::PageTurn => (
            (done < 1.0).then_some(Change {
                flat_turn: Some((89.0 * ease(done), 0.0)),
                ..Change::NONE
            }),
            some(Change::NONE),
        ),
        TransitionKind::Stretch => {
            let e = ease(done);
            (
                some(Change {
                    opacity: 1.0 - e,
                    squash: Some((1.0 + 3.0 * e, 1.0 - 0.3 * e)),
                    ..Change::NONE
                }),
                some(Change {
                    opacity: e,
                    squash: Some((1.0 + 3.0 * (1.0 - e), 1.0 - 0.3 * (1.0 - e))),
                    ..Change::NONE
                }),
            )
        }
        // Spinning a whole turn and zooming away, blurred by the speed,
        // then in the same way the other way round.
        TransitionKind::SpinZoom if done < 0.5 => {
            let e = ease(2.0 * done);
            (
                some(Change {
                    turn: 360.0 * e,
                    scale: 1.0 + 2.0 * e,
                    radial: 0.5 * e,
                    ..Change::NONE
                }),
                None,
            )
        }
        TransitionKind::SpinZoom => {
            let e = 1.0 - ease(2.0 * done - 1.0);
            (
                None,
                some(Change {
                    turn: -360.0 * e,
                    scale: 1.0 / (1.0 + 2.0 * e),
                    radial: 0.5 * e,
                    ..Change::NONE
                }),
            )
        }
        // Glitching up to the cut in the middle, and down from it.
        TransitionKind::Glitch => {
            let glitch = 1.0 - (2.0 * done - 1.0).abs();
            let change = Change {
                glitch,
                ..Change::NONE
            };
            if done < 0.5 {
                (some(change), None)
            } else {
                (None, some(change))
            }
        }
    }
}

/// How far a whip pan has moved `t` of the way through: slow at the ends,
/// more than half the way in the middle tenth.
fn whip(t: f64) -> f64 {
    let steep = 1.0 / (1.0 + (-24.0 * (t - 0.5)).exp());
    let ends = (1.0 / (1.0 + 12.0_f64.exp()), 1.0 / (1.0 + (-12.0_f64).exp()));
    ((steep - ends.0) / (ends.1 - ends.0)).clamp(0.0, 1.0)
}

/// Smoothly in and out.
fn ease(t: f64) -> f64 {
    t * t * (3.0 - 2.0 * t)
}

/// `clip`'s picture at `at` (which may lie past its edges) with `change`;
/// `seed` picks a glitch's pattern for the moment.
fn seen(
    project: &Project,
    clip: &Clip,
    (rate, frame): (Rate, (u32, u32)),
    at: Time,
    change: Change,
    seed: u32,
) -> Option<Layer> {
    let media = project.media.get(&clip.media)?;
    // Its look and effects are as at its nearest frame.
    let last = rate.frame_start(rate.frame_at(clip.end()) - 1).max(clip.start);
    let inside = at.max(clip.start).min(last);
    let look = change.applied(clip.look_at(inside));
    let mut layer = layer_seen(
        clip,
        media,
        frame,
        inside,
        look,
        source_time(clip, media, at, inside),
    )?;
    layer.effects.extend(change.passes(seed));
    Some(layer)
}

/// Where in its file `clip` is read at `at`: past its edge while its file
/// goes on and it plays at one speed, else at its nearest frame `inside`.
fn source_time(clip: &Clip, media: &MediaRef, at: Time, inside: Time) -> Time {
    if !clip.ramp.is_empty() {
        return clip.source_at(inside);
    }
    let wanted = clip.source_at(at);
    let last_frame = media
        .info
        .video
        .as_ref()
        .map(|video| video.frame_rate)
        .map(|rate| rate.frame_start(rate.frame_at(media.duration) - 1))
        .unwrap_or(media.duration);
    if wanted < Time::ZERO || wanted > last_frame {
        clip.source_at(inside)
    } else {
        wanted
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dissolve_fades_the_next_picture_in_over_the_last() {
        let (from, to) = looks(TransitionKind::Dissolve, 0.25);
        assert_eq!(from, Some(Change::NONE));
        assert_eq!(to.map(|c| c.opacity), Some(0.25));
    }

    #[test]
    fn a_dip_shows_one_picture_at_a_time_through_black() {
        let (from, to) = looks(TransitionKind::DipToBlack, 0.25);
        assert_eq!((from.map(|c| c.opacity), to), (Some(0.5), None));
        let (from, to) = looks(TransitionKind::DipToBlack, 0.75);
        assert_eq!((from, to.map(|c| c.opacity)), (None, Some(0.5)));
    }

    #[test]
    fn a_wipe_and_a_push_move_across_the_frame() {
        let (_, to) = looks(TransitionKind::Wipe, 0.3);
        let look = to.expect("seen").applied(Look::PLAIN);
        assert_eq!(look.crop_right, 700_000);
        assert_eq!(looks(TransitionKind::Wipe, 0.0).1, None, "nothing of it yet");
        let (from, to) = looks(TransitionKind::Push, 0.5);
        assert_eq!(from.expect("seen").applied(Look::PLAIN).x, -500_000);
        assert_eq!(to.expect("seen").applied(Look::PLAIN).x, 500_000);
    }

    #[test]
    fn a_slide_moves_only_the_next_picture() {
        let (from, to) = looks(TransitionKind::Slide, 0.5);
        assert_eq!(from, Some(Change::NONE));
        assert_eq!(to.expect("seen").applied(Look::PLAIN).x, 500_000);
    }

    #[test]
    fn a_spin_turns_one_picture_out_and_the_next_in() {
        let (from, to) = looks(TransitionKind::Spin, 0.25);
        let out = from.expect("the last").applied(Look::PLAIN);
        assert_eq!((out.turn, to), (90_000_000, None));
        let (from, to) = looks(TransitionKind::Spin, 1.0);
        assert_eq!(from, None);
        let settled = to.expect("the next").applied(Look::PLAIN);
        assert_eq!((settled.turn, settled.scale), (0, Look::PLAIN.scale));
    }

    #[test]
    fn a_whip_pan_is_fastest_and_smeared_in_the_middle() {
        assert!(whip(0.0) < 0.001 && whip(1.0) > 0.999);
        assert!(whip(0.55) - whip(0.45) > 0.5, "most of the move in the middle");
        let (from, _) = looks(TransitionKind::WhipPan, 0.5);
        let passes = from.expect("seen").passes(0);
        assert!(matches!(passes[..], [render::Effect::Smear { length, .. }] if length > 100.0));
        let (start, _) = looks(TransitionKind::WhipPan, 0.0);
        assert!(
            start.expect("seen").passes(0).is_empty(),
            "no smear standing still"
        );
    }

    #[test]
    fn a_luma_fade_and_a_glitch_add_their_passes() {
        let (_, to) = looks(TransitionKind::LumaFade, 0.3);
        assert!(matches!(
            to.expect("seen").passes(0)[..],
            [render::Effect::Reveal { done, .. }] if (done - 0.3).abs() < 0.001
        ));
        let (from, to) = looks(TransitionKind::Glitch, 0.4);
        assert_eq!(to, None, "the cut is in the middle");
        assert_eq!(from.expect("seen").passes(7).len(), 2, "glitch and split");
        let (from, to) = looks(TransitionKind::Glitch, 0.6);
        assert_eq!((from, to.map(|c| c.glitch > 0.7)), (None, Some(true)));
    }

    #[test]
    fn shape_wipes_uncover_the_next_picture_inside_a_growing_shape() {
        for (kind, shape) in [
            (TransitionKind::Iris, 0),
            (TransitionKind::ClockWipe, 1),
            (TransitionKind::Blinds, 2),
            (TransitionKind::BarnDoors, 3),
            (TransitionKind::Star, 4),
            (TransitionKind::Heart, 5),
            (TransitionKind::Diamond, 6),
        ] {
            assert_eq!(looks(kind, 0.0).1, None, "{kind:?}: nothing of it yet");
            let (from, to) = looks(kind, 0.5);
            assert_eq!(from, Some(Change::NONE));
            let passes = to.expect("seen").passes(0);
            assert!(
                matches!(passes[..], [render::Effect::Shape { shape: s, done }] if s == shape && done > 0.0 && done < 1.0),
                "{kind:?}: {passes:?}"
            );
        }
    }

    #[test]
    fn a_dip_to_white_washes_one_picture_at_a_time() {
        let (from, to) = looks(TransitionKind::DipToWhite, 0.25);
        assert_eq!(to, None);
        assert!(matches!(
            from.expect("seen").passes(0)[..],
            [render::Effect::Wash { amount, .. }] if (amount - 0.5).abs() < 1e-6
        ));
        let (from, to) = looks(TransitionKind::DipToWhite, 0.5);
        assert_eq!(
            (from, to.map(|c| c.wash)),
            (None, Some(1.0)),
            "all white at the cut"
        );
        let (from, to) = looks(TransitionKind::DipToWhite, 1.0);
        assert_eq!(from, None);
        assert!(to.expect("seen").passes(0).is_empty(), "clear by the end");
    }

    #[test]
    fn a_blur_dissolve_blurs_the_last_away_and_the_next_in() {
        let (from, to) = looks(TransitionKind::BlurDissolve, 0.5);
        let (from, to) = (from.expect("seen"), to.expect("seen"));
        assert!(from.blur > 20.0 && to.blur > 20.0 && (to.opacity - 0.5).abs() < 1e-9);
        let (_, to) = looks(TransitionKind::BlurDissolve, 1.0);
        assert!(to.expect("seen").passes(0).is_empty(), "sharp by the end");
    }

    #[test]
    fn every_new_transition_changes_the_pictures_and_leaves_the_next_as_it_is_by_the_end() {
        for kind in [
            TransitionKind::ZoomBlur,
            TransitionKind::PixelateThrough,
            TransitionKind::FilmBurn,
            TransitionKind::LightLeak,
            TransitionKind::Ink,
            TransitionKind::CubeSpin,
            TransitionKind::Flip,
            TransitionKind::PageTurn,
            TransitionKind::Stretch,
            TransitionKind::SpinZoom,
        ] {
            let (from, to) = looks(kind, 0.3);
            let moved = |c: Option<Change>| c.is_some_and(|c| c != Change::NONE);
            assert!(moved(from) || moved(to), "{kind:?} changes something at 0.3");
            let (_, end) = looks(kind, 1.0);
            let end = end.expect("the next is seen by the end");
            assert!(end.passes(0).is_empty(), "{kind:?}: {:?}", end.passes(0));
            assert_eq!(end.applied(Look::PLAIN), Look::PLAIN, "{kind:?}");
        }
    }

    #[test]
    fn a_cube_keeps_its_two_faces_together_at_their_edge() {
        let (from, to) = looks(TransitionKind::CubeSpin, 0.5);
        let (from, to) = (from.expect("seen"), to.expect("seen"));
        // The last's right edge and the next's left edge both half way across.
        assert!((from.shift + 1.0 - (to.shift + 0.0)).abs() < 1e-9);
        assert_eq!(from.flat_turn.map(|t| t.1), Some(1.0));
        assert_eq!(to.flat_turn.map(|t| t.1), Some(0.0));
    }

    #[test]
    fn its_own_crop_and_opacity_are_kept_under_the_change() {
        let look = Look {
            crop_right: 900_000,
            opacity: 500_000,
            ..Look::PLAIN
        };
        let changed = Change {
            opacity: 0.5,
            keep: 0.5,
            ..Change::NONE
        }
        .applied(look);
        assert_eq!((changed.crop_right, changed.opacity), (900_000, 250_000));
    }
}
