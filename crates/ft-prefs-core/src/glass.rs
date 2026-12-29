//! The glass the windows are made of (REQ-412, REQ-413): how much of what lies behind a window shows through, the
//! layers laid over that ground, and the text colours that stay at 4.5:1 or more whatever is behind.
//!
//! The arithmetic rests on one property. A layer is black or white, or it is the window's tint; laying one over a
//! ground moves every channel of the ground the same way, and never swaps the order of two grounds. So of all the
//! grounds a text can meet, the worst for dark text is the one behind which everything is black, with every darkening
//! layer on it and no lightening one; for light text it is the one behind which everything is white, with every
//! lightening layer. A text colour adjusted against that one ground ([`palette::adjust`]) reaches 4.5:1 on all of
//! them. Integers only, as in [`palette`].

use ft_actions_core::tools::Rgb;

use crate::palette::{adjust_to, blend, ink, meets_text, Look, Material, Palette, Shade};

const BLACK: Rgb = Rgb(0, 0, 0);
const WHITE: Rgb = Rgb(0xFF, 0xFF, 0xFF);

/// A colour laid over whatever is under it; `alpha` of 255 hides it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layer {
    pub colour: Rgb,
    pub alpha: u8,
}

impl Layer {
    const fn new(colour: Rgb, alpha: u8) -> Layer {
        Layer { colour, alpha }
    }

    /// This layer over `under`, rounded to the nearest channel value.
    pub fn over(self, under: Rgb) -> Rgb {
        let a = u32::from(self.alpha);
        let f = |c: u8, u: u8| {
            u8::try_from((u32::from(c) * a + u32::from(u) * (255 - a) + 127) / 255)
                .unwrap_or(u8::MAX)
        };
        Rgb(
            f(self.colour.0, under.0),
            f(self.colour.1, under.1),
            f(self.colour.2, under.2),
        )
    }
}

/// The screen blends in its own arithmetic: a channel may come out this far from [`Layer::over`]'s.
const ROUNDING: u8 = 2;
/// The accent under selected text in a field, at its strongest.
const SELECTION: u8 = 115;

/// How much of a picture's range the window's colour takes, on light and on dark ([`Veil`]).
const VEIL: (u8, u8) = (166, 178);

/// What an 外观主题's pictures go through before a window draws them (REQ-446), in place of the tint. A tint over a
/// picture would make all of it pale. Here only its harmful end gives way: under dark texts no channel is darker than
/// the tint over black would be, and the lighter one is, the nearer it stays to what it was; under light texts the same
/// with white. So every pixel, and every mix of them as the picture is scaled, is a ground the texts are readable on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Veil {
    shade: Shade,
    /// The window's own colour, for what a picture leaves open.
    pub ground: Rgb,
    /// The harmful end of each channel: the darkest on light, the lightest on dark.
    end: Rgb,
}

impl Veil {
    fn of(shade: Shade, tint: Layer) -> Veil {
        Veil { shade, ground: tint.colour, end: tint.over(harmful(shade)) }
    }

    /// What each value of the red, the green and the blue channel is drawn as.
    pub fn curves(self) -> [[u8; 256]; 3] {
        let Rgb(r, g, b) = self.end;
        [r, g, b].map(|end| {
            let end = u32::from(end);
            std::array::from_fn(|v| {
                let v = v as u32;
                let drawn = match self.shade {
                    Shade::Light => end + ((255 - end) * v * v + 32_512) / 65_025,
                    Shade::Dark => end - (end * (255 - v) * (255 - v) + 32_512) / 65_025,
                };
                u8::try_from(drawn).unwrap_or(u8::MAX)
            })
        })
    }
}

/// Everything a window draws its ground, its controls and its text with, for a palette that is not the system's
/// high-contrast one. Each layer is laid at most once under a text: tint, then `raised`, then `hover`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Surface {
    /// The window's own colour over what is behind it.
    pub tint: Layer,
    /// Under a control, a field, a list, a card.
    pub raised: Layer,
    /// Under the pointer.
    pub hover: Layer,
    pub text: Rgb,
    pub secondary: Rgb,
    pub mark: Rgb,
    pub warning: Rgb,
    pub disabled: Rgb,
    /// The accent under selected text in a field, laid over the same grounds.
    pub selection: Layer,
    /// What a picture on the ground goes through; `None` when there are none.
    pub veil: Option<Veil>,
}

impl Surface {
    /// The surface for `palette`; `None` under high contrast, whose colours are the system's and are used as they are.
    pub fn of(palette: &Palette) -> Option<Surface> {
        let Look::Shaded(shade) = palette.look else {
            return None;
        };
        let (tint, raised, hover) = match shade {
            Shade::Light => (
                Layer::new(Rgb(0xFA, 0xFB, 0xFD), 189),
                Layer::new(WHITE, 115),
                hover_layer(shade),
            ),
            Shade::Dark => (
                Layer::new(Rgb(0x10, 0x11, 0x14), 204),
                solid_raised(shade),
                hover_layer(shade),
            ),
        };
        let (tint, raised) = match (palette.material, shade) {
            (Material::Glass, _) => (tint, raised),
            (Material::Solid, _) => (Layer::new(palette.background, 255), solid_raised(shade)),
        };
        // Any colour may be a theme's background: it hides as much more of what is behind as its texts need.
        // `skin::Ground` made sure that they can be read once it hides everything.
        let enough = |colour: Rgb, least: u8| {
            (least..=255)
                .map(|alpha| Layer::new(colour, alpha))
                .find(|&t| carries(shade, worst_ground(shade, t, raised, hover)))
                .unwrap_or(Layer::new(colour, 255))
        };
        let tint = match palette.tint {
            Some(colour) => enough(colour, tint.alpha),
            None => tint,
        };
        let through = palette.pictured.then(|| {
            enough(
                tint.colour,
                match shade {
                    Shade::Light => VEIL.0,
                    Shade::Dark => VEIL.1,
                },
            )
        });
        // The windows without pictures have the same texts: they are made for the harder of the two grounds, which is
        // the one less of the same colour lies on.
        let thinner = through.filter(|t| t.alpha < tint.alpha).unwrap_or(tint);
        let worst = worst_ground(shade, thinner, raised, hover);
        let read = |c: Rgb| adjust_to(c, worst, ink(shade));
        let text = read(palette.text);
        Some(Surface {
            tint,
            raised,
            hover,
            text,
            secondary: read(palette.secondary),
            mark: read(palette.mark),
            warning: read(palette.warning),
            disabled: read(palette.disabled),
            selection: selection(palette.selected_background, text, worst),
            veil: through.map(|t| Veil::of(shade, t)),
        })
    }
}

/// Under the pointer.
fn hover_layer(shade: Shade) -> Layer {
    Layer::new(ink(shade), 13)
}

/// Under a control on a ground nothing shows through. White laid on the solid white one would show nothing: there a
/// control is a shade darker instead.
fn solid_raised(shade: Shade) -> Layer {
    match shade {
        Shade::Light => Layer::new(BLACK, 10),
        Shade::Dark => Layer::new(WHITE, 22),
    }
}

/// The hardest ground for a text on an opaque `background`: with a control and the pointer on it.
pub(crate) fn hardest_solid(shade: Shade, background: Rgb) -> Rgb {
    worst_ground(shade, Layer::new(background, 255), solid_raised(shade), hover_layer(shade))
}

/// Whether the texts of this shade can be read on `ground`, the plainest of them at least.
fn carries(shade: Shade, ground: Rgb) -> bool {
    meets_text(ink(shade), ground)
}

/// `background`, or the nearest to it on the way to the shade's own end that carries the shade's texts on its hardest
/// ground.
pub(crate) fn settled(shade: Shade, background: Rgb) -> Rgb {
    let end = match shade {
        Shade::Light => WHITE,
        Shade::Dark => BLACK,
    };
    (0..=256).map(|t| blend(background, end, t)).find(|&b| carries(shade, hardest_solid(shade, b))).unwrap_or(end)
}

/// What is worst under a text of this shade, and also the colour of the layers that make it worse.
fn harmful(shade: Shade) -> Rgb {
    match shade {
        Shade::Light => BLACK,
        Shade::Dark => WHITE,
    }
}

/// The ground a text of this shade is hardest to read on.
fn worst_ground(shade: Shade, tint: Layer, raised: Layer, hover: Layer) -> Rgb {
    let harmful = harmful(shade);
    let ground = [raised, hover]
        .into_iter()
        .filter(|l| l.colour == harmful)
        .fold(tint.over(harmful), |g, l| l.over(g));
    let f = |c: u8| match shade {
        Shade::Light => c.saturating_sub(ROUNDING),
        Shade::Dark => c.saturating_add(ROUNDING),
    };
    Rgb(f(ground.0), f(ground.1), f(ground.2))
}

/// The accent as strong as [`SELECTION`] or weaker, until `text` can be read over it on the worst ground.
fn selection(accent: Rgb, text: Rgb, worst: Rgb) -> Layer {
    let alpha = (0..=SELECTION)
        .rev()
        .find(|&a| meets_text(text, Layer::new(accent, a).over(worst)))
        .unwrap_or(0);
    Layer::new(accent, alpha)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::palette::{on, System, SystemColours};
    use crate::prefs::{Accent, Preset, ThemeMode};

    fn palette(mode: ThemeMode, accent: Accent, transparency: bool) -> Palette {
        Palette::resolve(
            mode,
            accent,
            System {
                dark: false,
                high_contrast: None,
                transparency,
            },
        )
    }

    /// Every ground a window draws a text on, over `behind`.
    fn grounds(s: &Surface, behind: Rgb) -> [Rgb; 4] {
        let tint = s.tint.over(behind);
        let raised = s.raised.over(tint);
        [tint, s.hover.over(tint), raised, s.hover.over(raised)]
    }

    /// REQ-413: every text of every accent at 4.5:1 or more, whatever is behind the window.
    fn check(p: &Palette, behind: &[Rgb]) {
        let s = Surface::of(p).expect("a shaded palette");
        assert!(
            meets_text(p.selected_text, p.selected_background),
            "the selected row, {}",
            p.selected_background.hex()
        );
        // A picture is drawn opaque, through its veil, in the tint's place.
        let pictures = s.veil.into_iter().flat_map(|v| {
            let [r, g, b] = v.curves();
            behind.iter().map(move |c| Layer::new(Rgb(r[usize::from(c.0)], g[usize::from(c.1)], b[usize::from(c.2)]), 255))
        });
        let under = behind.iter().map(|&b| (s.tint, b)).chain(pictures.map(|p| (p, p.colour)));
        for (tint, b) in under {
            for ground in grounds(&Surface { tint, ..s }, b) {
                for (role, c) in [
                    ("text", s.text),
                    ("secondary", s.secondary),
                    ("mark", s.mark),
                    ("warning", s.warning),
                    ("disabled", s.disabled),
                ] {
                    assert!(
                        meets_text(c, ground),
                        "{role} {} on {} over {}, {:?}",
                        c.hex(),
                        ground.hex(),
                        b.hex(),
                        p.look
                    );
                }
                assert!(
                    meets_text(s.text, s.selection.over(ground)),
                    "selected text on {} over {}, {:?}",
                    ground.hex(),
                    b.hex(),
                    p.look
                );
            }
        }
    }

    fn behind() -> Vec<Rgb> {
        let steps = [0u8, 51, 102, 153, 204, 255];
        steps
            .into_iter()
            .flat_map(|r| {
                steps
                    .into_iter()
                    .flat_map(move |g| steps.into_iter().map(move |b| Rgb(r, g, b)))
            })
            .collect()
    }

    #[test]
    fn every_preset_reads_over_anything() {
        for mode in [ThemeMode::Light, ThemeMode::Dark] {
            for transparency in [true, false] {
                for p in Preset::ALL {
                    check(&palette(mode, Accent::Preset(p), transparency), &behind());
                }
            }
        }
    }

    /// REQ-446, K-446: whatever colours a theme gives, white on white and grey on grey among them, over whatever is behind.
    #[test]
    fn every_theme_reads_over_anything() {
        use crate::skin::{Colours, Skin};
        let backgrounds = behind();
        let texts = [BLACK, WHITE, Rgb(0x80, 0x80, 0x80), Rgb(0xE0, 0x68, 0x8F)];
        let corners = [BLACK, WHITE, Rgb(255, 0, 0), Rgb(0, 255, 0), Rgb(0, 0, 255), Rgb(0x80, 0x80, 0x80)];
        for background in backgrounds.into_iter().chain((0x60..0xB0).map(|v| Rgb(v, v, v))) {
            for text in texts {
                let c = Colours { background: Some(background), text: Some(text), secondary: Some(text), accent: Some(text), border: None, warning: Some(text), pictured: true };
                for transparency in [true, false] {
                    let system = System { dark: false, high_contrast: None, transparency };
                    let p = Palette::resolve_in(ThemeMode::Light, Accent::Custom(text), system, Some(&Skin { light: Some(c), dark: None }));
                    check(&p, &corners);
                    // What Win32 draws: the menus and prompts, on the background itself and on a menu's chosen item.
                    let chosen = Layer::new(p.text, 24).over(p.background);
                    for (what, fore) in [("text", p.text), ("secondary", p.secondary), ("mark", p.mark), ("warning", p.warning), ("disabled", p.disabled)] {
                        for ground in [p.background, chosen] {
                            assert!(meets_text(fore, ground), "{what} {} on {} for {} on {}", fore.hex(), ground.hex(), text.hex(), background.hex());
                        }
                    }
                }
            }
        }
    }

    /// A theme whose colours can be read as they are is drawn as it was written, and as see-through as the program's own.
    #[test]
    fn a_readable_theme_is_left_alone() {
        use crate::skin::{Colours, Skin};
        let light = Colours { background: Some(Rgb(0xFF, 0xF0, 0xF5)), text: Some(Rgb(0x33, 0x20, 0x2A)), secondary: Some(Rgb(0x55, 0x3A, 0x48)), accent: None, border: Some(Rgb(0xE3, 0xC4, 0xD1)), warning: None, pictured: false };
        let dark = Colours { background: Some(Rgb(0x15, 0x12, 0x2E)), text: Some(Rgb(0xF5, 0xF1, 0xFF)), secondary: Some(Rgb(0xE0, 0xD8, 0xF4)), accent: None, border: None, warning: None, pictured: false };
        let skin = Skin { light: Some(light), dark: Some(dark) };
        for (mode, c, own) in [(ThemeMode::Light, light, 189), (ThemeMode::Dark, dark, 204)] {
            let p = Palette::resolve_in(mode, Accent::Preset(Preset::Pink), System { dark: false, high_contrast: None, transparency: true }, Some(&skin));
            assert_eq!((Some(p.background), Some(p.text), Some(p.secondary)), (c.background, c.text, c.secondary));
            let s = Surface::of(&p).expect("shaded");
            assert_eq!((Some(s.tint.colour), s.tint.alpha), (c.background, own));
            assert_eq!(Some(s.text), c.text);
        }
    }

    /// The program's own colours carry a picture too, and a picture stays one: what helps the texts is hardly touched, no
    /// value changes places with another, and nothing goes beyond the veil's end.
    #[test]
    fn a_picture_keeps_what_the_texts_do_not_mind() {
        use crate::skin::{Colours, Skin};
        let side = Some(Colours { pictured: true, ..Colours::default() });
        let skin = Skin { light: side, dark: side };
        for mode in [ThemeMode::Light, ThemeMode::Dark] {
            for transparency in [true, false] {
                for p in Preset::ALL {
                    let system = System { dark: false, high_contrast: None, transparency };
                    let p = Palette::resolve_in(mode, Accent::Preset(p), system, Some(&skin));
                    check(&p, &behind());
                    let veil = Surface::of(&p).and_then(|s| s.veil).expect("pictures");
                    for curve in veil.curves() {
                        assert!(curve.is_sorted());
                        match mode {
                            ThemeMode::Light => assert!(curve[0] >= 160 && curve[255] == 255 && curve[0] < 175, "{curve:?}"),
                            _ => assert!(curve[0] == 0 && curve[255] >= 80 && curve[255] < 100, "{curve:?}"),
                        }
                    }
                }
            }
        }
        assert_eq!(Surface::of(&palette(ThemeMode::Light, Accent::Preset(Preset::Blue), true)).and_then(|s| s.veil), None);
    }

    /// A theme that says nothing about a side's colours leaves the program's own, and high contrast goes before any.
    #[test]
    fn a_theme_changes_only_what_it_gives() {
        use crate::skin::{Colours, Skin};
        let blank = Skin { light: Some(Colours::default()), dark: Some(Colours::default()) };
        let accent = Accent::Preset(Preset::Blue);
        for mode in [ThemeMode::Light, ThemeMode::Dark] {
            for transparency in [true, false] {
                let system = System { dark: false, high_contrast: None, transparency };
                assert_eq!(Palette::resolve_in(mode, accent, system, Some(&blank)), Palette::resolve(mode, accent, system), "{mode:?}");
            }
        }
        let c = SystemColours { window: BLACK, window_text: WHITE, gray_text: Rgb(0, 255, 0), highlight: Rgb(0, 255, 255), highlight_text: BLACK };
        let system = System { dark: false, high_contrast: Some(c), transparency: true };
        let loud = Skin { light: Some(Colours { background: Some(Rgb(255, 0, 0)), ..Colours::default() }), dark: None };
        assert_eq!(Palette::resolve_in(ThemeMode::Light, accent, system, Some(&loud)), Palette::resolve(ThemeMode::Light, accent, system));
    }

    /// K-404's white and black among them.
    #[test]
    fn every_custom_accent_reads_over_anything() {
        let corners = [
            BLACK,
            WHITE,
            Rgb(255, 0, 0),
            Rgb(0, 255, 0),
            Rgb(0, 0, 255),
            Rgb(128, 128, 128),
        ];
        for mode in [ThemeMode::Light, ThemeMode::Dark] {
            for c in behind() {
                check(&palette(mode, Accent::Custom(c), true), &corners);
                check(&palette(mode, Accent::Custom(c), false), &corners);
            }
        }
    }

    #[test]
    fn glass_lets_through_what_solid_hides() {
        for mode in [ThemeMode::Light, ThemeMode::Dark] {
            let blue = Accent::Preset(Preset::Blue);
            let glass = Surface::of(&palette(mode, blue, true)).unwrap();
            let solid = Surface::of(&palette(mode, blue, false)).unwrap();
            assert_ne!(glass.tint.over(BLACK), glass.tint.over(WHITE), "{mode:?}");
            assert_eq!(solid.tint.over(BLACK), solid.tint.over(WHITE), "{mode:?}");
            assert_eq!(
                glass.text,
                palette(mode, blue, true).text,
                "the main text needs no help, {mode:?}"
            );
        }
    }

    /// A control stands off the ground it lies on, and the pointer over it shows, with glass and without.
    #[test]
    fn a_control_and_the_pointer_over_it_show() {
        for mode in [ThemeMode::Light, ThemeMode::Dark] {
            for transparency in [true, false] {
                let s = Surface::of(&palette(mode, Accent::Preset(Preset::Blue), transparency))
                    .unwrap();
                for behind in [BLACK, Rgb(128, 128, 128)] {
                    let [tint, _, raised, hovered] = grounds(&s, behind);
                    assert!(
                        tint.0.abs_diff(raised.0) >= 8,
                        "{mode:?} {transparency}: {} on {}",
                        raised.hex(),
                        tint.hex()
                    );
                    assert!(
                        raised.0.abs_diff(hovered.0) >= 8,
                        "{mode:?} {transparency}: {} on {}",
                        hovered.hex(),
                        raised.hex()
                    );
                }
            }
        }
    }

    /// REQ-413: under high contrast the system's colours, and nothing see-through.
    #[test]
    fn high_contrast_has_no_glass() {
        let c = SystemColours {
            window: BLACK,
            window_text: WHITE,
            gray_text: Rgb(0, 255, 0),
            highlight: Rgb(0, 255, 255),
            highlight_text: BLACK,
        };
        let p = Palette::resolve(
            ThemeMode::Light,
            Accent::Preset(Preset::Blue),
            System {
                dark: false,
                high_contrast: Some(c),
                transparency: true,
            },
        );
        assert_eq!(p.material, Material::Solid);
        assert_eq!(Surface::of(&p), None);
    }

    #[test]
    fn a_layer_covers_as_much_as_its_alpha() {
        let under = Rgb(10, 200, 77);
        assert_eq!(Layer::new(WHITE, 0).over(under), under);
        assert_eq!(Layer::new(BLACK, 255).over(under), BLACK);
        assert_eq!(Layer::new(WHITE, 128).over(BLACK), Rgb(128, 128, 128));
        assert_eq!(on(BLACK), WHITE);
    }
}
