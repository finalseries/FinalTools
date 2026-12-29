//! The colours drawn (REQ-412, REQ-413): the palette for a theme mode, an accent and what the system asks for, and
//! the contrast arithmetic that keeps text at 4.5:1 or more (B6). Integers only: the luminance of each channel is a
//! table, and a ratio is compared by cross-multiplying, so a result never depends on floating point.

use ft_common::{tr, trf};
use ft_actions_core::tools::Rgb;

use crate::fields::quoted;
use crate::prefs::{Accent, Preset, ThemeMode};
use crate::skin::{Ground, Skin};

/// The system colours a high-contrast theme asks for (B7), as 01 maps them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SystemColours {
    pub window: Rgb,
    pub window_text: Rgb,
    pub gray_text: Rgb,
    pub highlight: Rgb,
    pub highlight_text: Rgb,
}

/// What the program takes from the system, read at the edge (`theme::system`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct System {
    /// The system's app mode is dark (B5).
    pub dark: bool,
    /// `Some` while a high-contrast theme is on (B7).
    pub high_contrast: Option<SystemColours>,
    /// The system draws see-through windows: its transparency effects are on and it can blur what lies behind one.
    pub transparency: bool,
}

/// What a window's ground is made of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Material {
    /// What lies behind the window shows through, blurred ([`crate::glass`]).
    Glass,
    /// One opaque colour: the system's transparency effects are off, or a high-contrast theme is on.
    Solid,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shade {
    Light,
    Dark,
}

/// Which colours the palette was made from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    Shaded(Shade),
    /// The system's colours; the theme mode and the accent wait (REQ-413).
    HighContrast,
}

/// The nine roles 01 draws with, the colour of disabled items (R3), and the look they came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Palette {
    pub look: Look,
    pub material: Material,
    /// What the glass is tinted with when it is an 外观主题's background; `None` for the program's own.
    pub tint: Option<Rgb>,
    /// Texts lie on an 外观主题's pictures as well ([`crate::glass::Veil`]).
    pub pictured: bool,
    pub background: Rgb,
    pub text: Rgb,
    pub secondary: Rgb,
    /// Matched characters on an unselected row, and the settings window's selection marks.
    pub mark: Rgb,
    pub selected_background: Rgb,
    pub selected_text: Rgb,
    pub border: Rgb,
    pub placeholder: Rgb,
    pub warning: Rgb,
    /// Disabled items only (`ODS_DISABLED` menu items): `secondary` in the two shades, `gray_text` under high
    /// contrast, which Microsoft reserves for disabled content (R3). Not one of 01's nine roles.
    pub disabled: Rgb,
}

impl Palette {
    /// The palette for the preferences on this system: high contrast first, then the theme mode's shade with the
    /// accent adjusted against that shade's background.
    ///
    /// High contrast, under Q14 (a): background and `placeholder` are `window`; text, `secondary`, mark, border and
    /// warning are `window_text`; the selection is `highlight` / `highlight_text`; `disabled` is `gray_text`. A system
    /// pair that falls short of 4.5:1 is used as it is, never adjusted (REQ-413: the system's colours).
    pub fn resolve(mode: ThemeMode, accent: Accent, system: System) -> Palette {
        Palette::resolve_in(mode, accent, system, None)
    }

    /// The same under an 外观主题, `accent` being the one in force ([`crate::skin::accent`]). The theme's colours are
    /// adjusted as an accent is, against the hardest ground a text of its lies on (REQ-446); high contrast goes before it.
    pub fn resolve_in(mode: ThemeMode, accent: Accent, system: System, skin: Option<&Skin>) -> Palette {
        if let Some(c) = system.high_contrast {
            return Palette {
                look: Look::HighContrast,
                material: Material::Solid,
                tint: None,
                pictured: false,
                background: c.window,
                text: c.window_text,
                secondary: c.window_text,
                mark: c.window_text,
                selected_background: c.highlight,
                selected_text: c.highlight_text,
                border: c.window_text,
                placeholder: c.window,
                warning: c.window_text,
                disabled: c.gray_text,
            };
        }
        let ground = Ground::of(mode, system.dark, skin);
        let b = base(ground.shade);
        let a = accent_on(accent, ground).drawn;
        let plain = Palette {
            look: Look::Shaded(ground.shade),
            material: if system.transparency { Material::Glass } else { Material::Solid },
            tint: None,
            pictured: false,
            background: b.background,
            text: b.text,
            secondary: b.secondary,
            mark: a,
            selected_background: a,
            selected_text: on(a),
            border: b.border,
            placeholder: b.placeholder,
            warning: b.warning,
            disabled: b.secondary,
        };
        let Some((_, own)) = skin.and_then(|s| s.side(shade(mode, system.dark))) else { return plain };
        let ink = ink(ground.shade);
        let hardest = crate::glass::hardest_solid(ground.shade, ground.colour);
        // The program's own colour on its own background is as it always was.
        let read = |own: Option<Rgb>, usual: Rgb| match own {
            None if !ground.own => usual,
            c => adjust_to(c.unwrap_or(usual), hardest, ink),
        };
        let secondary = read(own.secondary, b.secondary);
        Palette {
            tint: ground.own.then_some(ground.colour),
            pictured: own.pictured,
            background: ground.colour,
            text: read(own.text, b.text),
            secondary,
            border: own.border.unwrap_or(b.border),
            // What is not there yet stands out from the background as the program's own does.
            placeholder: if ground.own { blend(ground.colour, ink, 64) } else { b.placeholder },
            warning: read(own.warning, b.warning),
            disabled: secondary,
            ..plain
        }
    }
}

/// The shade a theme mode gives on a system that is, or is not, dark.
pub fn shade(mode: ThemeMode, system_dark: bool) -> Shade {
    match mode {
        ThemeMode::Light => Shade::Light,
        ThemeMode::Dark => Shade::Dark,
        ThemeMode::System if system_dark => Shade::Dark,
        ThemeMode::System => Shade::Light,
    }
}

/// 01's six fixed roles for a shade, moved here from `theme.rs` unchanged.
struct Base {
    background: Rgb,
    text: Rgb,
    secondary: Rgb,
    border: Rgb,
    placeholder: Rgb,
    warning: Rgb,
}

const fn base(shade: Shade) -> Base {
    match shade {
        Shade::Light => Base {
            background: Rgb(0xFF, 0xFF, 0xFF),
            text: Rgb(0x1A, 0x1A, 0x1A),
            secondary: Rgb(0x60, 0x60, 0x60),
            border: Rgb(0xC8, 0xC8, 0xC8),
            placeholder: Rgb(0xC0, 0xC0, 0xC0),
            warning: Rgb(0xB0, 0x30, 0x20),
        },
        Shade::Dark => Base {
            background: Rgb(0x20, 0x20, 0x20),
            text: Rgb(0xF2, 0xF2, 0xF2),
            secondary: Rgb(0xA8, 0xA8, 0xA8),
            border: Rgb(0x50, 0x50, 0x50),
            placeholder: Rgb(0x6A, 0x6A, 0x6A),
            warning: Rgb(0xFF, 0x99, 0x80),
        },
    }
}

/// An accent for one shade: the colour chosen and the colour drawn, equal unless it was adjusted (REQ-413).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AccentUse {
    pub chosen: Rgb,
    pub drawn: Rgb,
}

impl AccentUse {
    pub fn adjusted(self) -> bool {
        self.chosen != self.drawn
    }
}

/// The accent chosen for a shade, and the colour drawn for it on that shade's background.
pub fn accent_use(accent: Accent, shade: Shade) -> AccentUse {
    accent_on(accent, Ground::plain(shade))
}

/// The same on the ground it is drawn on.
pub fn accent_on(accent: Accent, ground: Ground) -> AccentUse {
    let chosen = match accent {
        Accent::Preset(p) => preset_colour(p, ground.shade),
        Accent::Custom(c) => c,
    };
    AccentUse { chosen, drawn: adjust_to(chosen, ground.hardest, ink(ground.shade)) }
}

/// What the texts of a shade tend to: black on light, white on dark.
pub(crate) fn ink(shade: Shade) -> Rgb {
    match shade {
        Shade::Light => BLACK,
        Shade::Dark => WHITE,
    }
}

/// A preset's colour in a shade. Every preset meets 4.5:1 on its shade's background unadjusted (a unit test).
pub fn preset_colour(p: Preset, shade: Shade) -> Rgb {
    let (light, dark) = match p {
        Preset::Blue => (Rgb(0x00, 0x5F, 0xB8), Rgb(0x60, 0xCD, 0xFF)),
        Preset::Teal => (Rgb(0x00, 0x75, 0x7A), Rgb(0x4C, 0xD3, 0xD0)),
        Preset::Green => (Rgb(0x10, 0x7C, 0x10), Rgb(0x6C, 0xCB, 0x5F)),
        Preset::Purple => (Rgb(0x72, 0x3C, 0xC4), Rgb(0xC1, 0xA4, 0xFF)),
        Preset::Pink => (Rgb(0xB3, 0x2E, 0x6E), Rgb(0xFF, 0x90, 0xC2)),
        Preset::Red => (Rgb(0xC4, 0x2B, 0x1C), Rgb(0xFF, 0x8A, 0x80)),
        Preset::Orange => (Rgb(0xA8, 0x4E, 0x00), Rgb(0xFF, 0xA6, 0x52)),
        Preset::Graphite => (Rgb(0x52, 0x5C, 0x66), Rgb(0xB3, 0xBC, 0xC5)),
    };
    match shade {
        Shade::Light => light,
        Shade::Dark => dark,
    }
}

/// The shade's background, the colour every accent is measured against.
pub fn background(shade: Shade) -> Rgb {
    base(shade).background
}

/// `round(1e9 × linear(c / 255))` for each channel value (B6's definition), written out.
pub const LIN: [u32; 256] = [
    0, 303527, 607054, 910581, 1214108, 1517635, 1821162, 2124689,
    2428216, 2731743, 3035270, 3346536, 3676507, 4024717, 4391442, 4776953,
    5181517, 5605392, 6048833, 6512091, 6995410, 7499032, 8023193, 8568126,
    9134059, 9721217, 10329823, 10960094, 11612245, 12286488, 12983032, 13702083,
    14443844, 15208514, 15996293, 16807376, 17641954, 18500220, 19382361, 20288563,
    21219010, 22173885, 23153366, 24157632, 25186860, 26241222, 27320892, 28426040,
    29556834, 30713444, 31896033, 33104767, 34339807, 35601315, 36889450, 38204372,
    39546235, 40915197, 42311411, 43735029, 45186204, 46665086, 48171824, 49706566,
    51269458, 52860647, 54480276, 56128490, 57805430, 59511238, 61246054, 63010018,
    64803267, 66625939, 68478170, 70360096, 72271851, 74213568, 76185381, 78187422,
    80219820, 82282707, 84376212, 86500462, 88655586, 90841711, 93058963, 95307467,
    97587347, 99898728, 102241733, 104616484, 107023103, 109461711, 111932428, 114435374,
    116970668, 119538428, 122138772, 124771818, 127437680, 130136477, 132868322, 135633330,
    138431615, 141263291, 144128471, 147027266, 149959790, 152926152, 155926464, 158960835,
    162029376, 165132195, 168269400, 171441101, 174647404, 177888416, 181164244, 184474995,
    187820772, 191201683, 194617830, 198069320, 201556254, 205078736, 208636870, 212230757,
    215860500, 219526200, 223227957, 226965874, 230740049, 234550582, 238397574, 242281122,
    246201327, 250158285, 254152094, 258182853, 262250658, 266355605, 270497791, 274677312,
    278894263, 283148740, 287440838, 291770650, 296138271, 300543794, 304987314, 309468923,
    313988713, 318546778, 323143209, 327778098, 332451536, 337163615, 341914425, 346704056,
    351532600, 356400144, 361306780, 366252596, 371237680, 376262123, 381326011, 386429434,
    391572478, 396755231, 401977780, 407240212, 412542613, 417885071, 423267670, 428690497,
    434153636, 439657174, 445201195, 450785783, 456411023, 462077000, 467783796, 473531496,
    479320183, 485149940, 491020850, 496932995, 502886458, 508881321, 514917665, 520995573,
    527115126, 533276404, 539479489, 545724461, 552011402, 558340390, 564711506, 571124829,
    577580440, 584078418, 590618841, 597201788, 603827339, 610495571, 617206562, 623960392,
    630757136, 637596874, 644479682, 651405637, 658374817, 665387298, 672443157, 679542470,
    686685312, 693871761, 701101892, 708375780, 715693501, 723055129, 730460740, 737910409,
    745404210, 752942217, 760524505, 768151147, 775822218, 783537792, 791297940, 799102738,
    806952258, 814846572, 822785754, 830769877, 838799012, 846873232, 854992608, 863157213,
    871367119, 879622397, 887923118, 896269353, 904661174, 913098652, 921581856, 930110858,
    938685728, 947306537, 955973353, 964686248, 973445290, 982250550, 991102097, 1000000000,
];

/// Relative luminance times 1e13: `2126·LIN[r] + 7152·LIN[g] + 722·LIN[b]`.
pub fn luminance(c: Rgb) -> u64 {
    let l = |v: u8| u64::from(LIN[usize::from(v)]);
    2126 * l(c.0) + 7152 * l(c.1) + 722 * l(c.2)
}

/// Luminance 1 on the scale of [`luminance`].
const S: u64 = 10_000_000_000_000;
/// B6's 0.05 on that scale.
const FLARE: u64 = S / 20;
const BLACK: Rgb = Rgb(0, 0, 0);
const WHITE: Rgb = Rgb(0xFF, 0xFF, 0xFF);

/// The two luminances plus the flare, the higher first.
fn lit(a: Rgb, b: Rgb) -> (u128, u128) {
    let (x, y) = (luminance(a), luminance(b));
    let (hi, lo) = if x >= y { (x, y) } else { (y, x) };
    (u128::from(hi + FLARE), u128::from(lo + FLARE))
}

/// Whether text in `fore` on `back` reaches 4.5:1: `2·(hi + S/20) ≥ 9·(lo + S/20)`, in u128.
pub fn meets_text(fore: Rgb, back: Rgb) -> bool {
    let (hi, lo) = lit(fore, back);
    2 * hi >= 9 * lo
}

/// The contrast ratio times 1000, rounded down: for test output and the hand checks, never a decision.
pub fn contrast_milli(a: Rgb, b: Rgb) -> u32 {
    let (hi, lo) = lit(a, b);
    // At most 21,000: no ratio exceeds 21.
    u32::try_from(hi * 1000 / lo).unwrap_or(u32::MAX)
}

/// Black or white, whichever reaches the more contrast on `back` (black on a tie).
fn extreme(back: Rgb) -> Rgb {
    let yb = u128::from(luminance(back) + FLARE);
    if yb * yb >= u128::from(FLARE) * u128::from(S + FLARE) {
        BLACK
    } else {
        WHITE
    }
}

/// Each channel moved toward `toward` by `t`/256, rounded half up: monotone in `t`, exact at 0 and 256.
pub(crate) fn blend(c: Rgb, toward: Rgb, t: u32) -> Rgb {
    let f = |c: u8, e: u8| -> u8 {
        let (c, e) = (u32::from(c), u32::from(e));
        let moved = if e >= c { c + ((e - c) * t + 128) / 256 } else { c - ((c - e) * t + 128) / 256 };
        // Between c and e, so a byte.
        u8::try_from(moved).unwrap_or(u8::MAX)
    };
    Rgb(f(c.0, toward.0), f(c.1, toward.1), f(c.2, toward.2))
}

/// The colour to draw for `colour` as text on `background`: `colour` itself when it reaches 4.5:1, else the least
/// blend toward black or white (whichever `background` favours) that does. Idempotent.
pub fn adjust(colour: Rgb, background: Rgb) -> Rgb {
    if meets_text(colour, background) {
        return colour;
    }
    adjust_to(colour, background, extreme(background))
}

/// The colour to draw for `colour` as text on `background` and on every ground beyond it, away from `ink` (black or
/// white): on `ink`'s side of the background, and 4.5:1 or more from it. The least blend toward `ink` that is both.
/// `ink` itself has to reach 4.5:1 there, as the one `background` favours does.
pub(crate) fn adjust_to(colour: Rgb, background: Rgb, ink: Rgb) -> Rgb {
    blend(colour, ink, least_t(colour, background, ink))
}

/// The least blend toward `e` that brings `colour` to 4.5:1 on its side of `background`; 0 when `colour` already is
/// there.
fn least_t(colour: Rgb, background: Rgb, e: Rgb) -> u32 {
    let yb = luminance(background);
    let ok = |t: u32| {
        let x = blend(colour, e, t);
        let side = if e == BLACK { luminance(x) <= yb } else { luminance(x) >= yb };
        side && meets_text(x, background)
    };
    if ok(0) {
        return 0;
    }
    // `ok(256)` holds: `e` reaches 4.5:1. (Black's contrast times white's is 21 for any colour, so the better one of the
    // two reaches √21 > 4.5.) Binary search for the least `t` that holds.
    let (mut lo, mut hi) = (0u32, 256u32);
    while hi - lo > 1 {
        let mid = (lo + hi) / 2;
        if ok(mid) {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    hi
}

/// Black or white, whichever has the more contrast on `fill`: at least √21 ≈ 4.58:1.
pub fn on(fill: Rgb) -> Rgb {
    extreme(fill)
}

/// Why a typed colour was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BadColour {
    Empty,
    NotColour,
}

/// The 自定义颜色 field's text: six hex digits with or without `#`, full-width forms folded, white space around
/// trimmed.
pub fn parse_colour_text(text: &str) -> Result<Rgb, BadColour> {
    let t: String = text.trim().chars().map(half_width).collect();
    if t.is_empty() {
        return Err(BadColour::Empty);
    }
    let digits = t.strip_prefix('#').unwrap_or(&t);
    if digits.len() != 6 || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(BadColour::NotColour);
    }
    let byte = |i: usize| u8::from_str_radix(&digits[i..i + 2], 16).map_err(|_| BadColour::NotColour);
    Ok(Rgb(byte(0)?, byte(2)?, byte(4)?))
}

/// The full-width digits, letters A to F and number sign as their ASCII forms; any other character as it is.
fn half_width(c: char) -> char {
    let shifted = |from: char, to: u8| {
        let offset = u32::from(c) - u32::from(from);
        char::from(to + u8::try_from(offset).unwrap_or(0))
    };
    match c {
        '\u{FF10}'..='\u{FF19}' => shifted('\u{FF10}', b'0'),
        '\u{FF21}'..='\u{FF26}' => shifted('\u{FF21}', b'A'),
        '\u{FF41}'..='\u{FF46}' => shifted('\u{FF41}', b'a'),
        '\u{FF03}' => '#',
        other => other,
    }
}

/// The line beside the field after a refusal (the sketch's 3.3).
pub fn colour_refusal_text(text: &str, why: BadColour) -> String {
    match why {
        BadColour::Empty => tr!("不能为空，请填 #RRGGBB 形式的颜色", "Enter a color in the format #RRGGBB").to_string(),
        BadColour::NotColour => trf!("「{}」不是颜色，请填 #RRGGBB 形式的颜色", "“{}” isn’t a color. Enter a color in the format #RRGGBB", quoted(text)),
    }
}

/// The note when the drawn colour differs from the chosen one (Q3 a): `为保证文字清晰，实际使用 #767676。`
pub fn adjusted_note(drawn: Rgb) -> String {
    trf!("为保证文字清晰，实际使用 {}。", "To keep text readable, {} is used instead.", drawn.hex())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prefs::{decode, encode, Prefs};

    const LIGHT_BG: Rgb = Rgb(0xFF, 0xFF, 0xFF);
    const DARK_BG: Rgb = Rgb(0x20, 0x20, 0x20);

    /// B6's formula in f64: the reference the integer model is checked against, in the tests only.
    fn lin_f64(c: u8) -> f64 {
        let s = f64::from(c) / 255.0;
        if s <= 0.04045 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    }

    fn ratio_f64(a: Rgb, b: Rgb) -> f64 {
        let lum = |c: Rgb| 0.2126 * lin_f64(c.0) + 0.7152 * lin_f64(c.1) + 0.0722 * lin_f64(c.2);
        let (x, y) = (lum(a), lum(b));
        let (hi, lo) = if x > y { (x, y) } else { (y, x) };
        (hi + 0.05) / (lo + 0.05)
    }

    /// xorshift64*, seeded: the same pairs on every run.
    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 >> 12;
            self.0 ^= self.0 << 25;
            self.0 ^= self.0 >> 27;
            self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
        }

        fn colour(&mut self) -> Rgb {
            let v = self.next();
            Rgb((v >> 8) as u8, (v >> 16) as u8, (v >> 24) as u8)
        }
    }

    /// Everything 10.1 asks of one adjustment: 4.5 reached, idempotent, one step less falls short, and the integer
    /// model agrees with f64 on both.
    fn check_adjust(c: Rgb, bg: Rgb) {
        let t = least_t(c, bg, extreme(bg));
        let a = adjust(c, bg);
        assert!(meets_text(a, bg), "{} on {}: {}", c.hex(), bg.hex(), a.hex());
        assert_eq!(adjust(a, bg), a, "idempotent: {} on {}", c.hex(), bg.hex());
        assert_eq!(meets_text(a, bg), ratio_f64(a, bg) >= 4.5, "integer and f64: {} on {}", a.hex(), bg.hex());
        if t == 0 {
            assert_eq!(a, c);
        } else {
            let less = blend(c, extreme(bg), t - 1);
            let side_ok = if extreme(bg) == BLACK { luminance(less) <= luminance(bg) } else { luminance(less) >= luminance(bg) };
            assert!(!(side_ok && meets_text(less, bg)), "t - 1 would do: {} on {}", c.hex(), bg.hex());
            assert_eq!(meets_text(less, bg), ratio_f64(less, bg) >= 4.5, "integer and f64: {} on {}", less.hex(), bg.hex());
        }
    }

    #[test]
    fn every_preset_meets_4_5_unadjusted_in_both_shades() {
        for p in Preset::ALL {
            for sh in [Shade::Light, Shade::Dark] {
                let u = accent_use(Accent::Preset(p), sh);
                assert!(!u.adjusted(), "{} {sh:?}", p.name());
                assert!(meets_text(u.chosen, background(sh)), "{} {sh:?}", p.name());
                assert!(meets_text(on(u.drawn), u.drawn), "on({}) {sh:?}", p.name());
            }
        }
        assert_eq!(preset_colour(Preset::Blue, Shade::Light), Rgb(0x00, 0x5F, 0xB8), "01's blue");
        assert_eq!(preset_colour(Preset::Blue, Shade::Dark), Rgb(0x60, 0xCD, 0xFF), "01's blue");
    }

    #[test]
    fn k404_exact_values() {
        assert_eq!(adjust(Rgb(0xFF, 0xFF, 0xFF), LIGHT_BG).hex(), "#767676");
        assert_eq!(adjust(Rgb(0, 0, 0), DARK_BG).hex(), "#878787");
        let light = Palette::resolve(ThemeMode::Light, Accent::Custom(Rgb(0xFF, 0xFF, 0xFF)), System { dark: false, high_contrast: None, transparency: false });
        assert_eq!(light.mark.hex(), "#767676");
        assert_eq!(light.selected_background.hex(), "#767676");
        assert!(meets_text(light.selected_text, light.selected_background));
        let dark = Palette::resolve(ThemeMode::Dark, Accent::Custom(Rgb(0, 0, 0)), System { dark: false, high_contrast: None, transparency: false });
        assert_eq!(dark.mark.hex(), "#878787");
        assert!(accent_use(Accent::Custom(Rgb(0, 0, 0)), Shade::Dark).adjusted());
    }

    #[test]
    fn a_grid_of_4096_colours_on_both_backgrounds() {
        let steps: Vec<u8> = (0..16u8).map(|i| i * 17).collect();
        for bg in [LIGHT_BG, DARK_BG] {
            for &r in &steps {
                for &g in &steps {
                    for &b in &steps {
                        check_adjust(Rgb(r, g, b), bg);
                    }
                }
            }
        }
    }

    #[test]
    fn twenty_thousand_seeded_pairs() {
        let mut rng = Rng(0x0F70_4202_6000);
        for _ in 0..20_000 {
            let (c, bg) = (rng.colour(), rng.colour());
            check_adjust(c, bg);
            assert!(meets_text(on(c), c), "on({})", c.hex());
        }
    }

    #[test]
    fn lin_is_the_formula() {
        for c in 0..=255u8 {
            let want = (lin_f64(c) * 1e9).round();
            let got = f64::from(LIN[usize::from(c)]);
            assert!((got - want).abs() <= 1.0, "LIN[{c}] = {got}, formula {want}");
        }
        assert_eq!(luminance(WHITE), S);
        assert_eq!(luminance(BLACK), 0);
        assert_eq!(contrast_milli(BLACK, WHITE), 21_000);
        assert_eq!(on(WHITE), BLACK);
        assert_eq!(on(BLACK), WHITE);
    }

    fn colours() -> SystemColours {
        SystemColours {
            window: Rgb(0xFF, 0xFF, 0xFF),
            window_text: Rgb(0, 0, 0),
            gray_text: Rgb(0x60, 0x60, 0x60),
            highlight: Rgb(0x00, 0x78, 0xD7),
            highlight_text: Rgb(0xFF, 0xFF, 0xFF),
        }
    }

    #[test]
    fn high_contrast_takes_the_single_pair_and_ignores_the_preferences() {
        let c = colours();
        let hc = System { dark: true, high_contrast: Some(c), transparency: false };
        let p = Palette::resolve(ThemeMode::Dark, Accent::Custom(Rgb(0x12, 0x34, 0x56)), hc);
        assert_eq!(p.look, Look::HighContrast);
        assert_eq!(p.background, c.window);
        assert_eq!(p.placeholder, c.window);
        for role in [p.text, p.secondary, p.mark, p.border, p.warning] {
            assert_eq!(role, c.window_text);
        }
        assert_eq!((p.selected_background, p.selected_text), (c.highlight, c.highlight_text));
        assert_eq!(p.disabled, c.gray_text);
        for mode in [ThemeMode::System, ThemeMode::Light, ThemeMode::Dark] {
            for accent in [Accent::Preset(Preset::Green), Accent::Custom(Rgb(0xFF, 0xFF, 0xFF))] {
                assert_eq!(Palette::resolve(mode, accent, hc), p, "mode and accent are not read");
            }
        }
        // A system pair below 4.5 is used as it is.
        let weak = SystemColours { window: Rgb(0x80, 0x80, 0x80), window_text: Rgb(0x90, 0x90, 0x90), ..c };
        let w = Palette::resolve(ThemeMode::Light, Accent::Preset(Preset::Blue), System { dark: false, high_contrast: Some(weak), transparency: false });
        assert!(!meets_text(w.text, w.background));
        assert_eq!((w.text, w.background), (weak.window_text, weak.window));
    }

    #[test]
    fn the_mode_and_the_system() {
        let sys = |dark| System { dark, high_contrast: None, transparency: false };
        let blue = Accent::Preset(Preset::Blue);
        assert_eq!(Palette::resolve(ThemeMode::System, blue, sys(true)).look, Look::Shaded(Shade::Dark));
        assert_eq!(Palette::resolve(ThemeMode::System, blue, sys(false)).look, Look::Shaded(Shade::Light));
        for dark in [false, true] {
            assert_eq!(Palette::resolve(ThemeMode::Light, blue, sys(dark)).look, Look::Shaded(Shade::Light));
            assert_eq!(Palette::resolve(ThemeMode::Dark, blue, sys(dark)).look, Look::Shaded(Shade::Dark));
        }
        let d = Palette::resolve(ThemeMode::Dark, blue, sys(false));
        assert_eq!(d.background, DARK_BG);
        assert_eq!(d.text, Rgb(0xF2, 0xF2, 0xF2));
        assert_eq!(d.disabled, d.secondary);
        assert_eq!(d.mark, Rgb(0x60, 0xCD, 0xFF));
        assert_eq!(d.selected_background, d.mark, "Q1 (a): the solid accent");
        assert_eq!(d.selected_text, on(d.mark));
        // Every fixed text pair reaches 4.5 in both shades.
        for mode in [ThemeMode::Light, ThemeMode::Dark] {
            let p = Palette::resolve(mode, blue, sys(false));
            for fore in [p.text, p.secondary, p.warning, p.mark] {
                assert!(meets_text(fore, p.background), "{mode:?} {}", fore.hex());
            }
            assert!(meets_text(p.text, p.placeholder), "the chip, {mode:?}");
        }
    }

    #[test]
    fn the_colour_field_parses_and_refuses() {
        let c = Ok(Rgb(0x3A, 0x7B, 0xD5));
        for good in ["#3A7BD5", "3a7bd5", "#3a7bD5", "  #3A7BD5 ", "\u{3000}3A7BD5\u{A0}", "\u{FF03}\u{FF13}\u{FF21}\u{FF17}\u{FF42}\u{FF44}\u{FF15}"] {
            assert_eq!(parse_colour_text(good), c, "{good:?}");
        }
        for empty in ["", "   ", "\u{3000}"] {
            assert_eq!(parse_colour_text(empty), Err(BadColour::Empty), "{empty:?}");
        }
        for bad in ["abc", "#3A7BD", "#3A7BD5F", "##3A7BD5", "#GGGGGG", "3A 7B D5", "#+1+2+3", "蓝色"] {
            assert_eq!(parse_colour_text(bad), Err(BadColour::NotColour), "{bad:?}");
        }
        assert_eq!(colour_refusal_text("", BadColour::Empty), "不能为空，请填 #RRGGBB 形式的颜色");
        assert_eq!(colour_refusal_text(" abc ", BadColour::NotColour), "「abc」不是颜色，请填 #RRGGBB 形式的颜色");
        assert_eq!(colour_refusal_text("0123456789AB", BadColour::NotColour), "「0123456789…」不是颜色，请填 #RRGGBB 形式的颜色");
        assert_eq!(adjusted_note(Rgb(0x76, 0x76, 0x76)), "为保证文字清晰，实际使用 #767676。");
    }

    #[test]
    fn the_eight_preset_names_round_trip() {
        for p in Preset::ALL {
            let prefs = Prefs { accent: Accent::Preset(p), ..Prefs::default() };
            let text = encode(&prefs);
            assert!(text.contains(&format!(r#""preset": "{}""#, p.name())), "{text}");
            assert_eq!(decode(&text).map(|d| d.accent), Ok(Accent::Preset(p)));
            assert_eq!(Preset::from_name(p.name()), Some(p));
        }
        assert_eq!(Preset::from_name("mauve"), None);
        assert!(encode(&Prefs::default()).contains(r#""preset": "blue""#));
    }
}
