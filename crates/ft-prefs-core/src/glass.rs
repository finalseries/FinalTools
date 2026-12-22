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

use crate::palette::{adjust, meets_text, Look, Material, Palette, Shade};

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
                Layer::new(BLACK, 13),
            ),
            Shade::Dark => (
                Layer::new(Rgb(0x10, 0x11, 0x14), 204),
                Layer::new(WHITE, 22),
                Layer::new(WHITE, 13),
            ),
        };
        let (tint, raised) = match (palette.material, shade) {
            (Material::Glass, _) => (tint, raised),
            // White laid on the solid white ground would show nothing: there a control is a shade darker instead.
            (Material::Solid, Shade::Light) => {
                (Layer::new(palette.background, 255), Layer::new(BLACK, 10))
            }
            (Material::Solid, Shade::Dark) => (Layer::new(palette.background, 255), raised),
        };
        let worst = worst_ground(shade, tint, raised, hover);
        let text = adjust(palette.text, worst);
        Some(Surface {
            tint,
            raised,
            hover,
            text,
            secondary: adjust(palette.secondary, worst),
            mark: adjust(palette.mark, worst),
            warning: adjust(palette.warning, worst),
            disabled: adjust(palette.disabled, worst),
            selection: selection(palette.selected_background, text, worst),
        })
    }
}

/// The colour for a title bar the system draws over a window of this palette, which nothing shows through: the
/// window's ground at its best for the title's text. `None` under high contrast: the system's own.
pub fn caption(palette: &Palette) -> Option<Rgb> {
    let behind = if palette.look == Look::Shaded(Shade::Dark) {
        BLACK
    } else {
        WHITE
    };
    Surface::of(palette).map(|s| s.tint.over(behind))
}

/// The ground a text of this shade is hardest to read on.
fn worst_ground(shade: Shade, tint: Layer, raised: Layer, hover: Layer) -> Rgb {
    // What is worst behind the window is also the colour of the layers that make it worse.
    let harmful = match shade {
        Shade::Light => BLACK,
        Shade::Dark => WHITE,
    };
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
        for &b in behind {
            for ground in grounds(&s, b) {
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
                caption(&palette(mode, blue, false)),
                Some(palette(mode, blue, false).background),
                "{mode:?}"
            );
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
        assert_eq!(caption(&p), None);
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
