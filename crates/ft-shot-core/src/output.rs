//! Save planning only. The helper supplies local time and commits the file.
use ft_common::trf;
use crate::{
    notice::SaveError,
    settings::{valid_component, Format},
};

/// Local calendar fields sampled once when saving starts.
#[derive(Clone, Copy)]
pub struct LocalTime {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

/// Keep the original timestamp through filter changes. A typed or selected
/// name is explicit even if it happens to match the initial suggestion.
pub enum NameSource<'a> {
    Default(LocalTime),
    Explicit(&'a str),
}

#[derive(Debug, PartialEq, Eq)]
pub struct InvalidName;

/// The encoder and all collision candidates share one resolved extension.
pub struct SaveName {
    leaf: String,
    format: Format,
}

impl SaveName {
    /// SC-REQ-307, 309, 311. Resolve a single leaf before joining any directory.
    pub fn resolve(source: NameSource<'_>, selected: Format) -> Result<Self, InvalidName> {
        let suffix = match selected {
            Format::Png => "png",
            Format::Jpeg => "jpg",
        };
        let stem = match source {
            NameSource::Default(t) => trf!(
                "截圖 {:04}{:02}{:02}-{:02}{:02}{:02}",
                "Screenshot {:04}{:02}{:02}-{:02}{:02}{:02}",
                t.year, t.month, t.day, t.hour, t.minute, t.second
            ),
            NameSource::Explicit(name) => {
                if !valid_component(name) {
                    return Err(InvalidName);
                }
                if let Some(format) = explicit_format(name) {
                    return Ok(Self {
                        leaf: name.to_owned(),
                        format,
                    });
                }
                name.to_owned()
            }
        };
        Ok(Self {
            leaf: format!("{stem}.{suffix}"),
            format: selected,
        })
    }

    pub fn leaf(&self) -> &str {
        &self.leaf
    }

    pub fn format(&self) -> Format {
        self.format
    }

    /// SC-REQ-310. Advance only when a non-replacing commit reports a collision.
    pub fn candidates(&self) -> impl Iterator<Item = String> + '_ {
        let (stem, ext) = self.leaf.rsplit_once('.').expect("resolved extension");
        std::iter::once(self.leaf.clone())
            .chain((2..=u64::MAX).map(move |n| format!("{stem} ({n}).{ext}")))
    }

    /// SC-REQ-314. Check the actual encoder before creating a file.
    pub fn check_size(&self, width: u32, height: u32) -> Result<(), SaveError> {
        if self.format == Format::Jpeg && width.max(height) > u32::from(u16::MAX) {
            return Err(SaveError::JpegSize);
        }
        Ok(())
    }
}

fn explicit_format(name: &str) -> Option<Format> {
    let ext = std::path::Path::new(name).extension()?.to_str()?;
    if ext.eq_ignore_ascii_case("png") {
        Some(Format::Png)
    } else if ext.eq_ignore_ascii_case("jpg") || ext.eq_ignore_ascii_case("jpeg") {
        Some(Format::Jpeg)
    } else {
        None
    }
}
