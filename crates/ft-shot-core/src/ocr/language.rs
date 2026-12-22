//! SC-REQ-803/804, SC-EDGE-806. Whether two tags mean the same language is the
//! system's decision. The caller resolves each preferred language first.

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
