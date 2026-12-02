//! Small pictures of what each effect, transition and title does, drawn
//! with shapes rather than read from files: a little scene (sky, ground,
//! sun) with the effect's mark on it. Cheap to draw every frame and the
//! same in every theme.

use egui::{Color32, Painter, Pos2, Rect, Stroke, pos2, vec2};
use project::{EffectKind, TitleStyle, TransitionKind};

use super::Item;

const SKY: Color32 = Color32::from_rgb(46, 64, 92);
const GROUND: Color32 = Color32::from_rgb(54, 96, 72);
const SUN: Color32 = Color32::from_rgb(240, 196, 92);
/// The second shot of a transition: a warmer scene.
const SKY_B: Color32 = Color32::from_rgb(120, 64, 72);
const GROUND_B: Color32 = Color32::from_rgb(150, 110, 70);

/// Draws `item`'s picture in `r`.
pub fn draw(p: &Painter, r: Rect, item: Item) {
    let p = p.with_clip_rect(r.intersect(p.clip_rect()));
    match item {
        Item::Effect(kind) => {
            scene(&p, r, SKY, GROUND);
            effect(&p, r, kind);
        }
        Item::Transition(kind) => transition(&p, r, kind),
        Item::Title(style) => title(&p, r, style),
        Item::Frame(frame) => webcam(&p, r, frame),
        // Drawn by its first effect's picture where it is known.
        Item::Recipe(_) => scene(&p, r, SKY, GROUND),
    }
    p.rect_stroke(
        r,
        4.0,
        Stroke::new(1.0, Color32::from_white_alpha(24)),
        egui::StrokeKind::Inside,
    );
}

/// A point at a share of `r`'s width and height.
fn at(r: Rect, x: f32, y: f32) -> Pos2 {
    pos2(r.left() + r.width() * x, r.top() + r.height() * y)
}

fn scene(p: &Painter, r: Rect, sky: Color32, ground: Color32) {
    p.rect_filled(r, 4.0, sky);
    let land = Rect::from_min_max(at(r, 0.0, 0.66), r.max);
    p.rect_filled(land, 0.0, ground);
    p.circle_filled(at(r, 0.7, 0.36), r.height() * 0.14, SUN);
}

fn effect(p: &Painter, r: Rect, kind: EffectKind) {
    let sun = at(r, 0.7, 0.36);
    match kind {
        EffectKind::Vignette(_) => {
            for i in 0..6 {
                let inset = i as f32 * r.height() * 0.05;
                let alpha = 70 - i * 11;
                p.rect_stroke(
                    r.shrink(inset),
                    4.0,
                    Stroke::new(r.height() * 0.06, Color32::from_black_alpha(alpha as u8)),
                    egui::StrokeKind::Inside,
                );
            }
        }
        EffectKind::Grain(_) => {
            for i in 0..60u32 {
                let x = (i.wrapping_mul(2_654_435_761) % 997) as f32 / 997.0;
                let y = (i.wrapping_mul(40_503).wrapping_add(17) % 991) as f32 / 991.0;
                p.circle_filled(at(r, x, y), 0.8, Color32::from_white_alpha(90));
            }
        }
        EffectKind::Sharpen(_) => {
            p.circle_stroke(sun, r.height() * 0.14, Stroke::new(1.2, Color32::WHITE));
            p.line_segment(
                [at(r, 0.0, 0.66), at(r, 1.0, 0.66)],
                Stroke::new(1.2, Color32::WHITE),
            );
        }
        EffectKind::Glow(_) => {
            for i in 1..5 {
                p.circle_filled(
                    sun,
                    r.height() * (0.14 + 0.06 * i as f32),
                    Color32::from_rgba_unmultiplied(255, 220, 140, 34),
                );
            }
        }
        EffectKind::Blur(_) => soft_box(p, Rect::from_min_max(at(r, 0.15, 0.25), at(r, 0.5, 0.75))),
        EffectKind::Pixelate(_) => {
            let shades = [90u8, 130, 70, 150, 110, 80];
            let cell = vec2(r.width() * 0.12, r.height() * 0.2);
            for (i, shade) in shades.iter().enumerate() {
                let corner = at(r, 0.14, 0.3) + vec2(cell.x * (i % 3) as f32, cell.y * (i / 3) as f32);
                p.rect_filled(Rect::from_min_size(corner, cell), 0.0, Color32::from_gray(*shade));
            }
        }
        EffectKind::Zoom(_) => {
            let inner = Rect::from_center_size(sun, r.size() * 0.4);
            let stroke = Stroke::new(1.2, Color32::WHITE);
            p.rect_stroke(inner, 2.0, stroke, egui::StrokeKind::Inside);
            for (a, b) in [
                (r.left_top(), inner.left_top()),
                (r.right_top(), inner.right_top()),
                (r.left_bottom(), inner.left_bottom()),
                (r.right_bottom(), inner.right_bottom()),
            ] {
                p.line_segment([a, b], Stroke::new(1.0, Color32::from_white_alpha(140)));
            }
        }
        EffectKind::Shake(_) => {
            for (dx, dy) in [(-3.0, 1.0), (3.0, -1.5)] {
                p.circle_filled(
                    sun + vec2(dx, dy),
                    r.height() * 0.14,
                    Color32::from_rgba_unmultiplied(240, 196, 92, 90),
                );
            }
            p.line_segment(
                [at(r, 0.1, 0.5), at(r, 0.3, 0.45)],
                Stroke::new(1.0, Color32::WHITE),
            );
            p.line_segment(
                [at(r, 0.1, 0.56), at(r, 0.3, 0.6)],
                Stroke::new(1.0, Color32::WHITE),
            );
        }
        EffectKind::Pan(_) => arrow(p, at(r, 0.15, 0.5), at(r, 0.85, 0.5)),
        EffectKind::Mirror(_) => {
            // The sun again on the other side, and the line it turns over.
            p.circle_filled(at(r, 0.3, 0.36), r.height() * 0.14, SUN.gamma_multiply(0.7));
            p.line_segment(
                [at(r, 0.5, 0.08), at(r, 0.5, 0.92)],
                Stroke::new(1.2, Color32::from_white_alpha(200)),
            );
        }
        EffectKind::Corners(_) => {
            // The shape it leaves: round at the corners.
            let inner = r.shrink(r.height() * 0.12);
            p.rect_stroke(
                inner,
                r.height() * 0.3,
                Stroke::new(1.5, Color32::WHITE),
                egui::StrokeKind::Inside,
            );
        }
        EffectKind::Outline(_) => {
            let inner = r.shrink(r.height() * 0.14);
            p.rect_stroke(
                inner,
                4.0,
                Stroke::new(2.0, Color32::WHITE),
                egui::StrokeKind::Outside,
            );
        }
        EffectKind::Shadow(_) => {
            let card = Rect::from_min_max(at(r, 0.22, 0.18), at(r, 0.66, 0.66));
            p.rect_filled(
                card.translate(vec2(4.0, 4.0)),
                3.0,
                Color32::from_black_alpha(140),
            );
            p.rect_filled(card, 3.0, Color32::from_rgb(196, 204, 220));
        }
        EffectKind::Key(_) => {
            // Half still the screen, half keyed: the scene shows through
            // round a figure.
            let half = Rect::from_min_max(r.min, at(r, 0.5, 1.0));
            p.rect_filled(half, 0.0, Color32::from_rgb(40, 180, 70));
            let figure = Color32::from_rgb(214, 170, 140);
            p.circle_filled(at(r, 0.5, 0.42), r.height() * 0.13, figure);
            p.rect_filled(
                Rect::from_min_max(at(r, 0.36, 0.6), at(r, 0.64, 1.0)),
                6.0,
                Color32::from_rgb(70, 80, 110),
            );
        }
        EffectKind::Mono(_) | EffectKind::Sepia(_) | EffectKind::Duotone(_) | EffectKind::Invert(_) => {
            // The scene again in the look's colours.
            let (sky, ground, light) = match kind {
                EffectKind::Mono(_) => (
                    Color32::from_gray(60),
                    Color32::from_gray(80),
                    Color32::from_gray(200),
                ),
                EffectKind::Sepia(_) => (
                    Color32::from_rgb(96, 74, 52),
                    Color32::from_rgb(112, 88, 60),
                    Color32::from_rgb(230, 200, 150),
                ),
                EffectKind::Duotone(_) => (
                    Color32::from_rgb(70, 30, 120),
                    Color32::from_rgb(110, 50, 110),
                    Color32::from_rgb(255, 170, 60),
                ),
                _ => (
                    Color32::from_rgb(209, 191, 163),
                    Color32::from_rgb(201, 159, 183),
                    Color32::from_rgb(15, 59, 163),
                ),
            };
            scene(p, r, sky, ground);
            p.circle_filled(sun, r.height() * 0.14, light);
        }
        EffectKind::Split(_) => {
            // The sun in red and blue, drawn apart.
            let size = r.height() * 0.14;
            p.circle_filled(
                sun - vec2(3.0, 0.0),
                size,
                Color32::from_rgba_unmultiplied(255, 40, 40, 140),
            );
            p.circle_filled(
                sun + vec2(3.0, 0.0),
                size,
                Color32::from_rgba_unmultiplied(40, 120, 255, 140),
            );
        }
        EffectKind::Smear(_) => {
            for i in 1..5 {
                p.circle_filled(
                    sun - vec2(i as f32 * 3.0, 0.0),
                    r.height() * 0.14,
                    Color32::from_rgba_unmultiplied(240, 196, 92, 50),
                );
            }
        }
        EffectKind::Radial(_) => {
            let middle = r.center();
            for i in 0..12 {
                let a = i as f32 / 12.0 * std::f32::consts::TAU;
                let way = vec2(a.cos(), a.sin());
                p.line_segment(
                    [middle + way * r.height() * 0.2, middle + way * r.height() * 0.6],
                    Stroke::new(1.0, Color32::from_white_alpha(90)),
                );
            }
        }
        EffectKind::Lens(_) => {
            let stroke = Stroke::new(1.0, Color32::from_white_alpha(130));
            for i in 1..4 {
                p.circle_stroke(r.center(), r.height() * 0.15 * i as f32, stroke);
            }
        }
        EffectKind::Tile(_) => {
            let stroke = Stroke::new(1.0, Color32::from_black_alpha(160));
            for i in 1..3 {
                let x = r.left() + r.width() * i as f32 / 3.0;
                let y = r.top() + r.height() * i as f32 / 3.0;
                p.line_segment([pos2(x, r.top()), pos2(x, r.bottom())], stroke);
                p.line_segment([pos2(r.left(), y), pos2(r.right(), y)], stroke);
            }
        }
        EffectKind::Kaleidoscope(_) => {
            let middle = r.center();
            for i in 0..6 {
                let a = i as f32 / 6.0 * std::f32::consts::TAU;
                let way = vec2(a.cos(), a.sin()) * r.height() * 0.45;
                p.line_segment(
                    [middle, middle + way],
                    Stroke::new(1.0, Color32::from_white_alpha(150)),
                );
                p.circle_filled(middle + way * 0.6, r.height() * 0.07, SUN);
            }
        }
        EffectKind::Posterise(_) => {
            for (i, shade) in [60u8, 120, 190].into_iter().enumerate() {
                let band = Rect::from_min_size(
                    at(r, 0.0, 0.4 + 0.2 * i as f32),
                    vec2(r.width(), r.height() * 0.2),
                );
                p.rect_filled(band, 0.0, Color32::from_rgb(shade, shade / 2, shade / 3));
            }
        }
        EffectKind::Halftone(_) => {
            let step = r.height() / 6.0;
            for row in 0..6 {
                for col in 0..((r.width() / step) as i32) {
                    let middle = r.min + vec2((col as f32 + 0.5) * step, (row as f32 + 0.5) * step);
                    let size = step * 0.12 * (1.0 + row as f32 * 0.5);
                    p.circle_filled(middle, size, Color32::from_black_alpha(170));
                }
            }
        }
        EffectKind::Scanlines(_) => {
            let mut y = r.top();
            while y < r.bottom() {
                p.line_segment(
                    [pos2(r.left(), y), pos2(r.right(), y)],
                    Stroke::new(1.0, Color32::from_black_alpha(120)),
                );
                y += 3.0;
            }
        }
        EffectKind::Leak(_) => {
            p.circle_filled(
                at(r, 0.1, 0.1),
                r.height() * 0.5,
                Color32::from_rgba_unmultiplied(255, 140, 60, 70),
            );
            p.circle_filled(
                at(r, 0.1, 0.1),
                r.height() * 0.3,
                Color32::from_rgba_unmultiplied(255, 170, 90, 90),
            );
        }
        EffectKind::Flare(_) => {
            let light = at(r, 0.3, 0.3);
            p.line_segment(
                [
                    light - vec2(r.width() * 0.3, 0.0),
                    light + vec2(r.width() * 0.3, 0.0),
                ],
                Stroke::new(1.0, Color32::from_white_alpha(200)),
            );
            p.circle_filled(light, r.height() * 0.08, Color32::WHITE);
            for i in 1..4 {
                let along = light + (r.center() - light) * (0.6 * i as f32);
                p.circle_stroke(
                    along,
                    r.height() * 0.05 * i as f32,
                    Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 220, 160, 120)),
                );
            }
        }
        EffectKind::Speed(_) => {
            let middle = r.center();
            for i in 0..16 {
                let a = i as f32 / 16.0 * std::f32::consts::TAU + 0.2;
                let way = vec2(a.cos(), a.sin());
                p.line_segment(
                    [middle + way * r.height() * 0.35, middle + way * r.width()],
                    Stroke::new(1.5, Color32::WHITE),
                );
            }
        }
        EffectKind::Motion(_) => {
            // A ball moving right, its trail fading behind it.
            let ball = at(r, 0.65, 0.5);
            for i in (1..7).rev() {
                p.circle_filled(
                    ball - vec2(i as f32 * 4.0, 0.0),
                    r.height() * 0.16,
                    Color32::from_rgba_unmultiplied(240, 196, 92, (90 - i * 12) as u8),
                );
            }
            p.circle_filled(ball, r.height() * 0.16, Color32::from_rgb(240, 196, 92));
        }
        EffectKind::Backdrop(_) => {
            // A sharp band across the middle, a soft copy above and below.
            p.rect_filled(r, 0.0, Color32::from_rgb(70, 90, 120));
            let band = Rect::from_center_size(r.center(), vec2(r.width(), r.height() * 0.4));
            p.rect_filled(band, 0.0, Color32::from_rgb(110, 170, 230));
            p.circle_filled(
                band.center(),
                band.height() * 0.3,
                Color32::from_rgb(240, 196, 92),
            );
        }
        EffectKind::Snow(_)
        | EffectKind::Rain(_)
        | EffectKind::Confetti(_)
        | EffectKind::Sparks(_)
        | EffectKind::Embers(_)
        | EffectKind::Dust(_) => {
            let sky = match kind {
                EffectKind::Sparks(_) | EffectKind::Embers(_) => Color32::from_rgb(30, 20, 30),
                _ => Color32::from_rgb(60, 80, 110),
            };
            p.rect_filled(r, 0.0, sky);
            for i in 0..18 {
                let x = (i * 37 % 100) as f32 / 100.0;
                let y = (i * 61 % 100) as f32 / 100.0;
                let c = at(r, x, y);
                match kind {
                    EffectKind::Rain(_) => {
                        p.line_segment(
                            [c, c + vec2(-1.0, 6.0)],
                            Stroke::new(1.0, Color32::from_rgb(170, 190, 220)),
                        );
                    }
                    EffectKind::Confetti(_) => {
                        let colours = [
                            Color32::from_rgb(255, 40, 50),
                            Color32::from_rgb(255, 200, 0),
                            Color32::from_rgb(30, 150, 255),
                            Color32::from_rgb(60, 220, 80),
                        ];
                        p.rect_filled(Rect::from_center_size(c, vec2(3.0, 2.0)), 0.0, colours[i % 4]);
                    }
                    EffectKind::Sparks(_) => {
                        p.circle_filled(c, 1.0, Color32::from_rgb(255, 220, 120));
                    }
                    EffectKind::Embers(_) => {
                        p.circle_filled(c, 1.6, Color32::from_rgb(255, 120, 30));
                    }
                    EffectKind::Dust(_) => {
                        p.circle_filled(c, 0.8, Color32::from_white_alpha(120));
                    }
                    _ => {
                        p.circle_filled(c, 1.6, Color32::WHITE);
                    }
                }
            }
        }
        EffectKind::Ring(_) | EffectKind::Frame(_) | EffectKind::Arrow(_) => {
            scene(p, r, SKY, GROUND);
            let red = Stroke::new(2.0, Color32::from_rgb(235, 40, 50));
            let c = at(r, 0.55, 0.5);
            match kind {
                EffectKind::Ring(_) => {
                    p.circle_stroke(c, r.height() * 0.25, red);
                }
                EffectKind::Frame(_) => {
                    p.rect_stroke(
                        Rect::from_center_size(c, vec2(r.height() * 0.7, r.height() * 0.5)),
                        0.0,
                        red,
                        egui::StrokeKind::Middle,
                    );
                }
                _ => {
                    let tail = at(r, 0.2, 0.85);
                    p.line_segment([tail, c], red);
                    p.line_segment([c, c + vec2(-7.0, 1.0)], red);
                    p.line_segment([c, c + vec2(-1.0, 7.0)], red);
                }
            }
        }
        EffectKind::Progress(_) => {
            scene(p, r, SKY, GROUND);
            let bar = Rect::from_min_max(at(r, 0.0, 0.9), r.max);
            p.rect_filled(bar, 0.0, Color32::from_black_alpha(120));
            p.rect_filled(Rect::from_min_max(bar.min, at(r, 0.6, 1.0)), 0.0, Color32::WHITE);
        }
        EffectKind::Timer(_) => {
            scene(p, r, SKY, GROUND);
            let plate = Rect::from_center_size(at(r, 0.5, 0.3), vec2(r.width() * 0.6, r.height() * 0.3));
            p.rect_filled(plate, 2.0, Color32::from_black_alpha(160));
            p.text(
                plate.center(),
                egui::Align2::CENTER_CENTER,
                "0:30",
                egui::FontId::monospace(plate.height() * 0.7),
                Color32::WHITE,
            );
        }
        EffectKind::Wave(_) | EffectKind::Haze(_) | EffectKind::Drift(_) => {
            // Lines across, bent as the picture is.
            let (rows, bend, colour) = match kind {
                EffectKind::Wave(_) => (5, 0.06, Color32::from_white_alpha(170)),
                EffectKind::Haze(_) => (8, 0.02, Color32::from_rgba_unmultiplied(255, 220, 170, 110)),
                _ => (4, 0.1, Color32::from_rgba_unmultiplied(220, 200, 255, 140)),
            };
            for row in 0..rows {
                let y = (row as f32 + 0.5) / rows as f32;
                let points: Vec<Pos2> = (0..=24)
                    .map(|i| {
                        let x = i as f32 / 24.0;
                        let turns = if rows > 6 { 9.0 } else { 2.0 };
                        at(
                            r,
                            x,
                            y + bend * (x * std::f32::consts::TAU * turns + row as f32).sin(),
                        )
                    })
                    .collect();
                p.add(egui::Shape::line(points, Stroke::new(1.2, colour)));
            }
        }
        EffectKind::Ripple(_) => {
            for i in 1..5 {
                p.circle_stroke(
                    at(r, 0.5, 0.5),
                    r.height() * 0.12 * i as f32,
                    Stroke::new(1.2, Color32::from_white_alpha(200 - i * 35)),
                );
            }
        }
        EffectKind::Swirl(_) => {
            let middle = at(r, 0.5, 0.5);
            let points: Vec<Pos2> = (0..=60)
                .map(|i| {
                    let t = i as f32 / 60.0;
                    let angle = t * std::f32::consts::TAU * 2.5;
                    middle + vec2(angle.cos(), angle.sin()) * r.height() * 0.45 * t
                })
                .collect();
            p.add(egui::Shape::line(points, Stroke::new(1.6, Color32::WHITE)));
        }
        EffectKind::Bulge(_) => {
            // A grid swollen out round the middle.
            let middle = at(r, 0.5, 0.5);
            let swell = |q: Pos2| {
                let d = q - middle;
                let t = (d.length() / (r.height() * 0.6)).min(1.0);
                middle + d * t.powf(-0.35).min(2.0) * t.max(0.0001).powf(0.35)
            };
            for i in 0..=6 {
                let f = i as f32 / 6.0;
                let across: Vec<Pos2> = (0..=20).map(|j| swell(at(r, j as f32 / 20.0, f))).collect();
                let down: Vec<Pos2> = (0..=20).map(|j| swell(at(r, f, j as f32 / 20.0))).collect();
                let line = Stroke::new(1.0, Color32::from_white_alpha(150));
                p.add(egui::Shape::line(across, line));
                p.add(egui::Shape::line(down, line));
            }
        }
        EffectKind::Frost(_) => {
            p.rect_filled(r, 0.0, Color32::from_white_alpha(40));
            for i in 0..60u32 {
                let x = ((i * 37) % 61) as f32 / 61.0;
                let y = ((i * 53) % 47) as f32 / 47.0;
                p.circle_filled(at(r, x, y), 1.2, Color32::from_white_alpha(120));
            }
        }
        EffectKind::Echo(_) => {
            // A ball and fainter copies of it behind.
            for i in (0..4).rev() {
                let alpha = 255 - i * 60;
                p.circle_filled(
                    at(r, 0.7 - i as f32 * 0.13, 0.5),
                    r.height() * 0.16,
                    Color32::from_rgba_unmultiplied(255, 210, 90, alpha as u8),
                );
            }
        }
        EffectKind::Strobe(_) => {
            p.rect_filled(Rect::from_min_max(r.min, at(r, 0.5, 1.0)), 0.0, Color32::BLACK);
            let bolt = [
                at(r, 0.56, 0.15),
                at(r, 0.46, 0.55),
                at(r, 0.54, 0.55),
                at(r, 0.44, 0.9),
            ];
            p.add(egui::Shape::line(bolt.to_vec(), Stroke::new(2.0, Color32::WHITE)));
        }
        EffectKind::Dirt(_) => {
            scene(p, r, SKY, GROUND);
            for (x, y, s) in [(0.25, 0.3, 0.2), (0.7, 0.6, 0.25), (0.55, 0.25, 0.12)] {
                p.circle_filled(at(r, x, y), r.height() * s, Color32::from_white_alpha(50));
            }
        }
        EffectKind::Rays(_) => {
            p.rect_filled(r, 0.0, Color32::from_rgb(40, 60, 50));
            let sun = at(r, 0.5, 0.15);
            for i in 0..7 {
                let x = 0.1 + i as f32 * 0.13;
                p.add(egui::Shape::convex_polygon(
                    vec![sun, at(r, x, 1.0), at(r, x + 0.05, 1.0)],
                    Color32::from_rgba_unmultiplied(255, 240, 200, 50),
                    Stroke::NONE,
                ));
            }
            p.circle_filled(sun, r.height() * 0.1, Color32::from_rgb(255, 245, 210));
        }
        EffectKind::Cartoon(_) => {
            p.rect_filled(r, 0.0, Color32::from_rgb(110, 190, 240));
            p.rect_filled(
                Rect::from_min_max(at(r, 0.0, 0.65), r.max),
                0.0,
                Color32::from_rgb(90, 200, 90),
            );
            p.circle_filled(
                at(r, 0.5, 0.45),
                r.height() * 0.22,
                Color32::from_rgb(250, 200, 60),
            );
            p.circle_stroke(
                at(r, 0.5, 0.45),
                r.height() * 0.22,
                Stroke::new(2.0, Color32::BLACK),
            );
            p.line_segment(
                [at(r, 0.0, 0.65), at(r, 1.0, 0.65)],
                Stroke::new(2.0, Color32::BLACK),
            );
        }
        EffectKind::Neon(_) => {
            p.rect_filled(r, 0.0, Color32::BLACK);
            p.circle_stroke(
                at(r, 0.5, 0.45),
                r.height() * 0.24,
                Stroke::new(2.0, Color32::from_rgb(255, 60, 200)),
            );
            p.line_segment(
                [at(r, 0.1, 0.8), at(r, 0.9, 0.8)],
                Stroke::new(2.0, Color32::from_rgb(60, 220, 255)),
            );
        }
        EffectKind::Thermal(_) => {
            p.rect_filled(r, 0.0, Color32::from_rgb(20, 0, 60));
            p.circle_filled(at(r, 0.5, 0.5), r.height() * 0.32, Color32::from_rgb(200, 0, 110));
            p.circle_filled(at(r, 0.5, 0.5), r.height() * 0.2, Color32::from_rgb(255, 140, 0));
            p.circle_filled(
                at(r, 0.5, 0.5),
                r.height() * 0.09,
                Color32::from_rgb(255, 250, 200),
            );
        }
        EffectKind::Night(_) => {
            p.rect_filled(r, 0.0, Color32::BLACK);
            p.circle_filled(r.center(), r.height() * 0.45, Color32::from_rgb(30, 120, 40));
            p.circle_filled(
                at(r, 0.55, 0.45),
                r.height() * 0.12,
                Color32::from_rgb(160, 255, 170),
            );
        }
        EffectKind::Gradient(_) => {
            for i in 0..12 {
                let x0 = i as f32 / 12.0;
                let t = x0;
                let c = if t < 0.5 {
                    lerp_colour((10, 8, 60), (220, 40, 120), t * 2.0)
                } else {
                    lerp_colour((220, 40, 120), (255, 220, 110), t * 2.0 - 1.0)
                };
                p.rect_filled(
                    Rect::from_min_max(at(r, x0, 0.0), at(r, x0 + 1.0 / 12.0, 1.0)),
                    0.0,
                    c,
                );
            }
        }
        EffectKind::Pop(_) => {
            p.rect_filled(r, 0.0, Color32::from_gray(120));
            p.rect_filled(
                Rect::from_min_max(at(r, 0.0, 0.65), r.max),
                0.0,
                Color32::from_gray(80),
            );
            p.circle_filled(at(r, 0.5, 0.45), r.height() * 0.2, Color32::from_rgb(230, 30, 40));
        }
        EffectKind::OldFilm(_) => {
            p.rect_filled(r, 0.0, Color32::from_rgb(150, 120, 85));
            p.circle_filled(
                at(r, 0.5, 0.45),
                r.height() * 0.22,
                Color32::from_rgb(200, 170, 125),
            );
            for x in [0.3, 0.72] {
                p.line_segment(
                    [at(r, x, 0.0), at(r, x, 1.0)],
                    Stroke::new(1.0, Color32::from_rgb(235, 220, 190)),
                );
            }
            p.circle_filled(at(r, 0.2, 0.7), 1.5, Color32::from_rgb(40, 30, 20));
        }
        EffectKind::Tape(_) => {
            scene(p, r, SKY, GROUND);
            // Colour smeared to the right of a shape.
            p.rect_filled(
                Rect::from_min_max(at(r, 0.35, 0.3), at(r, 0.7, 0.7)),
                0.0,
                Color32::from_rgba_unmultiplied(255, 60, 60, 90),
            );
            p.rect_filled(
                Rect::from_min_max(at(r, 0.3, 0.3), at(r, 0.55, 0.7)),
                0.0,
                Color32::from_rgb(230, 230, 230),
            );
            p.rect_filled(
                Rect::from_min_max(at(r, 0.0, 0.88), at(r, 1.0, 0.96)),
                0.0,
                Color32::from_white_alpha(120),
            );
        }
        EffectKind::Crt(_) => {
            p.rect_filled(r, 0.0, Color32::BLACK);
            let screen = r.shrink(3.0);
            p.rect_filled(screen, screen.height() * 0.2, Color32::from_rgb(60, 110, 90));
            for i in 0..8 {
                let y = screen.top() + screen.height() * i as f32 / 8.0;
                p.line_segment(
                    [
                        egui::pos2(screen.left() + 2.0, y),
                        egui::pos2(screen.right() - 2.0, y),
                    ],
                    Stroke::new(1.0, Color32::from_black_alpha(90)),
                );
            }
        }
        EffectKind::Pulse(_) => {
            // Rings going out from a bright middle, as a beat.
            for (i, alpha) in [(1.0, 200u8), (2.0, 120), (3.0, 60)] {
                p.circle_stroke(
                    r.center(),
                    r.height() * 0.12 * i,
                    Stroke::new(2.0, Color32::from_rgba_unmultiplied(240, 196, 92, alpha)),
                );
            }
            p.circle_filled(r.center(), r.height() * 0.08, Color32::WHITE);
        }
        EffectKind::Flash(_) => {
            // The scene washed white, brightest at one side.
            p.rect_filled(r, 0.0, Color32::from_rgba_unmultiplied(255, 255, 255, 170));
            p.circle_filled(at(r, 0.3, 0.45), r.height() * 0.3, Color32::WHITE);
        }
        EffectKind::Rewind(_) => {
            // Lines shifted sideways, a band of noise, and ◀◀.
            for (y, dx) in [(0.2, 3.0), (0.4, -2.0), (0.62, 5.0), (0.8, -3.0)] {
                let band = Rect::from_min_size(at(r, 0.0, y), vec2(r.width(), 2.0));
                p.rect_filled(
                    band.translate(vec2(dx, 0.0)),
                    0.0,
                    Color32::from_rgba_unmultiplied(255, 255, 255, 90),
                );
            }
            let h = r.height() * 0.22;
            for i in 0..2 {
                let tip = at(r, 0.1, 0.22) + vec2(i as f32 * h * 0.9, 0.0);
                p.add(egui::Shape::convex_polygon(
                    vec![tip, tip + vec2(h * 0.9, -h * 0.5), tip + vec2(h * 0.9, h * 0.5)],
                    Color32::WHITE,
                    Stroke::NONE,
                ));
            }
        }
        EffectKind::Impact(_) => {
            p.rect_filled(r, 0.0, Color32::WHITE);
            p.circle_filled(at(r, 0.5, 0.55), r.height() * 0.3, Color32::BLACK);
        }
        EffectKind::Glitch(_) => {
            for (y, dx) in [(0.3, 6.0), (0.55, -5.0), (0.72, 4.0)] {
                let band = Rect::from_min_size(at(r, 0.0, y), vec2(r.width(), r.height() * 0.08));
                p.rect_filled(
                    band.translate(vec2(dx, 0.0)),
                    0.0,
                    Color32::from_rgba_unmultiplied(255, 40, 120, 120),
                );
                p.rect_filled(
                    band.translate(vec2(-dx * 0.5, 0.0)),
                    0.0,
                    Color32::from_rgba_unmultiplied(40, 200, 255, 90),
                );
            }
        }
        EffectKind::Letterbox(_) => {
            let bar = r.height() * 0.2;
            p.rect_filled(
                Rect::from_min_size(r.min, vec2(r.width(), bar)),
                0.0,
                Color32::BLACK,
            );
            p.rect_filled(
                Rect::from_min_max(r.max - vec2(r.width(), bar), r.max),
                0.0,
                Color32::BLACK,
            );
        }
        EffectKind::Stabilise(_) => {
            let middle = r.center();
            let stroke = Stroke::new(1.3, Color32::WHITE);
            p.circle_stroke(middle, r.height() * 0.22, stroke);
            p.line_segment(
                [
                    middle - vec2(r.height() * 0.35, 0.0),
                    middle + vec2(r.height() * 0.35, 0.0),
                ],
                stroke,
            );
            p.line_segment(
                [
                    middle - vec2(0.0, r.height() * 0.35),
                    middle + vec2(0.0, r.height() * 0.35),
                ],
                stroke,
            );
        }
    }
}

/// A sound crossfade: the level of the sound going out and of the one
/// coming in across the picture, drawn by its own shape.
fn crossfade(p: &Painter, r: Rect, kind: TransitionKind) {
    p.rect_filled(r, 0.0, Color32::from_rgb(38, 40, 44));
    let inner = r.shrink2(vec2(4.0, 5.0));
    let line = |which: usize| -> Vec<Pos2> {
        (0..=32)
            .map(|i| {
                let x = i as f32 / 32.0;
                let (out, inn) = kind.levels(f64::from(x));
                let level = if which == 0 { out } else { inn } as f32;
                pos2(
                    inner.left() + x * inner.width(),
                    inner.bottom() - level * inner.height(),
                )
            })
            .collect()
    };
    p.add(egui::Shape::line(
        line(0),
        Stroke::new(1.6, Color32::from_rgb(110, 190, 170)),
    ));
    p.add(egui::Shape::line(
        line(1),
        Stroke::new(1.6, Color32::from_rgb(240, 196, 92)),
    ));
}

/// A box drawn soft, as blurred.
fn soft_box(p: &Painter, b: Rect) {
    for i in 0..4 {
        p.rect_filled(
            b.expand(i as f32 * 1.5),
            3.0,
            Color32::from_gray(160).gamma_multiply(0.25),
        );
    }
    p.rect_filled(b, 3.0, Color32::from_gray(150));
}

fn arrow(p: &Painter, from: Pos2, to: Pos2) {
    let stroke = Stroke::new(1.6, Color32::WHITE);
    p.line_segment([from, to], stroke);
    let back = (from - to).normalized() * 6.0;
    let side = vec2(-back.y, back.x) * 0.6;
    p.line_segment([to, to + back + side], stroke);
    p.line_segment([to, to + back - side], stroke);
}

fn transition(p: &Painter, r: Rect, kind: TransitionKind) {
    let half = |left: bool| match left {
        true => Rect::from_min_max(r.min, at(r, 0.5, 1.0)),
        false => Rect::from_min_max(at(r, 0.5, 0.0), r.max),
    };
    match kind {
        TransitionKind::Crossfade
        | TransitionKind::CrossfadeStraight
        | TransitionKind::CrossfadeSmooth
        | TransitionKind::DipToSilence
        | TransitionKind::TapeStop
        | TransitionKind::Muffle => crossfade(p, r, kind),
        TransitionKind::Dissolve => {
            scene(p, r, SKY, GROUND);
            // The second shot over it, stronger to the right.
            let steps = 12;
            for i in 0..steps {
                let x0 = i as f32 / steps as f32;
                let strip = Rect::from_min_max(at(r, x0, 0.0), at(r, x0 + 1.0 / steps as f32, 1.0));
                let alpha = (x0 * 255.0) as u8;
                p.rect_filled(
                    strip,
                    0.0,
                    Color32::from_rgba_unmultiplied(150, 110, 70, alpha / 2),
                );
            }
        }
        TransitionKind::DipToBlack => {
            scene(p, half(true), SKY, GROUND);
            scene(p, half(false), SKY_B, GROUND_B);
            let middle = Rect::from_min_max(at(r, 0.35, 0.0), at(r, 0.65, 1.0));
            p.rect_filled(middle, 0.0, Color32::BLACK);
        }
        TransitionKind::Wipe => {
            scene(p, half(true), SKY_B, GROUND_B);
            scene(p, half(false), SKY, GROUND);
            p.line_segment(
                [at(r, 0.5, 0.0), at(r, 0.5, 1.0)],
                Stroke::new(1.5, Color32::WHITE),
            );
        }
        TransitionKind::Push => {
            scene(p, half(true), SKY, GROUND);
            scene(p, half(false), SKY_B, GROUND_B);
            arrow(p, at(r, 0.85, 0.5), at(r, 0.25, 0.5));
        }
        TransitionKind::Zoom => {
            scene(p, r, SKY, GROUND);
            let inner = Rect::from_center_size(r.center(), r.size() * 0.5);
            scene(p, inner, SKY_B, GROUND_B);
        }
        TransitionKind::Slide => {
            scene(p, r, SKY, GROUND);
            scene(p, half(false), SKY_B, GROUND_B);
            arrow(p, at(r, 0.9, 0.5), at(r, 0.6, 0.5));
        }
        TransitionKind::Spin => {
            scene(p, r, SKY, GROUND);
            let middle = r.center();
            let side = r.height() * 0.3;
            let corners: Vec<Pos2> = (0..4)
                .map(|i| {
                    let a = 0.5 + i as f32 * std::f32::consts::FRAC_PI_2;
                    middle + vec2(a.cos(), a.sin()) * side
                })
                .collect();
            p.add(egui::Shape::convex_polygon(
                corners,
                GROUND_B,
                Stroke::new(1.0, Color32::WHITE),
            ));
        }
        TransitionKind::WhipPan => {
            scene(p, half(true), SKY, GROUND);
            scene(p, half(false), SKY_B, GROUND_B);
            for i in 0..5 {
                let y = 0.2 + 0.15 * i as f32;
                p.line_segment(
                    [at(r, 0.15, y), at(r, 0.85, y)],
                    Stroke::new(1.0, Color32::from_white_alpha(110)),
                );
            }
        }
        TransitionKind::LumaFade => {
            scene(p, r, SKY_B, GROUND_B);
            p.circle_filled(
                at(r, 0.7, 0.36),
                r.height() * 0.22,
                Color32::from_rgb(255, 236, 190),
            );
        }
        TransitionKind::DipToWhite => {
            scene(p, half(true), SKY, GROUND);
            scene(p, half(false), SKY_B, GROUND_B);
            let middle = Rect::from_min_max(at(r, 0.35, 0.0), at(r, 0.65, 1.0));
            p.rect_filled(middle, 0.0, Color32::WHITE);
        }
        TransitionKind::BlurDissolve => {
            scene(p, r, SKY, GROUND);
            for i in 0..4 {
                let soft = Rect::from_center_size(at(r, 0.65, 0.5), r.size() * (0.4 + 0.1 * i as f32));
                p.rect_filled(soft, 6.0, Color32::from_rgba_unmultiplied(150, 110, 70, 40));
            }
        }
        TransitionKind::Iris
        | TransitionKind::ClockWipe
        | TransitionKind::Blinds
        | TransitionKind::BarnDoors
        | TransitionKind::Star
        | TransitionKind::Heart
        | TransitionKind::Diamond => shape_wipe(p, r, kind),
        TransitionKind::Ink => {
            scene(p, r, SKY, GROUND);
            for (dx, dy, s) in [
                (0.0, 0.0, 0.25),
                (0.12, -0.08, 0.15),
                (-0.13, 0.07, 0.14),
                (0.05, 0.14, 0.1),
            ] {
                p.circle_filled(at(r, 0.5 + dx, 0.5 + dy), r.height() * s, GROUND_B);
            }
        }
        TransitionKind::ZoomBlur | TransitionKind::SpinZoom => {
            scene(p, r, SKY, GROUND);
            let middle = r.center();
            for i in 0..12 {
                let a = i as f32 / 12.0 * std::f32::consts::TAU;
                let way = vec2(a.cos(), a.sin());
                p.line_segment(
                    [middle + way * r.height() * 0.2, middle + way * r.width()],
                    Stroke::new(1.0, Color32::from_white_alpha(100)),
                );
            }
            if kind == TransitionKind::SpinZoom {
                p.circle_stroke(middle, r.height() * 0.18, Stroke::new(1.5, Color32::WHITE));
            }
        }
        TransitionKind::PixelateThrough => {
            for i in 0..6 {
                for j in 0..4 {
                    let cell = Rect::from_min_size(
                        at(r, i as f32 / 6.0, j as f32 / 4.0),
                        vec2(r.width() / 6.0, r.height() / 4.0),
                    );
                    let colour = if (i + j) % 3 == 0 {
                        GROUND_B
                    } else if j < 2 {
                        SKY
                    } else {
                        GROUND
                    };
                    p.rect_filled(cell, 0.0, colour);
                }
            }
        }
        TransitionKind::FilmBurn => {
            scene(p, half(true), SKY, GROUND);
            p.rect_filled(half(false), 0.0, Color32::from_rgb(255, 150, 50));
            p.circle_filled(
                at(r, 0.62, 0.5),
                r.height() * 0.3,
                Color32::from_rgb(255, 240, 200),
            );
        }
        TransitionKind::LightLeak => {
            scene(p, r, SKY_B, GROUND_B);
            p.circle_filled(
                at(r, 0.15, 0.2),
                r.height() * 0.45,
                Color32::from_rgba_unmultiplied(255, 140, 50, 130),
            );
        }
        TransitionKind::CubeSpin => {
            p.rect_filled(r, 0.0, Color32::from_rgb(20, 20, 24));
            let face = |pts: Vec<Pos2>, c: Color32| p.add(egui::Shape::convex_polygon(pts, c, Stroke::NONE));
            face(
                vec![
                    at(r, 0.1, 0.25),
                    at(r, 0.45, 0.1),
                    at(r, 0.45, 0.9),
                    at(r, 0.1, 0.75),
                ],
                GROUND,
            );
            face(
                vec![
                    at(r, 0.45, 0.1),
                    at(r, 0.9, 0.25),
                    at(r, 0.9, 0.75),
                    at(r, 0.45, 0.9),
                ],
                GROUND_B,
            );
        }
        TransitionKind::Flip | TransitionKind::PageTurn => {
            scene(p, r, SKY_B, GROUND_B);
            let pts = if kind == TransitionKind::Flip {
                vec![
                    at(r, 0.35, 0.05),
                    at(r, 0.65, 0.18),
                    at(r, 0.65, 0.82),
                    at(r, 0.35, 0.95),
                ]
            } else {
                vec![
                    at(r, 0.0, 0.0),
                    at(r, 0.55, 0.12),
                    at(r, 0.55, 0.88),
                    at(r, 0.0, 1.0),
                ]
            };
            p.add(egui::Shape::convex_polygon(
                pts,
                GROUND,
                Stroke::new(1.0, Color32::WHITE),
            ));
        }
        TransitionKind::Stretch => {
            scene(p, r, SKY_B, GROUND_B);
            p.rect_filled(
                Rect::from_min_max(at(r, 0.0, 0.35), at(r, 1.0, 0.65)),
                0.0,
                Color32::from_rgba_unmultiplied(150, 110, 70, 160),
            );
            arrow(p, at(r, 0.5, 0.5), at(r, 0.1, 0.5));
            arrow(p, at(r, 0.5, 0.5), at(r, 0.9, 0.5));
        }
        TransitionKind::Glitch => {
            scene(p, half(true), SKY, GROUND);
            scene(p, half(false), SKY_B, GROUND_B);
            for (y, dx) in [(0.25, 6.0), (0.6, -5.0)] {
                let band = Rect::from_min_size(at(r, 0.2, y), vec2(r.width() * 0.6, r.height() * 0.1));
                p.rect_filled(
                    band.translate(vec2(dx, 0.0)),
                    0.0,
                    Color32::from_rgba_unmultiplied(255, 40, 120, 130),
                );
            }
        }
    }
}

/// From `a` to `b`, `t` (0-1) of the way.
fn lerp_colour(a: (u8, u8, u8), b: (u8, u8, u8), t: f32) -> Color32 {
    let mix = |x: u8, y: u8| (f32::from(x) + (f32::from(y) - f32::from(x)) * t.clamp(0.0, 1.0)).round() as u8;
    Color32::from_rgb(mix(a.0, b.0), mix(a.1, b.1), mix(a.2, b.2))
}

/// The next shot seen through a shape on the last.
fn shape_wipe(p: &Painter, r: Rect, kind: TransitionKind) {
    use std::f32::consts::{FRAC_PI_2, PI};
    scene(p, r, SKY, GROUND);
    let c = r.center();
    let h = r.height();
    let fill = GROUND_B;
    let solid = |points: Vec<Pos2>| {
        p.add(egui::Shape::convex_polygon(points, fill, Stroke::NONE));
    };
    match kind {
        TransitionKind::Iris => {
            p.circle_filled(c, h * 0.32, fill);
        }
        TransitionKind::ClockWipe => {
            // A third and a bit swept round from the top.
            let edge: Vec<Pos2> = (0..=20)
                .map(|i| {
                    let a = -FRAC_PI_2 + i as f32 / 20.0 * PI * 0.7;
                    c + vec2(a.cos(), a.sin()) * h
                })
                .collect();
            for pair in edge.windows(2) {
                solid(vec![c, pair[0], pair[1]]);
            }
        }
        TransitionKind::Blinds => {
            for i in 0..5 {
                let top = i as f32 / 5.0;
                p.rect_filled(
                    Rect::from_min_max(at(r, 0.0, top), at(r, 1.0, top + 0.12)),
                    0.0,
                    fill,
                );
            }
        }
        TransitionKind::BarnDoors => {
            p.rect_filled(Rect::from_min_max(at(r, 0.3, 0.0), at(r, 0.7, 1.0)), 0.0, fill);
        }
        TransitionKind::Star => {
            let points: Vec<Pos2> = (0..10)
                .map(|i| {
                    let a = -FRAC_PI_2 + i as f32 * PI / 5.0;
                    let reach = if i % 2 == 0 { 0.38 } else { 0.16 };
                    c + vec2(a.cos(), a.sin()) * h * reach
                })
                .collect();
            // Five points round a middle, each convex.
            for i in 0..5 {
                solid(vec![points[(2 * i + 9) % 10], points[2 * i], points[2 * i + 1]]);
            }
            solid((0..5).map(|i| points[2 * i + 1]).collect());
        }
        TransitionKind::Heart => {
            let s = h * 0.13;
            p.circle_filled(c + vec2(-s, -s * 0.6), s * 1.05, fill);
            p.circle_filled(c + vec2(s, -s * 0.6), s * 1.05, fill);
            solid(vec![
                c + vec2(-s * 1.95, -s * 0.3),
                c + vec2(s * 1.95, -s * 0.3),
                c + vec2(0.0, s * 2.2),
            ]);
        }
        _ => solid(vec![
            c + vec2(0.0, -h * 0.35),
            c + vec2(h * 0.35, 0.0),
            c + vec2(0.0, h * 0.35),
            c + vec2(-h * 0.35, 0.0),
        ]),
    }
}

fn title(p: &Painter, r: Rect, style: TitleStyle) {
    let bar = |b: Rect| p.rect_filled(b, 1.0, Color32::WHITE);
    match style {
        TitleStyle::LowerThird => {
            scene(p, r, SKY, GROUND);
            let band = Rect::from_min_max(at(r, 0.06, 0.62), at(r, 0.6, 0.9));
            p.rect_filled(band, 2.0, Color32::from_black_alpha(150));
            bar(Rect::from_min_max(at(r, 0.1, 0.67), at(r, 0.45, 0.75)));
            bar(Rect::from_min_max(at(r, 0.1, 0.79), at(r, 0.35, 0.84)));
        }
        TitleStyle::LowerBar | TitleStyle::LowerLine | TitleStyle::LowerRight => {
            scene(p, r, SKY, GROUND);
            let orange = Color32::from_rgb(255, 170, 0);
            let (from, to) = if style == TitleStyle::LowerRight {
                (0.4, 0.94)
            } else {
                (0.06, 0.6)
            };
            if style != TitleStyle::LowerLine {
                p.rect_filled(
                    Rect::from_min_max(at(r, from, 0.62), at(r, to, 0.9)),
                    2.0,
                    Color32::from_black_alpha(150),
                );
            }
            if style == TitleStyle::LowerBar {
                p.rect_filled(
                    Rect::from_min_max(at(r, 0.03, 0.62), at(r, 0.06, 0.9)),
                    0.0,
                    orange,
                );
            }
            bar(Rect::from_min_max(
                at(r, from + 0.04, 0.67),
                at(r, from + 0.39, 0.75),
            ));
            if style == TitleStyle::LowerLine {
                p.rect_filled(
                    Rect::from_min_max(at(r, from + 0.04, 0.77), at(r, from + 0.39, 0.79)),
                    0.0,
                    orange,
                );
            }
            bar(Rect::from_min_max(
                at(r, from + 0.04, 0.81),
                at(r, from + 0.29, 0.86),
            ));
        }
        TitleStyle::Banner => {
            scene(p, r, SKY, GROUND);
            p.rect_filled(
                Rect::from_min_max(at(r, 0.0, 0.72), at(r, 1.0, 0.95)),
                0.0,
                Color32::from_black_alpha(180),
            );
            p.rect_filled(
                Rect::from_min_max(at(r, 0.0, 0.69), at(r, 1.0, 0.72)),
                0.0,
                Color32::from_rgb(255, 170, 0),
            );
            bar(Rect::from_min_max(at(r, 0.04, 0.76), at(r, 0.7, 0.84)));
        }
        TitleStyle::Centred => {
            scene(p, r, SKY, GROUND);
            bar(Rect::from_center_size(
                r.center(),
                vec2(r.width() * 0.6, r.height() * 0.16),
            ));
        }
        TitleStyle::EndCard => {
            p.rect_filled(r, 4.0, Color32::from_rgb(16, 16, 18));
            bar(Rect::from_center_size(
                r.center(),
                vec2(r.width() * 0.5, r.height() * 0.12),
            ));
        }
    }
}

/// A game behind, and a facecam in a corner in the frame's look.
fn webcam(p: &Painter, r: Rect, frame: super::Frame) {
    use super::Frame;
    scene(p, r, Color32::from_rgb(40, 52, 88), Color32::from_rgb(52, 92, 60));
    let cam = Rect::from_min_max(at(r, 0.52, 0.42), at(r, 0.92, 0.88));
    let cam = match frame {
        Frame::Round => Rect::from_center_size(cam.center(), vec2(cam.height(), cam.height())),
        _ => cam,
    };
    let round = match frame {
        Frame::Round => cam.height() / 2.0,
        Frame::Thick => 1.0,
        _ => cam.height() * 0.18,
    };
    let [red, green, blue] = frame.colour();
    let colour = Color32::from_rgb(red, green, blue);
    match frame {
        Frame::Neon => {
            for grow in [5.0, 3.5, 2.0] {
                p.rect_filled(cam.expand(grow), round + grow, colour.gamma_multiply(0.18));
            }
        }
        Frame::Floating => {
            p.rect_filled(
                cam.translate(vec2(0.0, 5.0)).expand(1.5),
                round,
                Color32::from_black_alpha(120),
            );
        }
        _ => {
            p.rect_filled(
                cam.translate(vec2(2.5, 2.5)),
                round,
                Color32::from_black_alpha(120),
            );
        }
    }
    p.rect_filled(cam, round, Color32::from_rgb(196, 168, 150));
    // A head and shoulders.
    p.circle_filled(
        cam.center() - vec2(0.0, cam.height() * 0.1),
        cam.height() * 0.2,
        Color32::from_rgb(120, 90, 74),
    );
    let width = match frame {
        Frame::Floating => 0.0,
        Frame::Thick => 3.0,
        _ => 1.5,
    };
    if width > 0.0 {
        p.rect_stroke(cam, round, Stroke::new(width, colour), egui::StrokeKind::Outside);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_item_has_a_picture() {
        let ctx = egui::Context::default();
        let items: Vec<Item> = EffectKind::ALL
            .into_iter()
            .map(Item::Effect)
            .chain(TransitionKind::every().map(Item::Transition))
            .chain(TitleStyle::ALL.into_iter().map(Item::Title))
            .chain(crate::effects_drawer::Frame::ALL.into_iter().map(Item::Frame))
            .collect();
        let output = ctx.run_ui(egui::RawInput::default(), |ui| {
            for (i, item) in items.iter().enumerate() {
                let r = Rect::from_min_size(pos2(0.0, i as f32 * 40.0), vec2(60.0, 36.0));
                draw(ui.painter(), r, *item);
            }
        });
        let shapes = output.shapes.len();
        // Nothing draws this frame.
        output.drop_without_applying_deltas();
        assert!(shapes >= items.len() * 3, "a scene and a frame each");
    }
}
