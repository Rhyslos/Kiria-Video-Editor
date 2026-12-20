//! Colour themes. Every colour in the interface comes from here.
//!
//! The interface itself stays neutral; colour is kept for content and
//! status. The accent marks the active tool, the page tab and the main
//! button; `selection` marks what is selected and `toggle` what is
//! switched on (the same as the accent in Ash and Carbon, blue in Signal).
//! A theme may also have [`Marks`]: a few more colours, each with a job of
//! its own (each page's tab, each tool, the timecode, the region); without
//! them those places keep the plain colours above.

use egui::{Color32, CornerRadius, Stroke, Visuals};
use serde::{Deserialize, Serialize};

/// The themes people can pick in Settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ThemeName {
    /// Soft graphite greys with a bone accent. The default.
    #[default]
    Ash,
    /// Warm near-black with a copper accent.
    Carbon,
    /// Ash's greys with five accents: red for the active tool and main
    /// buttons, blue for what is selected and switched on, and green,
    /// amber and violet marking pages, tools and the timecode.
    Signal,
}

impl ThemeName {
    pub const ALL: [ThemeName; 3] = [ThemeName::Ash, ThemeName::Carbon, ThemeName::Signal];

    pub fn label(self) -> &'static str {
        match self {
            ThemeName::Ash => "Ash",
            ThemeName::Carbon => "Carbon",
            ThemeName::Signal => "Signal",
        }
    }

    pub fn theme(self) -> Theme {
        match self {
            ThemeName::Ash => Theme::ASH,
            ThemeName::Carbon => Theme::CARBON,
            ThemeName::Signal => Theme::SIGNAL,
        }
    }
}

/// The colour tokens of one theme.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Theme {
    /// Window background behind everything.
    pub bg: Color32,
    /// Panels: top bar, side panels, timeline.
    pub panel: Color32,
    /// Raised surfaces: buttons, tab groups, popups.
    pub raised: Color32,
    /// Behind the video picture.
    pub viewport: Color32,
    pub line: Color32,
    pub line_strong: Color32,
    /// Hovered or selected rows and tabs.
    pub active: Color32,
    pub text: Color32,
    pub text_secondary: Color32,
    pub muted: Color32,
    pub faint: Color32,
    pub accent: Color32,
    /// Text on an accent-filled button.
    pub accent_ink: Color32,
    /// A card: a group of rows lifted a step off the background (the
    /// sections of Settings).
    pub card: Color32,
    /// The rounded edge around a card.
    pub card_edge: Color32,
    /// The thin line between rows inside a card.
    pub divider: Color32,
    /// What is selected: a clip's outline, a chosen keyframe's box.
    pub selection: Color32,
    /// What is switched on: snapping, a track's lit buttons.
    pub toggle: Color32,
    /// More colours with jobs of their own, in themes that have them.
    pub marks: Option<Marks>,
}

/// The extra colours of a theme that has them. Each keeps one job wherever
/// it shows: red for doing (the Edit page, the selection tool), blue for
/// trimming and the Audio page, green for the Library and moving inside a
/// clip, amber for time (the timecode, the region, the Color page and the
/// blade) and violet for titles and the Export page.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Marks {
    pub red: Color32,
    pub blue: Color32,
    pub green: Color32,
    pub amber: Color32,
    pub violet: Color32,
}

impl Marks {
    /// The colour a section of panel rows called `title` is marked with:
    /// always the same for the same title, one of the four that aren't red
    /// (red is the main buttons').
    pub fn section(&self, title: &str) -> Color32 {
        let sum = title
            .bytes()
            .fold(0u32, |h, b| h.wrapping_mul(31).wrapping_add(u32::from(b)));
        [self.blue, self.violet, self.amber, self.green][(sum % 4) as usize]
    }
}

/// Status colours mean the same thing in every theme.
pub mod status {
    use egui::Color32;
    /// Cached or ready.
    pub const GOOD: Color32 = Color32::from_rgb(0x5D, 0xBB, 0x7A);
    /// Needs attention.
    pub const WARNING: Color32 = Color32::from_rgb(0xE6, 0xC3, 0x5C);
    /// A blocking error.
    pub const ERROR: Color32 = Color32::from_rgb(0xE5, 0x48, 0x4D);
    /// The edit needle (the one red that is not an error).
    pub const EDIT_NEEDLE: Color32 = Color32::from_rgb(0xE5, 0x48, 0x4D);
}

/// Context colours for the keyboard shortcuts page: one per place a
/// command acts, the same in every theme and on the printed cheat sheet.
pub mod context {
    use egui::Color32;
    pub const ANYWHERE: Color32 = Color32::from_rgb(0x6C, 0xA6, 0xE8);
    pub const VIEWER: Color32 = Color32::from_rgb(0x4F, 0xC4, 0xB0);
    pub const TIMELINE: Color32 = Color32::from_rgb(0xB5, 0x8B, 0xE8);
    pub const DRAGGING: Color32 = Color32::from_rgb(0xE0, 0x7B, 0xA8);
}

/// Track role colours: the mark by an audio track's name, the top of its
/// mixer strip and the Audio page's Show filter. The same in every theme;
/// told apart by lightness as well as hue.
pub mod role {
    use egui::Color32;
    pub const DIALOGUE: Color32 = Color32::from_rgb(0xFB, 0x92, 0x3C);
    pub const MUSIC: Color32 = Color32::from_rgb(0x34, 0xD3, 0x99);
    pub const EFFECTS: Color32 = Color32::from_rgb(0xA3, 0xE6, 0x35);
    pub const AMBIENCE: Color32 = Color32::from_rgb(0x9C, 0xA3, 0xAF);
    pub const OTHER: Color32 = Color32::from_rgb(0x6B, 0x70, 0x78);
}

/// The clarity check's colours: its findings' marks on the timeline and in
/// its band. The same in every theme, apart from the roles' colours.
pub mod clarity {
    use egui::Color32;
    /// Another track covers the voice.
    pub const COVERED: Color32 = Color32::from_rgb(0xE0, 0x7B, 0xF0);
    /// Several tracks pile up between 200 and 500 Hz.
    pub const MUDDY: Color32 = Color32::from_rgb(0xC8, 0xA9, 0x6E);
}

/// The colours a label can have (a project's media and timeline labels,
/// and those offered everywhere), in the order they are offered. The same
/// in every theme.
pub mod labels {
    use egui::Color32;
    pub const BLUE: Color32 = Color32::from_rgb(0x4F, 0x8C, 0xE0);
    pub const GREEN: Color32 = Color32::from_rgb(0x5D, 0xBB, 0x7A);
    pub const PINK: Color32 = Color32::from_rgb(0xE0, 0x6F, 0xB4);
    pub const YELLOW: Color32 = Color32::from_rgb(0xE6, 0xC3, 0x5C);
    pub const ORANGE: Color32 = Color32::from_rgb(0xE8, 0x8A, 0x3C);
    pub const PURPLE: Color32 = Color32::from_rgb(0x9A, 0x6C, 0xD8);
    pub const RED: Color32 = Color32::from_rgb(0xE5, 0x48, 0x4D);
    pub const GREY: Color32 = Color32::from_rgb(0x8A, 0x8F, 0x96);
    /// Every label colour with its name, in the order a label's menu
    /// offers them (the project's `LabelColor::ALL`; a test in the app
    /// crate keeps the two in step).
    pub const ALL: [(&str, Color32); 8] = [
        ("Blue", BLUE),
        ("Green", GREEN),
        ("Pink", PINK),
        ("Yellow", YELLOW),
        ("Orange", ORANGE),
        ("Purple", PURPLE),
        ("Red", RED),
        ("Grey", GREY),
    ];
}

/// The colours of the Color page's curves for the red, green and blue
/// channels (the master curve is drawn in the theme's text colour). The
/// same in every theme.
pub mod channels {
    use egui::Color32;
    pub const RED: Color32 = Color32::from_rgb(235, 90, 90);
    pub const GREEN: Color32 = Color32::from_rgb(90, 200, 110);
    pub const BLUE: Color32 = Color32::from_rgb(90, 140, 240);
}

/// The Audio page's analyser band: the spectrogram's colours from quiet
/// to loud, and the marks for what is too loud or out of phase. The same
/// in every theme.
pub mod analyser {
    use egui::Color32;
    /// The spectrogram's ramp, quiet to loud: dark blue, violet, red,
    /// orange, pale yellow (told apart by lightness as well as hue).
    const HEAT: [Color32; 5] = [
        Color32::from_rgb(0x10, 0x12, 0x24),
        Color32::from_rgb(0x4B, 0x23, 0x7A),
        Color32::from_rgb(0xB8, 0x36, 0x5C),
        Color32::from_rgb(0xF0, 0x8A, 0x3A),
        Color32::from_rgb(0xFA, 0xEB, 0xA8),
    ];

    /// The colour of `t` (0 quiet to 1 loud) on the ramp.
    pub fn heat(t: f32) -> Color32 {
        let t = t.clamp(0.0, 1.0) * (HEAT.len() - 1) as f32;
        let i = (t.floor() as usize).min(HEAT.len() - 2);
        let k = t - i as f32;
        let (a, b) = (HEAT[i], HEAT[i + 1]);
        let mix = |x: u8, y: u8| (f32::from(x) + (f32::from(y) - f32::from(x)) * k).round() as u8;
        Color32::from_rgb(mix(a.r(), b.r()), mix(a.g(), b.g()), mix(a.b(), b.b()))
    }

    /// Too loud: true peaks over the ceiling, phase that cancels.
    pub const OVER: Color32 = Color32::from_rgb(0xE5, 0x48, 0x4D);
    /// Fine: in step, under the ceiling.
    pub const FINE: Color32 = Color32::from_rgb(0x5D, 0xBB, 0x7A);
}

const fn hex(rgb: u32) -> Color32 {
    Color32::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}

impl Theme {
    pub const ASH: Theme = Theme {
        bg: hex(0x1A1B1C),
        panel: hex(0x222324),
        raised: hex(0x2A2B2D),
        viewport: hex(0x121314),
        line: hex(0x303133),
        line_strong: hex(0x45464A),
        active: hex(0x3A3B3E),
        text: hex(0xF0EFEC),
        text_secondary: hex(0xC6C5C1),
        muted: hex(0xA5A4A0),
        faint: hex(0x6C6B69),
        accent: hex(0xEDE6D6),
        accent_ink: hex(0x161616),
        card: hex(0x242527),
        card_edge: hex(0x37383B),
        divider: hex(0x2F3033),
        selection: hex(0xEDE6D6),
        toggle: hex(0xEDE6D6),
        marks: None,
    };

    pub const CARBON: Theme = Theme {
        bg: hex(0x0D0C0B),
        panel: hex(0x151413),
        raised: hex(0x1D1B19),
        viewport: hex(0x080707),
        line: hex(0x272421),
        line_strong: hex(0x3B3733),
        active: hex(0x2F2C29),
        text: hex(0xEDE9E4),
        text_secondary: hex(0xBBB4AC),
        muted: hex(0x9C958D),
        faint: hex(0x665F58),
        accent: hex(0xD98A4E),
        accent_ink: hex(0x1E1006),
        card: hex(0x181715),
        card_edge: hex(0x2E2B28),
        divider: hex(0x252220),
        selection: hex(0xD98A4E),
        toggle: hex(0xD98A4E),
        marks: None,
    };

    pub const SIGNAL: Theme = Theme {
        bg: hex(0x141516),
        panel: hex(0x222324),
        raised: hex(0x2A2B2D),
        viewport: hex(0x121314),
        line: hex(0x303133),
        line_strong: hex(0x45464A),
        active: hex(0x3A3B3E),
        text: hex(0xF0EFEC),
        text_secondary: hex(0xC6C5C1),
        muted: hex(0xA5A4A0),
        faint: hex(0x6C6B69),
        accent: hex(0xF0454B),
        accent_ink: hex(0xFFFFFF),
        card: hex(0x242527),
        card_edge: hex(0x37383B),
        divider: hex(0x2F3033),
        selection: hex(0x5AA9FF),
        toggle: hex(0x5AA9FF),
        marks: Some(Marks {
            red: hex(0xF0454B),
            blue: hex(0x5AA9FF),
            green: hex(0x4FC28A),
            amber: hex(0xF2B84B),
            violet: hex(0xA98BFA),
        }),
    };

    /// The timecode under the viewer: amber with marks, else the text's.
    pub fn timecode(&self) -> Color32 {
        self.marks.map_or(self.text, |m| m.amber)
    }

    /// The region on the ruler: amber with marks, else the accent.
    pub fn region(&self) -> Color32 {
        self.marks.map_or(self.accent, |m| m.amber)
    }

    /// Applies this theme to egui's widgets.
    pub fn apply(&self, ctx: &egui::Context) {
        let mut v = Visuals::dark();
        v.panel_fill = self.panel;
        v.window_fill = self.raised;
        v.extreme_bg_color = self.viewport;
        v.faint_bg_color = self.bg;
        v.override_text_color = Some(self.text);
        v.hyperlink_color = self.accent;
        v.selection.bg_fill = self.selection.gamma_multiply(0.35);
        v.selection.stroke = Stroke::new(1.0, self.selection);
        v.window_stroke = Stroke::new(1.0, self.line_strong);
        v.window_corner_radius = CornerRadius::same(10);
        v.menu_corner_radius = CornerRadius::same(8);
        v.error_fg_color = status::ERROR;
        v.warn_fg_color = status::WARNING;

        let widgets = &mut v.widgets;
        widgets.noninteractive.bg_fill = self.panel;
        widgets.noninteractive.bg_stroke = Stroke::new(1.0, self.line);
        widgets.noninteractive.fg_stroke = Stroke::new(1.0, self.text_secondary);
        for (w, fill) in [
            (&mut widgets.inactive, self.raised),
            (&mut widgets.hovered, self.active),
            (&mut widgets.active, self.active),
            (&mut widgets.open, self.active),
        ] {
            w.bg_fill = fill;
            w.weak_bg_fill = fill;
            w.corner_radius = CornerRadius::same(6);
            w.bg_stroke = Stroke::new(1.0, self.line);
            w.fg_stroke = Stroke::new(1.0, self.text);
        }
        widgets.hovered.bg_stroke = Stroke::new(1.0, self.line_strong);
        widgets.inactive.fg_stroke = Stroke::new(1.0, self.text_secondary);

        ctx.set_visuals(v);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_unpacks_channels() {
        assert_eq!(hex(0x123456), Color32::from_rgb(0x12, 0x34, 0x56));
    }

    #[test]
    fn ash_and_carbon_mark_everything_with_their_accent_and_signal_splits_it() {
        for t in [Theme::ASH, Theme::CARBON] {
            assert_eq!((t.selection, t.toggle), (t.accent, t.accent));
        }
        let s = Theme::SIGNAL;
        assert_ne!(s.selection, s.accent, "what is selected is not the accent");
        assert_eq!(s.toggle, s.selection);
        // Ash's greys, its gaps a step darker.
        let a = Theme::ASH;
        assert_eq!(
            (s.panel, s.raised, s.line, s.text, s.muted),
            (a.panel, a.raised, a.line, a.text, a.muted)
        );
        assert!(s.bg.r() < a.bg.r());
    }

    #[test]
    fn only_signal_has_marks_and_they_differ() {
        assert!(Theme::ASH.marks.is_none() && Theme::CARBON.marks.is_none());
        let a = Theme::ASH;
        assert_eq!(
            (a.timecode(), a.region()),
            (a.text, a.accent),
            "without marks nothing changes"
        );
        let Some(m) = Theme::SIGNAL.marks else {
            panic!("Signal has marks");
        };
        let all = [m.red, m.blue, m.green, m.amber, m.violet];
        for (i, x) in all.iter().enumerate() {
            for y in &all[i + 1..] {
                assert_ne!(x, y);
            }
        }
        assert_eq!(Theme::SIGNAL.timecode(), m.amber);
        for title in ["Transform", "Effects", "Speed", "Sound", "Title", "File"] {
            assert_eq!(m.section(title), m.section(title), "always the same");
            assert_ne!(m.section(title), m.red, "never the main buttons' red");
        }
    }

    #[test]
    fn every_theme_keeps_text_readable() {
        // Text against panels must stay well apart in brightness.
        for name in ThemeName::ALL {
            let t = name.theme();
            let lum = |c: Color32| f32::from(c.r()) * 0.3 + f32::from(c.g()) * 0.59 + f32::from(c.b()) * 0.11;
            assert!(lum(t.text) - lum(t.panel) > 150.0, "{name:?}");
            assert!(lum(t.muted) - lum(t.panel) > 90.0, "{name:?}");
            // Settings: text on cards, and cards, edges and dividers that
            // can be told apart from what they sit on.
            assert!(lum(t.text) - lum(t.card) > 150.0, "{name:?}");
            assert!(lum(t.muted) - lum(t.card) > 85.0, "{name:?}");
            assert!(
                lum(t.card) - lum(t.bg) >= 8.0,
                "{name:?}: a card stands off the background"
            );
            assert!(
                lum(t.card_edge) - lum(t.card) >= 15.0,
                "{name:?}: a card has an edge"
            );
            assert!(lum(t.divider) - lum(t.card) >= 8.0, "{name:?}: rows are divided");
        }
    }
}
