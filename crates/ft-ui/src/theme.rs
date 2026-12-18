//! The colours and fonts every window draws with. The colours are 04-preferences' resolved palette (light, dark or
//! the system's, with the accent; the system's own colours under high contrast), handed over by the host.

use ft_prefs_core::palette::{Look, Palette, Shade};
use gpui::{App, Global, Rgba};

/// The font of every text.
pub const UI_FONT: &str = "Microsoft YaHei UI";
/// The glyphs of action rows: the system's icon font on Windows 10 and 11.
pub const GLYPH_FONT: &str = "Segoe MDL2 Assets";

/// The palette's roles as GPUI colours.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Theme {
    pub dark: bool,
    pub high_contrast: bool,
    pub background: Rgba,
    pub text: Rgba,
    pub secondary: Rgba,
    /// Matched characters on an unselected row.
    pub mark: Rgba,
    pub selected_background: Rgba,
    pub selected_text: Rgba,
    pub border: Rgba,
    pub placeholder: Rgba,
    pub warning: Rgba,
    pub disabled: Rgba,
}

impl Global for Theme {}

fn rgba(c: ft_actions_core::tools::Rgb) -> Rgba {
    Rgba { r: f32::from(c.0) / 255.0, g: f32::from(c.1) / 255.0, b: f32::from(c.2) / 255.0, a: 1.0 }
}

impl From<Palette> for Theme {
    fn from(p: Palette) -> Theme {
        Theme {
            dark: p.look == Look::Shaded(Shade::Dark),
            high_contrast: p.look == Look::HighContrast,
            background: rgba(p.background),
            text: rgba(p.text),
            secondary: rgba(p.secondary),
            mark: rgba(p.mark),
            selected_background: rgba(p.selected_background),
            selected_text: rgba(p.selected_text),
            border: rgba(p.border),
            placeholder: rgba(p.placeholder),
            warning: rgba(p.warning),
            disabled: rgba(p.disabled),
        }
    }
}

impl Theme {
    /// The theme in force.
    pub fn of(cx: &App) -> Theme {
        *cx.global::<Theme>()
    }
}

/// The light palette with the default accent, until the host hands over the preferences' one.
pub(crate) fn install(cx: &mut App) {
    let system = ft_prefs_core::palette::System { dark: false, high_contrast: None };
    let prefs = ft_prefs_core::prefs::Prefs::default();
    cx.set_global(Theme::from(Palette::resolve(prefs.theme, prefs.accent, system)));
}

/// Puts `palette` in force and draws every window again.
pub fn set(cx: &mut App, palette: Palette) {
    let theme = Theme::from(palette);
    if cx.try_global::<Theme>() != Some(&theme) {
        cx.set_global(theme);
        cx.refresh_windows();
    }
}
