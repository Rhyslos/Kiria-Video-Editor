//! The top bar, identical on every page: project name on the left, page
//! tabs centred over the viewport, then search, the resource readout and
//! settings on the right.

use crate::fonts;
use crate::layout::{Page, viewport_centre_x};
use crate::theme::Theme;
use egui::{Align, Align2, CornerRadius, FontId, Layout, Rect, RichText, Sense, Stroke, Ui, pos2, vec2};

/// What the top bar shows.
#[derive(Debug, Clone)]
pub struct TopBar<'a> {
    pub project_name: &'a str,
    /// A quiet line under the name, such as "Main sequence · 1080p 60 · saved 8 s ago".
    pub subtitle: &'a str,
    pub page: Page,
    /// The resource readout, for example "CPU 12%  GPU –  RAM 1.4 GB".
    pub usage: &'a str,
    /// The shortcuts of Search and Settings as they are now ("Ctrl+K"),
    /// from the shortcut table; empty when they have none.
    pub search_keys: &'a str,
    pub settings_keys: &'a str,
}

/// What was clicked this frame.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TopBarClicks {
    pub page: Option<Page>,
    pub search: bool,
    pub usage: bool,
    pub settings: bool,
}

const TAB_HEIGHT: f32 = 30.0;
const TAB_PADDING: f32 = 16.0;

impl TopBar<'_> {
    /// Draws the bar into `ui`, which should be a top panel of the
    /// layout's `top_bar_height`. Dense: the name and subtitle on one line,
    /// the tabs as words with a line under the open one.
    pub fn show(&self, ui: &mut Ui, theme: &Theme) -> TopBarClicks {
        let mut clicks = TopBarClicks::default();
        let full = ui.max_rect();
        let window_width = ui.ctx().content_rect().width();
        let sizes = crate::layout::metrics(ui.ctx());

        // Left: logo mark, name and subtitle.
        let left = Rect::from_min_size(full.min, vec2(full.width() / 3.0, sizes.top_bar_height));
        let inset = if sizes.dense { 10.0 } else { 16.0 };
        ui.scope_builder(
            egui::UiBuilder::new().max_rect(left.shrink2(vec2(inset, 0.0))),
            |ui| {
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    logo_mark(ui, theme);
                    ui.add_space(6.0);
                    let name = RichText::new(self.project_name)
                        .family(fonts::semibold())
                        .size(if sizes.dense { 12.0 } else { 13.0 });
                    if sizes.dense {
                        ui.label(name);
                        ui.add_space(4.0);
                        ui.label(RichText::new(self.subtitle).size(11.0).color(theme.muted));
                    } else {
                        ui.vertical(|ui| {
                            ui.add_space(7.0);
                            ui.label(name);
                            ui.label(RichText::new(self.subtitle).size(11.0).color(theme.muted));
                        });
                    }
                });
            },
        );

        // Centre: tabs centred on the viewport, not the window.
        let font = FontId::proportional(12.5);
        // Dense with a theme's marks: a dot of each page's colour before its name.
        let dots = match (sizes.dense, theme.marks) {
            (true, Some(marks)) => Some(marks),
            _ => None,
        };
        let dot_room = if dots.is_some() { DOT_ROOM } else { 0.0 };
        let widths: Vec<f32> = Page::ALL
            .iter()
            .map(|p| {
                ui.painter()
                    .layout_no_wrap(p.label().to_owned(), font.clone(), theme.text)
                    .size()
                    .x
                    + 2.0 * TAB_PADDING
                    + dot_room
            })
            .collect();
        let group_width = widths.iter().sum::<f32>() + 2.0 * (Page::ALL.len() as f32 - 1.0) + 6.0;
        let centre = pos2(
            full.min.x + viewport_centre_x(window_width, &sizes),
            full.center().y,
        );
        let group = match sizes.dense {
            true => Rect::from_center_size(centre, vec2(group_width, full.height())),
            false => Rect::from_center_size(centre, vec2(group_width, TAB_HEIGHT + 6.0)),
        };
        if !sizes.dense {
            ui.painter().rect_filled(group, 8.0, theme.raised);
        }
        let mut x = group.min.x + 3.0;
        for (page, width) in Page::ALL.into_iter().zip(widths) {
            let rect = match sizes.dense {
                true => Rect::from_min_size(pos2(x, group.min.y), vec2(width, group.height())),
                false => Rect::from_min_size(pos2(x, group.min.y + 3.0), vec2(width, TAB_HEIGHT)),
            };
            let response = ui.interact(rect, ui.scope_id().with(("tab", page)), Sense::click());
            let selected = page == self.page;
            if sizes.dense {
                if response.hovered() {
                    ui.painter().rect_filled(rect, 0.0, theme.raised);
                }
                let mark = dots.map_or(theme.accent, |m| page_mark(page, &m));
                if selected {
                    let under = Rect::from_min_max(pos2(rect.left(), rect.bottom() - 2.0), rect.max);
                    ui.painter().rect_filled(under, 0.0, mark);
                }
                if dots.is_some() {
                    let text_width = rect.width() - 2.0 * TAB_PADDING - dot_room;
                    let centre = pos2(
                        rect.center().x - text_width / 2.0 - dot_room / 2.0 + 1.0,
                        rect.center().y,
                    );
                    let dot = if selected { mark } else { mark.gamma_multiply(0.85) };
                    ui.painter().circle_filled(centre, 3.0, dot);
                }
            } else if selected || response.hovered() {
                ui.painter()
                    .rect_filled(rect, CornerRadius::same(6), theme.active);
            }
            let colour = if selected {
                theme.text
            } else {
                theme.text_secondary
            };
            let family = if selected {
                fonts::semibold()
            } else {
                egui::FontFamily::Proportional
            };
            ui.painter().text(
                rect.center() + vec2(dot_room / 2.0, 0.0),
                Align2::CENTER_CENTER,
                page.label(),
                FontId::new(12.5, family),
                colour,
            );
            if response.clicked() {
                clicks.page = Some(page);
            }
            x += width + 2.0;
        }

        // Right: search, readout, settings.
        let right = Rect::from_min_max(pos2(full.max.x - full.width() / 3.0, full.min.y), full.max);
        ui.scope_builder(
            egui::UiBuilder::new().max_rect(right.shrink2(vec2(12.0, 0.0))),
            |ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if settings_button(ui, theme, self.settings_keys).clicked() {
                        clicks.settings = true;
                    }
                    ui.add_space(6.0);
                    let readout = ui
                        .add(
                            egui::Button::new(
                                RichText::new(self.usage)
                                    .font(fonts::mono(11.0))
                                    .color(theme.muted),
                            )
                            .frame(false),
                        )
                        .on_hover_text("Resource use. Click to open the resource settings.");
                    if readout.clicked() {
                        clicks.usage = true;
                    }
                    ui.add_space(6.0);
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new(with_keys("Search", self.search_keys))
                                    .color(theme.text_secondary),
                            )
                            .stroke(Stroke::new(1.0, theme.line_strong)),
                        )
                        .clicked()
                    {
                        clicks.search = true;
                    }
                });
            },
        );

        ui.painter()
            .hline(full.x_range(), full.max.y - 0.5, Stroke::new(1.0, theme.line));
        clicks
    }
}

/// The app's small logo mark (the app icon), the same everywhere it appears.
pub fn logo_mark(ui: &mut Ui, theme: &Theme) {
    let (mark, _) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::hover());
    match crate::icon::texture(ui.ctx()) {
        Some(texture) => {
            let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            ui.painter().image(texture.id(), mark, uv, egui::Color32::WHITE);
        }
        // Only if the built-in picture can't be read.
        None => {
            ui.painter().rect_filled(mark, 6.0, theme.accent);
        }
    }
}

/// The top bar of windows without pages (the launcher): logo and app name
/// centred, settings on the right. Same height, colours and line as [`TopBar`].
#[derive(Debug, Clone)]
pub struct TitleBar<'a> {
    pub title: &'a str,
    /// The shortcut of Settings as it is now, from the shortcut table.
    pub settings_keys: &'a str,
}

impl TitleBar<'_> {
    /// Draws the bar into a top panel of the layout's `top_bar_height`.
    /// Returns true when settings was clicked.
    pub fn show(&self, ui: &mut Ui, theme: &Theme) -> bool {
        let full = ui.max_rect();
        let title_width = ui
            .painter()
            .layout_no_wrap(
                self.title.to_owned(),
                FontId::new(14.0, fonts::semibold()),
                theme.text,
            )
            .size()
            .x;
        let group = Rect::from_center_size(full.center(), vec2(22.0 + 8.0 + title_width, 22.0));
        ui.scope_builder(egui::UiBuilder::new().max_rect(group), |ui| {
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                logo_mark(ui, theme);
                ui.label(RichText::new(self.title).family(fonts::semibold()).size(14.0));
            });
        });

        let mut settings = false;
        let right = Rect::from_min_max(pos2(full.max.x - full.width() / 3.0, full.min.y), full.max);
        ui.scope_builder(
            egui::UiBuilder::new().max_rect(right.shrink2(vec2(12.0, 0.0))),
            |ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    settings = settings_button(ui, theme, self.settings_keys).clicked();
                });
            },
        );
        ui.painter()
            .hline(full.x_range(), full.max.y - 0.5, Stroke::new(1.0, theme.line));
        settings
    }
}

/// The Settings button: a drawn gear, in the same strokes and hover as the
/// app's other drawn buttons (the transport's), not a character of a font.
fn settings_button(ui: &mut Ui, theme: &Theme, keys: &str) -> egui::Response {
    let tip = if keys.is_empty() {
        "Settings".to_owned()
    } else {
        format!("Settings ({keys})")
    };
    let (rect, response) = ui.allocate_exact_size(vec2(26.0, 26.0), Sense::click());
    let response = response.on_hover_text(tip);
    if response.hovered() {
        ui.painter().rect_filled(rect, 13.0, theme.line);
    }
    let colour = if response.hovered() {
        theme.text
    } else {
        theme.muted
    };
    paint_gear(ui.painter(), rect.center(), 7.5, colour);
    response
}

/// A gear of eight teeth around `centre`, `radius` to the teeth's tips, in
/// strokes: its outline and the hole in its middle.
pub fn paint_gear(painter: &egui::Painter, centre: egui::Pos2, radius: f32, colour: egui::Color32) {
    let stroke = Stroke::new(1.5, colour);
    painter.add(egui::Shape::closed_line(gear_outline(centre, radius), stroke));
    painter.circle_stroke(centre, radius * 0.32, stroke);
}

/// The outline of a gear of eight teeth reaching out to `radius`: four
/// corners a tooth, going round.
fn gear_outline(centre: egui::Pos2, radius: f32) -> Vec<egui::Pos2> {
    const TEETH: usize = 8;
    let (tip, root) = (radius, radius * 0.74);
    let step = std::f32::consts::TAU / TEETH as f32;
    let at = |r: f32, a: f32| centre + vec2(a.cos(), a.sin()) * r;
    let mut outline = Vec::with_capacity(TEETH * 4);
    for i in 0..TEETH {
        let a = i as f32 * step;
        // A tooth narrows a little towards its tip.
        outline.push(at(root, a - step * 0.36));
        outline.push(at(tip, a - step * 0.2));
        outline.push(at(tip, a + step * 0.2));
        outline.push(at(root, a + step * 0.36));
    }
    outline
}

/// A button's or field's words with the keys for it after a gap, the way
/// the search button shows them: "Search   Ctrl+K". Just the words when
/// there are no keys.
pub fn with_keys(words: &str, keys: &str) -> String {
    if keys.is_empty() {
        words.to_owned()
    } else {
        format!("{words}   {keys}")
    }
}

/// Room before a page's name for its dot, in Dense with a theme's marks.
const DOT_ROOM: f32 = 10.0;

/// A page's colour among a theme's marks: Library green, Edit red, Color
/// amber, Audio blue, Export violet.
fn page_mark(page: Page, marks: &crate::theme::Marks) -> egui::Color32 {
    match page {
        Page::Library => marks.green,
        Page::Edit => marks.red,
        Page::Color => marks.amber,
        Page::Audio => marks.blue,
        Page::Export => marks.violet,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gear_has_eight_teeth_inside_its_radius() {
        let centre = pos2(10.0, 20.0);
        let outline = gear_outline(centre, 8.0);
        assert_eq!(outline.len(), 32);
        let tips = outline
            .iter()
            .filter(|p| ((**p - centre).length() - 8.0).abs() < 1e-3)
            .count();
        assert_eq!(tips, 16, "two corners at the tip of every tooth");
        assert!(outline.iter().all(|p| (*p - centre).length() <= 8.0 + 1e-3));
    }
}
