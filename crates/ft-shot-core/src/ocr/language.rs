//! SC-REQ-803/804, SC-EDGE-806. Whether two tags mean the same language is the
//! system's decision. The caller resolves each preferred language first.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Language {
    /// BCP-47, as the system reports it. This is what the setting stores.
    pub tag: String,
    /// The system's display name for the user.
    pub name: String,
    /// The system's English name.
    pub english: String,
}

impl Language {
    /// Its name for an interface in the language in use.
    pub fn shown(&self) -> &str {
        match ft_common::lang::current() {
            ft_common::lang::Lang::Zh => &self.name,
            ft_common::lang::Lang::En => &self.english,
        }
    }
}

/// The installed recognition languages in the system's order.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "Vec<Language>")]
pub struct Languages(Vec<Language>);

impl Languages {
    pub fn iter(&self) -> std::slice::Iter<'_, Language> {
        self.0.iter()
    }
}

impl TryFrom<Vec<Language>> for Languages {
    type Error = &'static str;

    fn try_from(list: Vec<Language>) -> Result<Self, Self::Error> {
        let short = |s: &str, max| !s.is_empty() && s.len() <= max && !s.contains(char::is_control);
        if list.len() <= 64
            && list
                .iter()
                .all(|l| short(&l.tag, 128) && short(&l.name, 512) && short(&l.english, 512))
        {
            Ok(Self(list))
        } else {
            Err("invalid language list")
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Choice {
    /// Position in the available list. None means there is nothing to use.
    pub language: Option<usize>,
    /// The stored language is gone, so 同系统语言 took over.
    pub invalid: bool,
}

/// `available` holds the tags of the installed recognizers. `preferred` is the
/// Windows language list in order, each entry resolved to a position in
/// `available`, or None if the system finds no match.
///
/// A stored tag must match exactly. Resolving it like a preferred language
/// would silently read en-GB as en-US after en-GB is removed.
pub fn choose(stored: Option<&str>, available: &[&str], preferred: &[Option<usize>]) -> Choice {
    let exact = stored.and_then(|tag| {
        available
            .iter()
            .position(|have| have.eq_ignore_ascii_case(tag))
    });
    Choice {
        language: exact.or_else(|| preferred.iter().copied().flatten().next()),
        invalid: stored.is_some() && exact.is_none(),
    }
}
