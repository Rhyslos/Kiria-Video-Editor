//! Sizes and positions shared by every page, so nothing jumps when switching.

use serde::{Deserialize, Serialize};

/// Height of the top bar.
pub const TOP_BAR_HEIGHT: f32 = 48.0;
/// Width of the right-hand panel (inspector, details, settings of the current tool).
pub const RIGHT_PANEL_WIDTH: f32 = 292.0;
/// Width of the left-hand panel: the launcher's folder tree, the Library page's labels and filters.
pub const LEFT_PANEL_WIDTH: f32 = 240.0;
/// Width of the drawer that slides out from the left edge (media, effects).
pub const DRAWER_WIDTH: f32 = 264.0;
/// Width of the tab on the left edge that opens the drawer.
pub const EDGE_TAB_WIDTH: f32 = 22.0;
/// Height of the drawer's edge tab, at most (shorter where there is less room).
pub const EDGE_TAB_HEIGHT: f32 = 140.0;
/// Width of the master column next to the timeline.
pub const MASTER_WIDTH: f32 = 80.0;
/// The Audio page's tools beside the viewer.
pub const TOOLS_WIDTH: f32 = 610.0;
/// The gap between a page's panels and what is between them.
pub const PANEL_GAP: f32 = 12.0;

/// How tightly the interface is laid out: a setting, the same in every
/// program. Standard is the interface as it has always been; Dense packs
/// more in: slimmer bars, panels docked edge to edge with a hairline
/// between them, square corners and smaller type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Density {
    #[default]
    Standard,
    Dense,
}

impl Density {
    pub const ALL: [Density; 2] = [Density::Standard, Density::Dense];

    pub fn label(self) -> &'static str {
        match self {
            Density::Standard => "Standard",
            Density::Dense => "Dense",
        }
    }

    pub fn metrics(self) -> Metrics {
        match self {
            Density::Standard => Metrics::STANDARD,
            Density::Dense => Metrics::DENSE,
        }
    }
}

/// The sizes of one [`Density`]. Every page lays itself out from these
/// (`metrics(ctx)`), never from numbers of its own.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Metrics {
    pub dense: bool,
    pub top_bar_height: f32,
    pub right_panel_width: f32,
    pub left_panel_width: f32,
    /// Between a page's panels: a hairline of the background when dense.
    pub panel_gap: f32,
    /// The corners of panels.
    pub panel_radius: u8,
    /// The corners of buttons and fields.
    pub widget_radius: u8,
    /// Text sizes as a share of the toolkit's own.
    pub text_scale: f32,
}

impl Metrics {
    pub const STANDARD: Metrics = Metrics {
        dense: false,
        top_bar_height: TOP_BAR_HEIGHT,
        right_panel_width: RIGHT_PANEL_WIDTH,
        left_panel_width: LEFT_PANEL_WIDTH,
        panel_gap: PANEL_GAP,
        panel_radius: 6,
        widget_radius: 6,
        text_scale: 1.0,
    };

    pub const DENSE: Metrics = Metrics {
        dense: true,
        top_bar_height: 34.0,
        right_panel_width: 272.0,
        left_panel_width: 224.0,
        panel_gap: 1.0,
        panel_radius: 0,
        widget_radius: 3,
        text_scale: 0.92,
    };
}

/// The sizes in use, as [`set_density`] last set them.
pub fn metrics(ctx: &egui::Context) -> Metrics {
    ctx.data(|d| d.get_temp::<Density>(density_id()))
        .unwrap_or_default()
        .metrics()
}

/// Lays the interface out at `density` from the next frame on: its sizes,
/// and the spacing, corners and text size of every widget.
pub fn set_density(ctx: &egui::Context, density: Density) {
    ctx.data_mut(|d| d.insert_temp(density_id(), density));
    let m = density.metrics();
    ctx.all_styles_mut(|style| {
        let usual = egui::style::Spacing::default();
        let spacing = &mut style.spacing;
        if m.dense {
            spacing.item_spacing = egui::vec2(6.0, 3.0);
            spacing.button_padding = egui::vec2(5.0, 1.0);
            spacing.interact_size.y = 18.0;
        } else {
            spacing.item_spacing = usual.item_spacing;
            spacing.button_padding = usual.button_padding;
            spacing.interact_size.y = usual.interact_size.y;
        }
        let sizes = egui::Style::default().text_styles;
        for (text, font) in style.text_styles.iter_mut() {
            if let Some(usual) = sizes.get(text) {
                font.size = usual.size * m.text_scale;
            }
        }
        let corners = egui::CornerRadius::same(m.widget_radius);
        let w = &mut style.visuals.widgets;
        for state in [&mut w.inactive, &mut w.hovered, &mut w.active, &mut w.open] {
            state.corner_radius = corners;
        }
    });
}

fn density_id() -> egui::Id {
    egui::Id::unique("ui_kit::layout::density")
}

/// Where a window floating over a page may be: below the top bar, a
/// panel gap (a [`PANEL_GAP`] at least) in from every edge, so it never
/// covers the page tabs and always fits on the screen (taller content
/// scrolls inside it).
pub fn window_area(screen: egui::Rect, m: &Metrics) -> egui::Rect {
    let gap = m.panel_gap.max(PANEL_GAP);
    let top = screen.top() + m.top_bar_height + gap;
    let area = egui::Rect::from_min_max(
        egui::pos2(screen.left() + gap, top),
        egui::pos2(screen.right() - gap, screen.bottom() - gap),
    );

    // A screen too small for the gaps gets an area of no size below the bar.
    if area.is_positive() {
        area
    } else {
        egui::Rect::from_min_size(
            egui::pos2(screen.left(), top.min(screen.bottom())),
            egui::Vec2::ZERO,
        )
    }
}

/// A page's side panel (the Library's sidebar and detail, the Export page's
/// presets and summary): the panel colour, rounded, padded, filling `rect`.
pub fn panel(ui: &mut egui::Ui, theme: &crate::Theme, rect: egui::Rect, add: impl FnOnce(&mut egui::Ui)) {
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    let radius = metrics(ui.ctx()).panel_radius;
    egui::Frame::new()
        .fill(theme.panel)
        .corner_radius(radius)
        .inner_margin(egui::Margin::symmetric(12, 10))
        .show(&mut child, |ui| {
            ui.set_min_size(rect.size() - egui::vec2(24.0, 20.0));
            ui.set_max_size(rect.size() - egui::vec2(24.0, 20.0));
            add(ui);
        });
}

/// The x position the page tabs are centred on: the middle of the viewport,
/// which is the window minus the right-hand panel. The play button sits on
/// the same line.
pub fn viewport_centre_x(window_width: f32, m: &Metrics) -> f32 {
    (window_width - m.right_panel_width) / 2.0
}

/// The five pages, in tab order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum Page {
    Library,
    #[default]
    Edit,
    Color,
    Audio,
    Export,
}

impl Page {
    pub const ALL: [Page; 5] = [Page::Library, Page::Edit, Page::Color, Page::Audio, Page::Export];

    pub fn label(self) -> &'static str {
        match self {
            Page::Library => "Library",
            Page::Edit => "Edit",
            Page::Color => "Color",
            Page::Audio => "Audio",
            Page::Export => "Export",
        }
    }
}

/// A folder's path written to fit in about `chars` characters: its own
/// name first (what tells folders apart), then where it is, cut in the
/// middle when long: "Clients — /home/ana/…/Videos/projects".
pub fn path_text(path: &std::path::Path, chars: usize) -> String {
    let Some(name) = path.file_name().map(|n| n.to_string_lossy().into_owned()) else {
        return path.display().to_string();
    };
    let Some(parent) = path
        .parent()
        .map(|p| p.display().to_string())
        .filter(|p| !p.is_empty())
    else {
        return name;
    };
    let head = format!("{name} — ");
    let room = chars.saturating_sub(head.chars().count()).max(12);
    format!("{head}{}", cut_middle(&parent, room))
}

/// `text` in at most `chars` characters, its middle taken out for "…".
pub fn cut_middle(text: &str, chars: usize) -> String {
    let all: Vec<char> = text.chars().collect();
    if all.len() <= chars {
        return text.to_owned();
    }
    let keep = chars.saturating_sub(1);
    let front = keep / 2;
    let back = keep - front;
    let mut out: String = all[..front].iter().collect();
    out.push('…');
    out.extend(&all[all.len() - back..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn floating_windows_fit_below_the_top_bar() {
        for (w, h) in [(1440.0, 900.0), (1280.0, 800.0)] {
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w, h));
            let area = window_area(screen, &Metrics::STANDARD);
            assert_eq!(area.top(), TOP_BAR_HEIGHT + PANEL_GAP);
            assert_eq!(area.bottom(), h - PANEL_GAP);
            assert!(screen.contains_rect(area));
            assert!(
                area.width() >= crate::settings::MAX_SIZE.x,
                "Settings gets its full width"
            );
        }
        let tiny = window_area(
            egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(10.0, 30.0)),
            &Metrics::STANDARD,
        );
        assert_eq!(tiny.size(), egui::Vec2::ZERO);
    }

    #[test]
    fn tabs_sit_over_the_viewport_centre() {
        // The mockups: a 1440 px window puts the tabs at x = 574.
        assert_eq!(viewport_centre_x(1440.0, &Metrics::STANDARD), 574.0);
    }

    #[test]
    fn dense_is_set_for_the_context_and_standard_is_the_default() {
        let ctx = egui::Context::default();
        assert_eq!(metrics(&ctx), Metrics::STANDARD);
        set_density(&ctx, Density::Dense);
        assert_eq!(metrics(&ctx), Metrics::DENSE);
        assert_eq!(ctx.style_of(egui::Theme::Dark).spacing.interact_size.y, 18.0);
        set_density(&ctx, Density::Standard);
        assert_eq!(metrics(&ctx), Metrics::STANDARD);
        assert_eq!(
            ctx.style_of(egui::Theme::Dark).spacing.interact_size.y,
            egui::style::Spacing::default().interact_size.y
        );
        let m = Metrics::DENSE;
        assert!(m.top_bar_height < Metrics::STANDARD.top_bar_height);
        assert!(m.panel_gap < Metrics::STANDARD.panel_gap);
    }

    #[test]
    fn a_path_shows_its_folder_first_and_is_cut_in_the_middle() {
        let p = std::path::Path::new(
            "/tmp/claude-0/-home-claude/3db0b6c6-1d35/scratchpad/usetest/t4/projects/Clients",
        );
        let text = path_text(p, 46);
        assert!(text.starts_with("Clients — /tmp/"), "{text}");
        assert!(text.ends_with("/t4/projects"), "{text}");
        assert!(text.chars().count() <= 46, "{text}");
        assert_eq!(
            path_text(std::path::Path::new("/v/Personal"), 46),
            "Personal — /v"
        );
        assert_eq!(cut_middle("abcdef", 10), "abcdef");
        assert_eq!(cut_middle("abcdefghij", 5), "ab…ij");
    }
}
