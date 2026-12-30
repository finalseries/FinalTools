//! The colours and fonts every window draws with. The colours are 04-preferences' resolved palette (light, dark or
//! the system's, with the accent; the system's own colours under high contrast), handed over by the host.

use ft_actions_core::tools::Rgb;
use ft_prefs_core::glass::{Layer, Surface, Veil};
use ft_prefs_core::palette::{Look, Material, Palette, Shade};
use gpui::{black, white, App, Global, Hsla, Rgba};

use crate::text_field::FieldColours;

/// The font of every text.
pub const UI_FONT: &str = "Microsoft YaHei UI";
/// The glyphs of action rows: the system's icon font on Windows 10 and 11.
pub const GLYPH_FONT: &str = "Segoe MDL2 Assets";

/// The palette's roles as GPUI colours, and the materials of the glass they are drawn on ([`crate::glass`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Theme {
    pub dark: bool,
    pub high_contrast: bool,
    /// What is behind a window shows through it.
    pub glass: bool,
    /// The palette's own background, opaque: for the few things that hide what they lie on.
    pub background: Rgba,
    pub text: Rgba,
    pub secondary: Rgba,
    /// Matched characters on an unselected row.
    pub mark: Rgba,
    pub selected_background: Rgba,
    pub selected_text: Rgba,
    pub warning: Rgba,
    pub disabled: Rgba,
    /// A window's ground, over what is behind it.
    pub(crate) ground: Hsla,
    /// The light on the ground, at its top and at its bottom.
    pub(crate) light: (Hsla, Hsla),
    /// Laid on the ground under a control or a card, and under the pointer.
    pub(crate) raised: Hsla,
    pub(crate) hover: Hsla,
    /// The two together, for a raised shape under the pointer: its one background is replaced, not laid over.
    pub(crate) raised_hover: Hsla,
    /// Under selected text in a field.
    pub(crate) selection: Hsla,
    /// The border of a shape, the light caught inside it, and the hairline between two parts.
    pub(crate) edge: Hsla,
    pub(crate) glint: Hsla,
    pub(crate) line: Hsla,
    /// The space of something not there yet or off: a missing icon, a bar's track.
    pub(crate) blank: Hsla,
    /// The accent with light on it, at the top and at the bottom of a shape.
    pub(crate) accent: (Hsla, Hsla),
    /// The shadow an opaque shape casts.
    pub(crate) shadow: Hsla,
    /// What a picture on the ground went through to lie under these texts ([`crate::scenery`]).
    pub(crate) veil: Option<Veil>,
}

impl Global for Theme {}

fn rgba(c: Rgb) -> Rgba {
    Rgba { r: f32::from(c.0) / 255.0, g: f32::from(c.1) / 255.0, b: f32::from(c.2) / 255.0, a: 1.0 }
}

fn layer(l: Layer) -> Hsla {
    Hsla::from(rgba(l.colour)).opacity(f32::from(l.alpha) / 255.0)
}

/// One layer that looks as `over` laid on `under` does.
fn stacked(under: Layer, over: Layer) -> Hsla {
    let (u, o) = (rgba(under.colour), rgba(over.colour));
    let (ua, oa) = (f32::from(under.alpha) / 255.0, f32::from(over.alpha) / 255.0);
    let a = oa + ua * (1.0 - oa);
    if a <= 0.0 {
        return gpui::transparent_black();
    }
    let f = |u: f32, o: f32| (o * oa + u * ua * (1.0 - oa)) / a;
    Rgba { r: f(u.r, o.r), g: f(u.g, o.g), b: f(u.b, o.b), a }.into()
}

impl From<Palette> for Theme {
    fn from(p: Palette) -> Theme {
        let dark = p.look == Look::Shaded(Shade::Dark);
        // Only the system's colours, and the shapes' borders at full strength, until a surface says otherwise.
        let (border, none) = (Hsla::from(rgba(p.border)), gpui::transparent_black());
        let plain = Theme {
            dark,
            high_contrast: p.look == Look::HighContrast,
            glass: p.material == Material::Glass,
            background: rgba(p.background),
            text: rgba(p.text),
            secondary: rgba(p.secondary),
            mark: rgba(p.mark),
            selected_background: rgba(p.selected_background),
            selected_text: rgba(p.selected_text),
            warning: rgba(p.warning),
            disabled: rgba(p.disabled),
            ground: rgba(p.background).into(),
            light: (none, none),
            raised: none,
            hover: none,
            raised_hover: none,
            selection: rgba(p.selected_background).into(),
            edge: border,
            glint: none,
            line: border,
            blank: rgba(p.placeholder).into(),
            accent: (rgba(p.selected_background).into(), rgba(p.selected_background).into()),
            shadow: none,
            veil: None,
        };
        let Some(s) = Surface::of(&p) else { return plain };
        // The light helps the text on it: from above under dark text, fading to shade under light text.
        let (light, edge, glint, line, blank, shadow) = if dark {
            ((none, black().opacity(0.14)), white().opacity(0.18), white().opacity(0.24), white().opacity(0.10), white().opacity(0.14), black().opacity(0.45))
        } else {
            ((white().opacity(0.45), white().opacity(0.0)), black().opacity(0.12), white().opacity(0.85), black().opacity(0.09), black().opacity(0.12), black().opacity(0.22))
        };
        // The accent's text is black or white: the light on the accent goes away from it.
        let own = Hsla::from(rgba(p.selected_background));
        let accent = if p.selected_text == Rgb(0, 0, 0) { (own.blend(white().opacity(0.25)), own) } else { (own, own.blend(black().opacity(0.16))) };
        Theme {
            text: rgba(s.text),
            secondary: rgba(s.secondary),
            mark: rgba(s.mark),
            warning: rgba(s.warning),
            disabled: rgba(s.disabled),
            ground: layer(s.tint),
            light,
            raised: layer(s.raised),
            hover: layer(s.hover),
            raised_hover: stacked(s.raised, s.hover),
            selection: layer(s.selection),
            edge,
            glint,
            line,
            blank,
            accent,
            shadow,
            veil: s.veil,
            ..plain
        }
    }
}

impl Theme {
    /// The theme in force.
    pub fn of(cx: &App) -> Theme {
        *cx.global::<Theme>()
    }

    /// The theme of a talk, whose ground has the colours of the one that is asked: dark texts on light, whatever the
    /// person's theme is. High contrast stays what it is.
    pub(crate) fn talk(self) -> Theme {
        if self.high_contrast {
            return self;
        }
        let system = ft_prefs_core::palette::System { dark: false, high_contrast: None, transparency: false };
        let ink = ft_prefs_core::prefs::Accent::Custom(Rgb(40, 40, 48));
        let light = Theme::from(Palette::resolve(ft_prefs_core::prefs::ThemeMode::Light, ink, system));
        let hex = |c: u32| gpui::rgb(c);
        Theme {
            text: hex(0x16161a),
            secondary: hex(0x32323a),
            mark: hex(0x0f347e),
            warning: hex(0x7c0d0d),
            disabled: hex(0x3a3a44),
            raised: white().opacity(0.5),
            hover: white().opacity(0.4),
            raised_hover: white().opacity(0.78),
            edge: black().opacity(0.08),
            line: black().opacity(0.09),
            glint: white().opacity(0.6),
            ..light
        }
    }

    /// The theme of what lies on paper: brown ink and an orange red, whatever the person's theme is; the paper is a little
    /// darker beside a dark window. `ground` is the paper. High contrast stays what it is, with its own ground for the paper.
    pub(crate) fn paper(self) -> Theme {
        if self.high_contrast {
            return self;
        }
        let ink = |strong: f32| Hsla::from(gpui::rgb(0x2b1f10)).opacity(strong);
        let hex = |c: u32| gpui::rgb(c);
        Theme {
            text: hex(0x26211c),
            secondary: hex(0x5b5148),
            mark: hex(0xa82f18),
            warning: hex(0x8a4600),
            disabled: hex(0x7d7266),
            background: hex(0xfffdf9),
            ground: hex(if self.dark { 0xf1eae0 } else { 0xfdf9f3 }).into(),
            raised: ink(0.05),
            hover: ink(0.07),
            raised_hover: ink(0.12),
            selection: Hsla::from(hex(0xcf3d22)).opacity(0.22),
            edge: ink(0.18),
            line: ink(0.12),
            blank: ink(0.12),
            glint: gpui::transparent_black(),
            shadow: black().opacity(if self.dark { 0.5 } else { 0.24 }),
            ..orange(false)
        }
    }

    /// The theme of a small piece of paper that is not what the window is about: paper beside a light window, and beside a
    /// dark one its shade.
    pub(crate) fn stub(self) -> Theme {
        if self.high_contrast || !self.dark {
            return self.paper();
        }
        let hex = |c: u32| gpui::rgb(c);
        Theme {
            text: hex(0xf3ece2),
            secondary: hex(0xbdb2a5),
            warning: hex(0xffb340),
            ground: hex(0x35312c).into(),
            hover: white().opacity(0.10),
            edge: white().opacity(0.16),
            shadow: black().opacity(0.4),
            ..orange(true)
        }
    }

    /// The colours of a text field.
    pub(crate) fn field(&self) -> FieldColours {
        // The system's highlight is opaque and has a text colour of its own.
        let selected_text = if self.high_contrast { self.selected_text } else { self.text };
        FieldColours { text: self.text.into(), placeholder: self.secondary.into(), selection: self.selection, selected_text: selected_text.into(), caret: self.text.into() }
    }
}

/// A theme whose accent is the paper's.
fn orange(dark: bool) -> Theme {
    use ft_prefs_core::{palette, prefs};
    let system = palette::System { dark, high_contrast: None, transparency: false };
    let mode = if dark { prefs::ThemeMode::Dark } else { prefs::ThemeMode::Light };
    Theme::from(Palette::resolve(mode, prefs::Accent::Custom(Rgb(207, 61, 34)), system))
}

/// The light palette with the default accent, until the host hands over the preferences' one.
pub(crate) fn install(cx: &mut App) {
    let system = ft_prefs_core::palette::System { dark: false, high_contrast: None, transparency: false };
    let prefs = ft_prefs_core::prefs::Prefs::default();
    cx.set_global(Theme::from(Palette::resolve(prefs.theme, prefs.accent, system)));
}

/// Puts `palette` in force and draws every window again.
pub fn set(cx: &mut App, palette: Palette) {
    let theme = Theme::from(palette);
    let was = cx.try_global::<Theme>().copied();
    if was != Some(theme) {
        cx.set_global(theme);
        // A hidden window draws no frame until it is shown: it is told of the material now, so that it does not come
        // up in the old one. A window that is being updated is told as it draws ([`crate::glass::Backdrop`]).
        if was.is_none_or(|t| t.glass != theme.glass) {
            for window in cx.windows() {
                let _ = window.update(cx, |_, window, _| crate::glass::let_through(&theme, window));
            }
        }
        cx.refresh_windows();
    }
}

/// A light one.
#[cfg(test)]
pub(crate) fn tests_theme() -> Theme {
    let system = ft_prefs_core::palette::System { dark: false, high_contrast: None, transparency: true };
    Theme::from(Palette::resolve(ft_prefs_core::prefs::ThemeMode::Light, ft_prefs_core::prefs::Accent::Custom(Rgb(0, 90, 200)), system))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ft_prefs_core::palette::{System, SystemColours};
    use ft_prefs_core::prefs::{Accent, ThemeMode};

    fn luminance(c: Hsla) -> f32 {
        let c = Rgba::from(c);
        let f = |v: f32| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
        0.2126 * f(c.r) + 0.7152 * f(c.g) + 0.0722 * f(c.b)
    }

    fn contrast(a: impl Into<Hsla>, b: Hsla) -> f32 {
        let (a, b) = (luminance(a.into()), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    /// REQ-413 on paper, where the ground is not the window's: under a text lies the paper, or the menu, and one hover.
    #[test]
    fn what_is_on_paper_is_read() {
        for mode in [ThemeMode::Light, ThemeMode::Dark] {
            let system = System { dark: mode == ThemeMode::Dark, high_contrast: None, transparency: true };
            let person = Theme::from(Palette::resolve(mode, Accent::Custom(Rgb(0, 90, 200)), system));
            for t in [person.paper(), person.stub()] {
                for text in [t.text, t.secondary, t.warning] {
                    for over in [t.ground, t.ground.blend(t.hover)] {
                        assert!(contrast(text, over) >= 4.5, "{mode:?} {text:?} on {over:?}: {}", contrast(text, over));
                    }
                }
                for end in [t.accent.0, t.accent.1] {
                    assert!(contrast(t.selected_text, end) >= 4.5, "{mode:?} {}", contrast(t.selected_text, end));
                }
            }
            let t = person.paper();
            for text in [t.text, t.secondary] {
                let next = t.ground.blend(black().opacity(0.05));
                assert!(contrast(text, next.blend(t.hover)) >= 4.5 && contrast(text, t.background.into()) >= 4.5, "{mode:?}");
                assert!(contrast(text, t.ground.blend(t.raised)) >= 4.5, "{mode:?} in a field");
            }
        }
        let high = System { dark: true, high_contrast: Some(SystemColours { window: Rgb(0, 0, 0), window_text: Rgb(255, 255, 255), gray_text: Rgb(0, 255, 0), highlight: Rgb(0, 255, 255), highlight_text: Rgb(0, 0, 0) }), transparency: false };
        let t = Theme::from(Palette::resolve(ThemeMode::Dark, Accent::Custom(Rgb(0, 90, 200)), high));
        assert_eq!((t.paper(), t.stub()), (t, t));
    }

    fn accents() -> Vec<Accent> {
        let steps = [0u8, 85, 170, 255];
        steps.into_iter().flat_map(|r| steps.into_iter().flat_map(move |g| steps.into_iter().map(move |b| Accent::Custom(Rgb(r, g, b))))).collect()
    }

    /// REQ-413, on the colours the windows draw: the light on the ground and on the accent takes nothing from the
    /// text, over black, white and what is between.
    #[test]
    fn the_light_never_takes_a_text_under_4_5() {
        reads(None);
    }

    /// REQ-446: nor does it under a theme, whatever the background and the texts of it are.
    #[test]
    fn a_theme_never_takes_a_text_under_4_5() {
        use ft_prefs_core::skin::{Colours, Skin};
        for background in accents().into_iter().chain([0x6A, 0x74, 0x78, 0x80, 0x90].map(|v| Accent::Custom(Rgb(v, v, v)))) {
            let Accent::Custom(c) = background else { unreachable!() };
            // Texts of the background's own colour are the worst a theme can ask for.
            let colours = Colours { background: Some(c), text: Some(c), secondary: Some(c), accent: None, border: None, warning: Some(c), pictured: false };
            reads(Some(&Skin { light: Some(colours), dark: None }));
        }
    }

    fn reads(skin: Option<&ft_prefs_core::skin::Skin>) {
        // Under a theme the grounds are what differs, not the accents.
        let accents = if skin.is_some() { [Rgb(0, 0, 0), Rgb(255, 255, 255), Rgb(170, 85, 85)].map(Accent::Custom).to_vec() } else { accents() };
        for mode in [ThemeMode::Light, ThemeMode::Dark] {
            for transparency in [true, false] {
                for &accent in &accents {
                    let t = Theme::from(Palette::resolve_in(mode, accent, System { dark: false, high_contrast: None, transparency }, skin));
                    assert_eq!(t.glass, transparency);
                    for lit in [t.accent.0, t.accent.1] {
                        let c = contrast(t.selected_text, lit);
                        assert!(c >= 4.5, "{mode:?} {accent:?}: on the accent {c}");
                    }
                    // A menu's item that warns, with the keys on it.
                    let c = contrast(t.warning, Hsla::from(t.background).blend(t.hover));
                    assert!(c >= 4.5, "{mode:?} {accent:?}: a warning in a menu {c}");
                    for behind in [black(), white(), gpui::red(), gpui::blue()] {
                        for lit in [t.light.0, t.light.1] {
                            let ground = behind.blend(t.ground).blend(lit);
                            for under in [ground, ground.blend(t.hover), ground.blend(t.raised), ground.blend(t.raised_hover)] {
                                for text in [t.text, t.secondary, t.mark, t.warning, t.disabled] {
                                    let c = contrast(text, under);
                                    assert!(c >= 4.5, "{mode:?} {accent:?}, transparency {transparency}: {c}");
                                }
                                let c = contrast(t.text, under.blend(t.selection));
                                assert!(c >= 4.5, "{mode:?} {accent:?}: selected text {c}");
                            }
                        }
                    }
                }
            }
        }
    }

    /// A raised shape under the pointer looks as the hover laid over it does.
    #[test]
    fn the_pointer_adds_to_a_raised_shape() {
        for mode in [ThemeMode::Light, ThemeMode::Dark] {
            for transparency in [true, false] {
                let t = Theme::from(Palette::resolve(mode, Accent::Custom(Rgb(0, 95, 184)), System { dark: false, high_contrast: None, transparency }));
                for ground in [black(), white(), gpui::red()] {
                    let (one, two) = (Rgba::from(ground.blend(t.raised_hover)), Rgba::from(ground.blend(t.raised).blend(t.hover)));
                    for (a, b) in [(one.r, two.r), (one.g, two.g), (one.b, two.b)] {
                        assert!((a - b).abs() < 0.01, "{mode:?}, transparency {transparency}: {one:?} {two:?}");
                    }
                }
            }
        }
    }

    /// REQ-413: under high contrast the system's colours alone, nothing see-through and no light.
    #[test]
    fn high_contrast_is_flat() {
        let c = SystemColours { window: Rgb(0, 0, 0), window_text: Rgb(255, 255, 255), gray_text: Rgb(0, 255, 0), highlight: Rgb(0, 255, 255), highlight_text: Rgb(0, 0, 0) };
        let t = Theme::from(Palette::resolve(ThemeMode::Light, Accent::Custom(Rgb(1, 2, 3)), System { dark: false, high_contrast: Some(c), transparency: true }));
        assert!(t.high_contrast && !t.glass);
        assert_eq!(t.ground, Hsla::from(rgba(c.window)));
        assert_eq!((t.edge, t.line), (Hsla::from(rgba(c.window_text)), Hsla::from(rgba(c.window_text))));
        assert_eq!(t.accent, (Hsla::from(rgba(c.highlight)), Hsla::from(rgba(c.highlight))));
        assert!([t.light.0, t.light.1, t.raised, t.hover, t.raised_hover, t.glint, t.shadow].iter().all(|l| l.a == 0.0));
        let field = t.field();
        assert_eq!((field.selection, field.selected_text), (Hsla::from(rgba(c.highlight)), Hsla::from(rgba(c.highlight_text))));
    }
}
