//! 外观主题 (REQ-443): which one is chosen, the colours it gives, and the ground they are drawn on. "Skin" in the code, since
//! a theme is the light or dark mode here ([`ThemeMode`]) and a look what a palette was made from.
//!
//! A theme says any colour it likes; a text is readable all the same (REQ-446). Two things are done for that, both in
//! [`Ground::of`] and [`crate::glass`]. The background decides whether texts on it are dark or light, whatever side of the
//! theme it was written on. And one so near the middle that neither would do is moved away from it, just as far as needed.

use ft_actions_core::tools::Rgb;

use crate::glass;
use crate::palette::{self, Shade};
use crate::prefs::{Accent, Prefs, ThemeMode};

/// The longest id, as a theme's file has it.
const MAX_ID: usize = 64;

/// 外观主题 as the preferences hold it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum SkinChoice {
    /// 默认: the program's own look.
    #[default]
    Default,
    /// An installed one.
    Installed(SkinId),
    /// 我的图片: the person's own pictures (REQ-447).
    Own,
}

/// The id of an installed theme, which is also its folder's name: 1 to 64 of `a-z`, `0-9` and `-`, a letter first. That
/// makes it one name in one folder; whether it is a theme's is told by the file there, whose own rule is stricter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SkinId(Box<str>);

impl SkinId {
    pub fn new(id: &str) -> Option<SkinId> {
        let ok = id.len() <= MAX_ID && id.starts_with(|c: char| c.is_ascii_lowercase()) && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
        ok.then(|| SkinId(id.into()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// The colours a theme gives for one mode; one it leaves out is the program's own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Colours {
    pub background: Option<Rgb>,
    pub text: Option<Rgb>,
    pub secondary: Option<Rgb>,
    pub accent: Option<Rgb>,
    pub border: Option<Rgb>,
    pub warning: Option<Rgb>,
    /// It has pictures, which lie under the texts ([`glass::Veil`]).
    pub pictured: bool,
}

/// A theme's colours.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Skin {
    pub light: Option<Colours>,
    pub dark: Option<Colours>,
}

impl Skin {
    /// The side for `shade` and its colours; the one there is when there is only one (REQ-443).
    pub fn side(&self, shade: Shade) -> Option<(Shade, Colours)> {
        let light = self.light.map(|c| (Shade::Light, c));
        let dark = self.dark.map(|c| (Shade::Dark, c));
        match shade {
            Shade::Light => light.or(dark),
            Shade::Dark => dark.or(light),
        }
    }
}

/// What the colours are drawn on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ground {
    /// Light has dark texts on it, dark has light ones.
    pub shade: Shade,
    /// The background as it is drawn.
    pub colour: Rgb,
    /// What the accent is measured against: the program's own background itself, or a theme's with a control and the
    /// pointer on it.
    pub hardest: Rgb,
    /// The background is a theme's.
    pub(crate) own: bool,
}

impl Ground {
    /// The program's own for a shade.
    pub fn plain(shade: Shade) -> Ground {
        let colour = palette::background(shade);
        Ground { shade, colour, hardest: colour, own: false }
    }

    /// The one under `skin` in this mode, on a system that is, or is not, dark.
    pub fn of(mode: ThemeMode, system_dark: bool, skin: Option<&Skin>) -> Ground {
        let shade = palette::shade(mode, system_dark);
        let Some((side, colours)) = skin.and_then(|s| s.side(shade)) else { return Ground::plain(shade) };
        let Some(background) = colours.background else { return Ground::plain(side) };
        let shade = if palette::on(background) == palette::ink(Shade::Light) { Shade::Light } else { Shade::Dark };
        let colour = glass::settled(shade, background);
        Ground { shade, colour, hardest: glass::hardest_solid(shade, colour), own: true }
    }
}

/// The accent in force: the person's own when they chose one, else the theme's, else the one the preferences start with
/// (REQ-413).
pub fn accent(prefs: &Prefs, system_dark: bool, skin: Option<&Skin>) -> Accent {
    let given = || skin?.side(palette::shade(prefs.theme, system_dark))?.1.accent;
    match (prefs.own_accent, given()) {
        (false, Some(c)) => Accent::Custom(c),
        _ => prefs.accent,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prefs::Preset;

    #[test]
    fn an_id_is_one_folder_name() {
        for ok in ["sakura", "a", "night-city-2", &"a".repeat(64)] {
            assert_eq!(SkinId::new(ok).map(|i| i.as_str().to_owned()).as_deref(), Some(ok));
        }
        for bad in ["", ".", "..", "a/b", r"a\b", "C:", "Sakura", "2a", "-a", "a b", "樱花", &"a".repeat(65)] {
            assert_eq!(SkinId::new(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn a_theme_of_one_side_is_used_in_both_modes() {
        let c = Colours { text: Some(Rgb(1, 2, 3)), ..Colours::default() };
        for (skin, side) in [(Skin { light: Some(c), dark: None }, Shade::Light), (Skin { light: None, dark: Some(c) }, Shade::Dark)] {
            for shade in [Shade::Light, Shade::Dark] {
                assert_eq!(skin.side(shade), Some((side, c)));
            }
        }
        assert_eq!(Skin::default().side(Shade::Light), None);
    }

    /// The background says whether texts are dark, not the side it was written on.
    #[test]
    fn a_dark_background_on_the_light_side_is_dark() {
        let night = Skin { light: Some(Colours { background: Some(Rgb(0x15, 0x12, 0x2E)), ..Colours::default() }), dark: None };
        let g = Ground::of(ThemeMode::Light, false, Some(&night));
        assert_eq!((g.shade, g.colour), (Shade::Dark, Rgb(0x15, 0x12, 0x2E)), "and it is drawn as written");
    }

    #[test]
    fn the_persons_own_accent_goes_first() {
        let theirs = Rgb(0xB3, 0x32, 0x6B);
        let skin = Skin { light: Some(Colours { accent: Some(theirs), ..Colours::default() }), dark: None };
        let mut p = Prefs { theme: ThemeMode::Light, ..Prefs::default() };
        assert_eq!(accent(&p, false, Some(&skin)), Accent::Custom(theirs));
        assert_eq!(accent(&p, false, None), p.accent);
        assert_eq!(accent(&p, false, Some(&Skin { light: Some(Colours::default()), dark: None })), p.accent, "the theme gives none");
        // Blue is what the preferences start with, and can be chosen all the same.
        p.own_accent = true;
        assert_eq!(accent(&p, false, Some(&skin)), Accent::Preset(Preset::Blue));
    }
}
