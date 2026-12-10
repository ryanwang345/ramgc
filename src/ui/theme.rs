use crate::state::MemoryPressure;
use ratatui::style::Color;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeKind {
    Glass,
    MacDark,
    TokyoNight,
    Nord,
}

/// Detect whether the active terminal supports 24-bit TrueColor (`Color::Rgb`).
/// macOS built-in `Terminal.app` (`Apple_Terminal`) and basic `xterm-256color` without
/// `COLORTERM=truecolor` quantize `Rgb(r,g,b)` into a coarse 6x6x6 cube where subtle dark
/// slate card backgrounds & borders lose contrast. Falling back to curated `Color::Indexed`
/// 256-color grayscale + vivid accents keeps those terminals crisp and readable.
fn supports_truecolor() -> bool {
    if let Ok(tp) = std::env::var("TERM_PROGRAM") {
        if tp == "Apple_Terminal" {
            return false;
        }
        if matches!(
            tp.as_str(),
            "iTerm.app" | "WezTerm" | "vscode" | "ghostty" | "Alacritty" | "Hyper" | "WarpTerminal"
        ) {
            return true;
        }
    }
    if let Ok(ct) = std::env::var("COLORTERM") {
        let lower = ct.to_ascii_lowercase();
        if lower.contains("truecolor") || lower.contains("24bit") {
            return true;
        }
    }
    if std::env::var("KITTY_WINDOW_ID").is_ok() || std::env::var("WT_SESSION").is_ok() {
        return true;
    }
    false
}

impl ThemeKind {
    pub fn next(self) -> Self {
        match self {
            ThemeKind::Glass => ThemeKind::MacDark,
            ThemeKind::MacDark => ThemeKind::TokyoNight,
            ThemeKind::TokyoNight => ThemeKind::Nord,
            ThemeKind::Nord => ThemeKind::Glass,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            ThemeKind::Glass => "Glass",
            ThemeKind::MacDark => "macOS Dark",
            ThemeKind::TokyoNight => "Tokyo Night",
            ThemeKind::Nord => "Nord",
        }
    }

    pub fn palette(self) -> Theme {
        if !supports_truecolor() {
            return self.palette_256();
        }
        self.palette_truecolor()
    }

    fn palette_256(self) -> Theme {
        match self {
            ThemeKind::Glass => Theme {
                kind: self,
                app_bg: Color::Reset,
                card_bg: Color::Indexed(234),
                modal_bg: Color::Indexed(236),
                scrim_bg: Color::Indexed(232),
                scrim_fg: Color::Indexed(240),
                shadow_bg: Color::Indexed(232),
                chart_bg: Color::Indexed(235),
                border: Color::Indexed(240),
                border_focus: Color::Indexed(75),
                text_primary: Color::Indexed(255),
                text_muted: Color::Indexed(247),
                blue: Color::Indexed(75),
                red: Color::Indexed(204),
                teal: Color::Indexed(79),
                amber: Color::Indexed(221),
                green: Color::Indexed(114),
                track: Color::Indexed(238),
                gridline: Color::Indexed(238),
                row_sel_bg: Color::Indexed(24),
            },
            ThemeKind::MacDark => Theme {
                kind: self,
                app_bg: Color::Indexed(233),
                card_bg: Color::Indexed(235),
                modal_bg: Color::Indexed(237),
                scrim_bg: Color::Indexed(232),
                scrim_fg: Color::Indexed(240),
                shadow_bg: Color::Indexed(232),
                chart_bg: Color::Indexed(236),
                border: Color::Indexed(241),
                border_focus: Color::Indexed(75),
                text_primary: Color::Indexed(255),
                text_muted: Color::Indexed(247),
                blue: Color::Indexed(75),
                red: Color::Indexed(204),
                teal: Color::Indexed(79),
                amber: Color::Indexed(221),
                green: Color::Indexed(114),
                track: Color::Indexed(239),
                gridline: Color::Indexed(239),
                row_sel_bg: Color::Indexed(24),
            },
            ThemeKind::TokyoNight => Theme {
                kind: self,
                app_bg: Color::Indexed(234),
                card_bg: Color::Indexed(235),
                modal_bg: Color::Indexed(237),
                scrim_bg: Color::Indexed(233),
                scrim_fg: Color::Indexed(241),
                shadow_bg: Color::Indexed(232),
                chart_bg: Color::Indexed(236),
                border: Color::Indexed(60),
                border_focus: Color::Indexed(111),
                text_primary: Color::Indexed(253),
                text_muted: Color::Indexed(103),
                blue: Color::Indexed(111),
                red: Color::Indexed(210),
                teal: Color::Indexed(115),
                amber: Color::Indexed(215),
                green: Color::Indexed(149),
                track: Color::Indexed(239),
                gridline: Color::Indexed(239),
                row_sel_bg: Color::Indexed(60),
            },
            ThemeKind::Nord => Theme {
                kind: self,
                app_bg: Color::Indexed(235),
                card_bg: Color::Indexed(236),
                modal_bg: Color::Indexed(238),
                scrim_bg: Color::Indexed(234),
                scrim_fg: Color::Indexed(242),
                shadow_bg: Color::Indexed(233),
                chart_bg: Color::Indexed(237),
                border: Color::Indexed(60),
                border_focus: Color::Indexed(116),
                text_primary: Color::Indexed(254),
                text_muted: Color::Indexed(248),
                blue: Color::Indexed(110),
                red: Color::Indexed(167),
                teal: Color::Indexed(116),
                amber: Color::Indexed(222),
                green: Color::Indexed(150),
                track: Color::Indexed(240),
                gridline: Color::Indexed(240),
                row_sel_bg: Color::Indexed(60),
            },
        }
    }

    fn palette_truecolor(self) -> Theme {
        match self {
            // Glass leaves the outer canvas transparent (Color::Reset) so macOS terminal
            // vibrancy/blur shines through natively at 0 KB extra memory cost.
            ThemeKind::Glass => Theme {
                kind: self,
                app_bg: Color::Reset,
                card_bg: Color::Rgb(24, 24, 28),
                modal_bg: Color::Rgb(33, 37, 47),
                scrim_bg: Color::Rgb(10, 10, 13),
                scrim_fg: Color::Rgb(62, 66, 76),
                shadow_bg: Color::Rgb(6, 6, 8),
                chart_bg: Color::Rgb(34, 34, 40),
                border: Color::Rgb(62, 62, 72),
                border_focus: Color::Rgb(92, 178, 255),
                text_primary: Color::Rgb(242, 242, 247),
                text_muted: Color::Rgb(152, 152, 164),
                blue: Color::Rgb(66, 158, 255),
                red: Color::Rgb(242, 76, 107),
                teal: Color::Rgb(50, 197, 182),
                amber: Color::Rgb(245, 194, 66),
                green: Color::Rgb(74, 214, 128),
                track: Color::Rgb(54, 54, 62),
                gridline: Color::Rgb(58, 58, 68),
                row_sel_bg: Color::Rgb(48, 66, 94),
            },
            ThemeKind::MacDark => Theme {
                kind: self,
                app_bg: Color::Rgb(16, 16, 18),
                card_bg: Color::Rgb(28, 28, 32),
                modal_bg: Color::Rgb(38, 41, 50),
                scrim_bg: Color::Rgb(10, 10, 12),
                scrim_fg: Color::Rgb(62, 64, 72),
                shadow_bg: Color::Rgb(6, 6, 8),
                chart_bg: Color::Rgb(38, 38, 43),
                border: Color::Rgb(58, 58, 66),
                border_focus: Color::Rgb(88, 172, 255),
                text_primary: Color::Rgb(242, 242, 247),
                text_muted: Color::Rgb(150, 150, 160),
                blue: Color::Rgb(66, 158, 255),
                red: Color::Rgb(242, 76, 107),
                teal: Color::Rgb(50, 197, 182),
                amber: Color::Rgb(245, 194, 66),
                green: Color::Rgb(74, 214, 128),
                track: Color::Rgb(54, 54, 60),
                gridline: Color::Rgb(62, 62, 70),
                row_sel_bg: Color::Rgb(52, 68, 94),
            },
            ThemeKind::TokyoNight => Theme {
                kind: self,
                app_bg: Color::Rgb(22, 24, 34),
                card_bg: Color::Rgb(31, 35, 53),
                modal_bg: Color::Rgb(40, 46, 70),
                scrim_bg: Color::Rgb(13, 15, 22),
                scrim_fg: Color::Rgb(64, 70, 96),
                shadow_bg: Color::Rgb(8, 9, 14),
                chart_bg: Color::Rgb(38, 43, 66),
                border: Color::Rgb(65, 72, 104),
                border_focus: Color::Rgb(138, 178, 255),
                text_primary: Color::Rgb(192, 202, 245),
                text_muted: Color::Rgb(120, 130, 168),
                blue: Color::Rgb(122, 162, 247),
                red: Color::Rgb(247, 118, 142),
                teal: Color::Rgb(115, 218, 202),
                amber: Color::Rgb(224, 175, 104),
                green: Color::Rgb(158, 206, 106),
                track: Color::Rgb(54, 61, 90),
                gridline: Color::Rgb(62, 70, 102),
                row_sel_bg: Color::Rgb(58, 70, 110),
            },
            ThemeKind::Nord => Theme {
                kind: self,
                app_bg: Color::Rgb(36, 41, 51),
                card_bg: Color::Rgb(46, 52, 64),
                modal_bg: Color::Rgb(56, 64, 80),
                scrim_bg: Color::Rgb(22, 26, 33),
                scrim_fg: Color::Rgb(78, 88, 106),
                shadow_bg: Color::Rgb(14, 17, 22),
                chart_bg: Color::Rgb(54, 62, 77),
                border: Color::Rgb(76, 86, 106),
                border_focus: Color::Rgb(148, 204, 220),
                text_primary: Color::Rgb(236, 239, 244),
                text_muted: Color::Rgb(166, 175, 192),
                blue: Color::Rgb(129, 161, 193),
                red: Color::Rgb(191, 97, 106),
                teal: Color::Rgb(136, 192, 208),
                amber: Color::Rgb(235, 203, 139),
                green: Color::Rgb(163, 190, 140),
                track: Color::Rgb(67, 76, 94),
                gridline: Color::Rgb(76, 86, 106),
                row_sel_bg: Color::Rgb(72, 86, 110),
            },
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Theme {
    pub kind: ThemeKind,
    pub app_bg: Color,
    pub card_bg: Color,
    pub modal_bg: Color,
    pub scrim_bg: Color,
    pub scrim_fg: Color,
    pub shadow_bg: Color,
    pub chart_bg: Color,
    pub border: Color,
    pub border_focus: Color,
    pub text_primary: Color,
    pub text_muted: Color,
    pub blue: Color,
    pub red: Color,
    pub teal: Color,
    pub amber: Color,
    pub green: Color,
    pub track: Color,
    pub gridline: Color,
    pub row_sel_bg: Color,
}

impl Theme {
    pub fn temp_color(&self, temp_c: f32) -> Color {
        if temp_c >= 82.0 {
            self.red
        } else if temp_c >= 65.0 {
            self.amber
        } else {
            self.teal
        }
    }

    pub fn pressure_color(&self, p: MemoryPressure) -> Color {
        match p {
            MemoryPressure::Normal => self.green,
            MemoryPressure::Warn => self.amber,
            MemoryPressure::Critical => self.red,
        }
    }

    pub fn load_color(&self, pct: f32) -> Color {
        if pct >= 85.0 {
            self.red
        } else if pct >= 60.0 {
            self.amber
        } else {
            self.blue
        }
    }
}
