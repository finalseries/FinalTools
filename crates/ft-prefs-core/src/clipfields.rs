//! The settings window's fields for 02's settings (REQ-428): how each number is read, shown and refused, the one
//! edit a field makes, and the hold of a reset group (the owner's ruling on PR 1, left to PR 9).
//!
//! The ranges are 02's own (`ClipSettings::MAX_ITEMS` and the rest): there is no second copy of them. The sizes are
//! kept in bytes, as 02 keeps them; a size field takes an integer with an optional unit and shows the value exactly.

use std::ops::RangeInclusive;

use ft_clip_core::settings::{ClipSettings, TakeMode, MB};
use ft_common::lang::Text;
use ft_common::{tr, trf};

use crate::fields::quoted;

const KB: u64 = 1024;
const GB: u64 = 1024 * MB;

/// A number field of the 剪贴板历史 page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClipField {
    MaxItems,
    RetentionDays,
    TextLimit,
    ImageLimit,
    ImageTotal,
    FileListLimit,
}

impl ClipField {
    pub const ALL: [ClipField; 6] =
        [ClipField::MaxItems, ClipField::RetentionDays, ClipField::TextLimit, ClipField::ImageLimit, ClipField::ImageTotal, ClipField::FileListLimit];

    pub fn label(self) -> &'static str {
        match self {
            ClipField::MaxItems => tr!("最大条数", "Maximum items"),
            ClipField::RetentionDays => tr!("保留天数", "Days to keep"),
            ClipField::TextLimit => tr!("单条文本上限", "Size limit for a single text item"),
            ClipField::ImageLimit => tr!("单张图片上限", "Size limit for a single image"),
            ClipField::ImageTotal => tr!("图片总量上限", "Total image limit"),
            ClipField::FileListLimit => tr!("文件列表项数上限", "Limit for items in a file list"),
        }
    }

    /// A size in bytes, read with a unit; the others are plain counts.
    pub fn is_size(self) -> bool {
        matches!(self, ClipField::TextLimit | ClipField::ImageLimit | ClipField::ImageTotal)
    }

    /// 02's range, widened to `u64`.
    pub fn range(self) -> RangeInclusive<u64> {
        let wide = |r: RangeInclusive<u32>| u64::from(*r.start())..=u64::from(*r.end());
        match self {
            ClipField::MaxItems => wide(ClipSettings::MAX_ITEMS),
            ClipField::RetentionDays => wide(ClipSettings::RETENTION_DAYS),
            ClipField::TextLimit => ClipSettings::TEXT_LIMIT,
            ClipField::ImageLimit => ClipSettings::IMAGE_LIMIT,
            ClipField::ImageTotal => ClipSettings::IMAGE_TOTAL,
            ClipField::FileListLimit => wide(ClipSettings::FILE_LIST_LIMIT),
        }
    }

    pub fn value(self, s: &ClipSettings) -> u64 {
        match self {
            ClipField::MaxItems => s.max_items.into(),
            ClipField::RetentionDays => s.retention_days.into(),
            ClipField::TextLimit => s.text_limit,
            ClipField::ImageLimit => s.image_limit,
            ClipField::ImageTotal => s.image_total,
            ClipField::FileListLimit => s.file_list_limit.into(),
        }
    }

    /// `s` with this field at `n`, which the caller has checked against [`ClipField::range`].
    pub fn with(self, s: &ClipSettings, n: u64) -> ClipSettings {
        let mut out = *s;
        let small = |n: u64| u32::try_from(n).unwrap_or(u32::MAX);
        match self {
            ClipField::MaxItems => out.max_items = small(n),
            ClipField::RetentionDays => out.retention_days = small(n),
            ClipField::TextLimit => out.text_limit = n,
            ClipField::ImageLimit => out.image_limit = n,
            ClipField::ImageTotal => out.image_total = n,
            ClipField::FileListLimit => out.file_list_limit = small(n),
        }
        out
    }

    /// The value as the field shows it: a count as digits; a size in the largest of MB, KB and B that holds it
    /// exactly, so the text read back is the same value.
    pub fn shown(self, s: &ClipSettings) -> String {
        let n = self.value(s);
        if self.is_size() { size_text(n) } else { n.to_string() }
    }

    /// What the field allows, as a line of its own.
    pub fn hint(self) -> String {
        let mut line = self.allowed();
        // The first letter alone: where it is Chinese this does nothing.
        if let Some(first) = line.get_mut(..1) {
            first.make_ascii_uppercase();
        }
        line
    }

    /// What the field allows, as the reason line says it.
    pub fn allowed(self) -> String {
        let r = self.range();
        match self {
            ClipField::MaxItems | ClipField::FileListLimit => trf!("请填 {}～{} 的整数", "enter a whole number from {} to {}", r.start(), r.end()),
            ClipField::RetentionDays => trf!("请填 {}～{} 的整数（天）", "enter a whole number of days from {} to {}", r.start(), r.end()),
            _ => trf!("请填 {}～{}，可带单位 B、KB、MB、GB，不带单位按 MB", "enter {} to {}; you can use B, KB, MB, or GB, and a number alone is in MB", size_text(*r.start()), size_text(*r.end())),
        }
    }
}

/// A size in the largest of MB, KB and B that holds it exactly.
pub fn size_text(n: u64) -> String {
    if n > 0 && n % MB == 0 {
        format!("{} MB", n / MB)
    } else if n > 0 && n % KB == 0 {
        format!("{} KB", n / KB)
    } else {
        format!("{n} B")
    }
}

/// A size for a readout: one decimal in the unit that suits it (`12.5 MB`, `830 B`).
pub fn readout_size(n: u64) -> String {
    if n >= GB {
        format!("{:.1} GB", n as f64 / GB as f64)
    } else if n >= MB {
        format!("{:.1} MB", n as f64 / MB as f64)
    } else if n >= KB {
        format!("{:.1} KB", n as f64 / KB as f64)
    } else {
        format!("{n} B")
    }
}

/// Why a field's text was refused (REQ-405).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BadNumber {
    Empty,
    /// Not an integer, or an unknown unit.
    NotNumber,
    OutOfRange,
}

/// Full-width digits, signs and letters as ASCII, as the 输入窗 page reads them.
fn half_width(c: char) -> char {
    match c {
        '０'..='９' | '＋' | '－' | 'Ａ'..='Ｚ' | 'ａ'..='ｚ' => char::from_u32(c as u32 - 0xFEE0).unwrap_or(c),
        other => other,
    }
}

/// The value in a field's text. White space at both ends is trimmed (U+00A0 and U+3000 included) and full-width
/// characters read as ASCII. A count is `[+]?digits`; a size is that, then optional white space and a unit (`B`,
/// `KB`, `MB` or `GB`, any case; none is MB). A minus sign with digits is out of range; more than twelve significant
/// digits is out of range, so nothing overflows.
pub fn parse(field: ClipField, text: &str) -> Result<u64, BadNumber> {
    let t: String = text.trim().chars().map(half_width).collect();
    if t.is_empty() {
        return Err(BadNumber::Empty);
    }
    let (negative, rest) = match t.as_bytes()[0] {
        b'+' => (false, &t[1..]),
        b'-' => (true, &t[1..]),
        _ => (false, &t[..]),
    };
    let end = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
    let (digits, unit) = rest.split_at(end);
    if digits.is_empty() {
        return Err(BadNumber::NotNumber);
    }
    let unit = unit.trim();
    let scale = match (field.is_size(), unit.to_ascii_uppercase().as_str()) {
        (_, "") if !field.is_size() => 1,
        (true, "") | (true, "MB") | (true, "M") => MB,
        (true, "B") => 1,
        (true, "KB") | (true, "K") => KB,
        (true, "GB") | (true, "G") => GB,
        _ => return Err(BadNumber::NotNumber),
    };
    if negative {
        return Err(BadNumber::OutOfRange);
    }
    let significant = digits.trim_start_matches('0');
    if significant.len() > 12 {
        return Err(BadNumber::OutOfRange);
    }
    let n: u64 = if significant.is_empty() { 0 } else { significant.parse().map_err(|_| BadNumber::NotNumber)? };
    n.checked_mul(scale).filter(|n| field.range().contains(n)).ok_or(BadNumber::OutOfRange)
}

/// The text beside the field after a refusal.
pub fn refusal_text(field: ClipField, text: &str, why: BadNumber) -> String {
    let allowed = field.allowed();
    match why {
        BadNumber::Empty => trf!("不能为空，{allowed}", "This can’t be empty; {allowed}"),
        BadNumber::NotNumber if field.is_size() => trf!("「{}」不是有效的大小，{allowed}", "“{}” isn’t a valid size; {allowed}", quoted(text)),
        BadNumber::NotNumber => trf!("「{}」不是整数，{allowed}", "“{}” isn’t a whole number; {allowed}", quoted(text)),
        BadNumber::OutOfRange => trf!("「{}」超出范围，{allowed}", "“{}” is out of range; {allowed}", quoted(text)),
    }
}

/// One change the 剪贴板历史 page makes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClipEdit {
    Record(bool),
    Number(ClipField, u64),
    DefaultTake(TakeMode),
    /// 按当前设置整理历史…: the stored settings, applied to the history without the hold.
    Tidy,
}

impl ClipEdit {
    /// The settings after the edit, from the stored ones.
    pub fn apply(self, s: &ClipSettings) -> ClipSettings {
        match self {
            ClipEdit::Record(on) => ClipSettings { record: on, ..*s },
            ClipEdit::Number(f, n) => f.with(s, n),
            ClipEdit::DefaultTake(t) => ClipSettings { default_take: t, ..*s },
            ClipEdit::Tidy => *s,
        }
    }
}

/// What the engine runs while a reset group is held: the stored settings with 最大条数, 保留天数 and 图片总量上限 at
/// their range maxima, so the reset removes nothing already recorded. Every other value is the stored one.
pub fn held(s: &ClipSettings) -> ClipSettings {
    crate::cliphold::Limits::MAX.on(*s)
}

/// The 默认取用动作 rows, in order.
pub const TAKE_MODES: [(TakeMode, Text); 2] =
    [(TakeMode::Paste, Text::new("粘贴", "Paste")), (TakeMode::CopyOnly, Text::new("仅复制", "Copy Only"))];

#[cfg(test)]
mod tests {
    use super::*;
    use ft_common::lang::{with, Lang};

    #[test]
    fn counts_read_as_the_launcher_page_reads_them() {
        assert_eq!(parse(ClipField::MaxItems, " ３ "), Ok(3));
        assert_eq!(parse(ClipField::MaxItems, "+10000"), Ok(10_000));
        assert_eq!(parse(ClipField::MaxItems, "10001"), Err(BadNumber::OutOfRange));
        assert_eq!(parse(ClipField::MaxItems, "0"), Err(BadNumber::OutOfRange));
        assert_eq!(parse(ClipField::MaxItems, "-3"), Err(BadNumber::OutOfRange));
        assert_eq!(parse(ClipField::MaxItems, "3 MB"), Err(BadNumber::NotNumber));
        assert_eq!(parse(ClipField::MaxItems, "abc"), Err(BadNumber::NotNumber));
        assert_eq!(parse(ClipField::MaxItems, "\u{3000}"), Err(BadNumber::Empty));
        assert_eq!(parse(ClipField::RetentionDays, "3650"), Ok(3_650));
        assert_eq!(parse(ClipField::FileListLimit, "0001000"), Ok(1_000));
        assert_eq!(parse(ClipField::FileListLimit, "99999999999999999999"), Err(BadNumber::OutOfRange));
    }

    #[test]
    fn sizes_take_a_unit_and_mb_by_default() {
        assert_eq!(parse(ClipField::TextLimit, "1"), Ok(MB));
        assert_eq!(parse(ClipField::TextLimit, "512 KB"), Ok(512 * KB));
        assert_eq!(parse(ClipField::TextLimit, "512kb"), Ok(512 * KB));
        assert_eq!(parse(ClipField::TextLimit, "１Ｂ"), Ok(1));
        assert_eq!(parse(ClipField::TextLimit, "4 MB"), Ok(4 * MB));
        assert_eq!(parse(ClipField::TextLimit, "4097 KB"), Err(BadNumber::OutOfRange));
        assert_eq!(parse(ClipField::ImageTotal, "8 GB"), Ok(8 * GB));
        assert_eq!(parse(ClipField::ImageTotal, "9 GB"), Err(BadNumber::OutOfRange));
        assert_eq!(parse(ClipField::ImageLimit, "64 TB"), Err(BadNumber::NotNumber));
        assert_eq!(parse(ClipField::ImageLimit, "MB"), Err(BadNumber::NotNumber));
        assert_eq!(parse(ClipField::ImageLimit, "0 KB"), Err(BadNumber::OutOfRange));
        assert_eq!(parse(ClipField::ImageLimit, "999999999999 GB"), Err(BadNumber::OutOfRange), "no overflow");
    }

    #[test]
    fn every_value_shown_reads_back_the_same() {
        let defaults = ClipSettings::default();
        for f in ClipField::ALL {
            for n in [*f.range().start(), *f.range().end(), f.value(&defaults), 1000, 1536, 1025] {
                if !f.range().contains(&n) {
                    continue;
                }
                let s = f.with(&defaults, n);
                assert_eq!(parse(f, &f.shown(&s)), Ok(n), "{f:?} {n}");
            }
        }
        assert_eq!(size_text(MB), "1 MB");
        assert_eq!(size_text(1536), "1536 B");
        assert_eq!(size_text(2048), "2 KB");
        assert_eq!(size_text(1000), "1000 B");
    }

    #[test]
    fn refusals_say_what_is_allowed() {
        assert_eq!(refusal_text(ClipField::MaxItems, "", BadNumber::Empty), "不能为空，请填 1～10000 的整数");
        assert_eq!(refusal_text(ClipField::MaxItems, "abc", BadNumber::NotNumber), "「abc」不是整数，请填 1～10000 的整数");
        assert_eq!(
            refusal_text(ClipField::TextLimit, "5 MB", BadNumber::OutOfRange),
            "「5 MB」超出范围，请填 1 B～4 MB，可带单位 B、KB、MB、GB，不带单位按 MB"
        );
        assert_eq!(
            refusal_text(ClipField::ImageLimit, "x", BadNumber::NotNumber),
            "「x」不是有效的大小，请填 1 B～256 MB，可带单位 B、KB、MB、GB，不带单位按 MB"
        );
    }

    #[test]
    fn the_hold_raises_only_the_three_removing_limits() {
        let d = ClipSettings::default();
        let h = held(&d);
        assert_eq!((h.max_items, h.retention_days, h.image_total), (10_000, 3_650, 8_192 * MB));
        assert_eq!((h.record, h.text_limit, h.image_limit, h.file_list_limit, h.default_take, h.hotkey), (d.record, d.text_limit, d.image_limit, d.file_list_limit, d.default_take, d.hotkey));
        assert!(h.check().is_ok());
    }

    #[test]
    fn readouts_use_one_decimal() {
        assert_eq!(readout_size(830), "830 B");
        assert_eq!(readout_size(1536), "1.5 KB");
        assert_eq!(readout_size(12 * MB + MB / 2), "12.5 MB");
        assert_eq!(readout_size(3 * GB), "3.0 GB");
    }

    #[test]
    fn a_refusal_and_what_is_allowed_are_in_one_language() {
        let said = || refusal_text(ClipField::MaxItems, "x", BadNumber::NotNumber);
        assert_eq!(said(), "「x」不是整数，请填 1～10000 的整数");
        assert_eq!(with(Lang::En, said), "“x” isn’t a whole number; enter a whole number from 1 to 10000");
        assert_eq!(with(Lang::En, || ClipField::MaxItems.hint()), "Enter a whole number from 1 to 10000");
        assert_eq!(ClipField::MaxItems.hint(), "请填 1～10000 的整数");
    }
}
