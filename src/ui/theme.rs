//! Central semantic color slots and terminal color-capability fallbacks.

use ratatui::style::{Color, Modifier, Style};
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Capability {
    Mono,
    Ansi16,
    Ansi256,
    TrueColor,
}

#[derive(Clone, Copy, Debug)]
pub struct Theme {
    pub capability: Capability,
    pub foreground: Color,
    pub muted: Color,
    pub focus: Color,
    pub selection: Color,
    pub selection_fg: Color,
    pub success: Color,
    pub warning: Color,
    pub error: Color,
    pub primary: Color,
}

impl Theme {
    pub fn detect() -> Self {
        let no_color = std::env::var_os("NO_COLOR").is_some_and(|value| !value.is_empty());
        if no_color {
            return Self::for_capability(Capability::Mono);
        }
        let colorterm = std::env::var("COLORTERM")
            .unwrap_or_default()
            .to_ascii_lowercase();
        let term = std::env::var("TERM")
            .unwrap_or_default()
            .to_ascii_lowercase();
        let capability = if colorterm.contains("truecolor") || colorterm.contains("24bit") {
            Capability::TrueColor
        } else if term.contains("256color") {
            Capability::Ansi256
        } else {
            Capability::Ansi16
        };
        Self::for_capability(capability)
    }

    pub fn for_capability(capability: Capability) -> Self {
        let mut theme = Self {
            capability,
            foreground: Color::White,
            muted: Color::Gray,
            focus: Color::Yellow,
            selection: Color::Yellow,
            selection_fg: Color::Black,
            success: Color::Green,
            warning: Color::Yellow,
            error: Color::Red,
            primary: Color::Cyan,
        };
        if capability == Capability::Mono {
            theme.foreground = Color::Reset;
            theme.muted = Color::Reset;
            theme.focus = Color::Reset;
            theme.selection = Color::Reset;
            theme.selection_fg = Color::Reset;
            theme.success = Color::Reset;
            theme.warning = Color::Reset;
            theme.error = Color::Reset;
            theme.primary = Color::Reset;
        }
        theme
    }

    pub fn mono(&self) -> bool {
        self.capability == Capability::Mono
    }

    /// Normal text style with an explicit foreground, never relying on the
    /// terminal default (which may be dark on a black background).
    pub fn text(&self) -> Style {
        Style::default().fg(self.foreground)
    }

    /// Secondary text style with readable contrast on dark backgrounds.
    pub fn dim(&self) -> Style {
        Style::default().fg(self.muted)
    }

    /// Accent text style.
    pub fn accent(&self) -> Style {
        Style::default().fg(self.primary)
    }

    /// Selected row/line: pointer is drawn separately by callers.
    pub fn selected(&self) -> Style {
        if self.mono() {
            Style::default().add_modifier(Modifier::BOLD | Modifier::REVERSED)
        } else {
            Style::default()
                .fg(self.selection_fg)
                .bg(self.selection)
                .add_modifier(Modifier::BOLD)
        }
    }

    /// Colored badge/background style whose foreground stays readable.
    pub fn badge(&self, background: Color) -> Style {
        let background = self.cap_color(background);
        if self.mono() || background == Color::Reset {
            Style::default().add_modifier(Modifier::BOLD | Modifier::REVERSED)
        } else {
            Style::default()
                .fg(self.contrast_on(background))
                .bg(background)
                .add_modifier(Modifier::BOLD)
        }
    }

    /// Picks black or white foreground for a background color.
    pub fn contrast_on(&self, background: Color) -> Color {
        let luminance = match background {
            Color::Black | Color::DarkGray | Color::Blue | Color::Magenta | Color::Red => 0.0,
            Color::Green | Color::Cyan => 160.0,
            Color::Yellow
            | Color::Gray
            | Color::LightRed
            | Color::LightGreen
            | Color::LightYellow
            | Color::LightBlue
            | Color::LightMagenta
            | Color::LightCyan => 210.0,
            Color::White => 255.0,
            Color::Rgb(r, g, b) => {
                0.299 * f32::from(r) + 0.587 * f32::from(g) + 0.114 * f32::from(b)
            }
            _ => return self.foreground,
        };
        if luminance >= 140.0 {
            Color::Black
        } else {
            Color::White
        }
    }

    /// Maps a configured color name/hex value into the terminal's capability.
    pub fn cap_color(&self, color: Color) -> Color {
        match self.capability {
            Capability::Mono => Color::Reset,
            Capability::TrueColor => color,
            Capability::Ansi256 => match color {
                Color::Rgb(r, g, b) => nearest_ansi256(r, g, b),
                other => other,
            },
            Capability::Ansi16 => match color {
                Color::Rgb(r, g, b) => nearest_ansi16(r, g, b),
                other => other,
            },
        }
    }
}

pub fn global() -> &'static Theme {
    static THEME: OnceLock<Theme> = OnceLock::new();
    THEME.get_or_init(Theme::detect)
}

fn nearest_ansi16(r: u8, g: u8, b: u8) -> Color {
    const PALETTE: [(Color, (i32, i32, i32)); 16] = [
        (Color::Black, (0, 0, 0)),
        (Color::Red, (128, 0, 0)),
        (Color::Green, (0, 128, 0)),
        (Color::Yellow, (128, 128, 0)),
        (Color::Blue, (0, 0, 128)),
        (Color::Magenta, (128, 0, 128)),
        (Color::Cyan, (0, 128, 128)),
        (Color::Gray, (192, 192, 192)),
        (Color::DarkGray, (128, 128, 128)),
        (Color::LightRed, (255, 0, 0)),
        (Color::LightGreen, (0, 255, 0)),
        (Color::LightYellow, (255, 255, 0)),
        (Color::LightBlue, (0, 0, 255)),
        (Color::LightMagenta, (255, 0, 255)),
        (Color::LightCyan, (0, 255, 255)),
        (Color::White, (255, 255, 255)),
    ];
    let (r, g, b) = (i32::from(r), i32::from(g), i32::from(b));
    PALETTE
        .iter()
        .min_by_key(|(_, (pr, pg, pb))| (r - pr).pow(2) + (g - pg).pow(2) + (b - pb).pow(2))
        .map(|(color, _)| *color)
        .unwrap_or(Color::White)
}

fn nearest_ansi256(r: u8, g: u8, b: u8) -> Color {
    let to_cube = |v: u8| -> u8 {
        if v < 48 {
            0
        } else if v < 115 {
            1
        } else {
            ((u16::from(v) - 35) / 40) as u8
        }
    };
    let (ri, gi, bi) = (to_cube(r), to_cube(g), to_cube(b));
    let index = 16 + 36 * ri + 6 * gi + bi;
    Color::Indexed(index)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mono_theme_has_no_colors() {
        let theme = Theme::for_capability(Capability::Mono);
        assert_eq!(theme.foreground, Color::Reset);
        assert_eq!(theme.success, Color::Reset);
        assert_eq!(theme.cap_color(Color::Rgb(255, 0, 0)), Color::Reset);
        assert!(theme.mono());
    }

    #[test]
    fn ansi16_reduces_rgb_to_basic_palette() {
        let theme = Theme::for_capability(Capability::Ansi16);
        assert_eq!(theme.cap_color(Color::Rgb(255, 0, 0)), Color::LightRed);
        assert_eq!(theme.cap_color(Color::Rgb(0, 0, 0)), Color::Black);
        assert_eq!(theme.primary, Color::Cyan);
    }

    #[test]
    fn ansi256_maps_rgb_to_indexed() {
        let theme = Theme::for_capability(Capability::Ansi256);
        assert!(matches!(
            theme.cap_color(Color::Rgb(255, 128, 0)),
            Color::Indexed(_)
        ));
    }

    #[test]
    fn truecolor_keeps_original_rgb() {
        let theme = Theme::for_capability(Capability::TrueColor);
        assert_eq!(
            theme.cap_color(Color::Rgb(255, 128, 0)),
            Color::Rgb(255, 128, 0)
        );
    }
}
