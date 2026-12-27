//! The interface language (04's REQ-442) and the program's own texts in both languages.
//!
//! A text is written once, in Simplified Chinese and in English side by side: [`Text`] for a constant, [`tr!`] where
//! it is used, [`trf!`] with values in it. Leaving one language out does not compile. The language is one for the
//! process; a text is picked each time it is read, so what is drawn after a change is in the new language.
//!
//! What a user finds things by, what is stored and what the log says do not depend on it.

use std::borrow::Cow;
use std::cell::Cell;
use std::fmt;
use std::ops::Deref;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Lang {
    #[default]
    Zh,
    En,
}

/// The process's language is English. Simplified Chinese until [`set`].
static ENGLISH: AtomicBool = AtomicBool::new(false);

thread_local! {
    static HERE: Cell<Option<Lang>> = const { Cell::new(None) };
}

/// The language texts are in now.
pub fn current() -> Lang {
    HERE.with(Cell::get).unwrap_or(if ENGLISH.load(Ordering::Relaxed) { Lang::En } else { Lang::Zh })
}

/// Sets the language of the whole process.
pub fn set(lang: Lang) {
    ENGLISH.store(lang == Lang::En, Ordering::Relaxed);
}

/// Runs `f` with this thread in `lang`, whatever the process is in: for a text needed in a language that is not in use,
/// and for tests, which share one process.
pub fn with<R>(lang: Lang, f: impl FnOnce() -> R) -> R {
    struct Back(Option<Lang>);
    impl Drop for Back {
        fn drop(&mut self) {
            HERE.with(|h| h.set(self.0));
        }
    }
    let _back = Back(HERE.with(|h| h.replace(Some(lang))));
    f()
}

/// What stands between two sentences that are put together: nothing in Chinese, a space in English.
pub fn gap() -> &'static str {
    crate::tr!("", " ")
}

/// A text of the interface in both languages. It reads as the `str` of the language in use, and is equal to what reads
/// the same there, a text or a string.
#[derive(Clone, Copy, Debug)]
pub struct Text {
    pub zh: &'static str,
    pub en: &'static str,
}

impl Text {
    pub const fn new(zh: &'static str, en: &'static str) -> Text {
        Text { zh, en }
    }

    /// The same in both languages.
    pub const fn same(s: &'static str) -> Text {
        Text { zh: s, en: s }
    }

    pub fn s(self) -> &'static str {
        self.of(current())
    }

    fn of(self, lang: Lang) -> &'static str {
        match lang {
            Lang::Zh => self.zh,
            Lang::En => self.en,
        }
    }
}

impl Deref for Text {
    type Target = str;

    fn deref(&self) -> &str {
        self.s()
    }
}

impl AsRef<str> for Text {
    fn as_ref(&self) -> &str {
        self.s()
    }
}

impl fmt::Display for Text {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.pad(self.s())
    }
}

impl From<Text> for &'static str {
    fn from(t: Text) -> &'static str {
        t.s()
    }
}

impl From<Text> for String {
    fn from(t: Text) -> String {
        t.s().to_string()
    }
}

impl PartialEq for Text {
    fn eq(&self, other: &Text) -> bool {
        // The language is read once: it may change on another thread meanwhile.
        let lang = current();
        self.of(lang) == other.of(lang)
    }
}

impl Eq for Text {}

impl PartialEq<str> for Text {
    fn eq(&self, other: &str) -> bool {
        self.s() == other
    }
}

impl PartialEq<&str> for Text {
    fn eq(&self, other: &&str) -> bool {
        self.s() == *other
    }
}

impl PartialEq<Text> for &str {
    fn eq(&self, other: &Text) -> bool {
        *self == other.s()
    }
}

impl PartialEq<Text> for Cow<'_, str> {
    fn eq(&self, other: &Text) -> bool {
        self == other.s()
    }
}

impl PartialEq<Text> for &String {
    fn eq(&self, other: &Text) -> bool {
        *self == other.s()
    }
}

impl PartialEq<Text> for String {
    fn eq(&self, other: &Text) -> bool {
        self == other.s()
    }
}

/// `n` and the English noun for that many: `1 item`, `2 items`.
pub fn count(n: impl TryInto<u64> + fmt::Display + Copy, one: &str, many: &str) -> String {
    format!("{n} {}", if n.try_into().is_ok_and(|n| n == 1) { one } else { many })
}

/// `tr!("中文", "English")`: the text of the language in use.
#[macro_export]
macro_rules! tr {
    ($zh:expr, $en:expr $(,)?) => {
        match $crate::lang::current() {
            $crate::lang::Lang::Zh => $zh,
            $crate::lang::Lang::En => $en,
        }
    };
}

/// `tr!` for a text with values in it: `trf!("第 {n} 项", "Item {n}")`. Values after the two texts go to both; where
/// the languages need different ones, `trf!(zh: ("{n} 项"), en: ("{}", count(n, "item", "items")))`. The values are read in
/// the language of the text too, whatever another thread sets meanwhile.
#[macro_export]
macro_rules! trf {
    (zh: ($($zh:tt)*), en: ($($en:tt)*) $(,)?) => {
        match $crate::lang::current() {
            $crate::lang::Lang::Zh => $crate::lang::with($crate::lang::Lang::Zh, || format!($($zh)*)),
            $crate::lang::Lang::En => $crate::lang::with($crate::lang::Lang::En, || format!($($en)*)),
        }
    };
    ($zh:literal, $en:literal $(, $($arg:tt)*)?) => {
        $crate::trf!(zh: ($zh $(, $($arg)*)?), en: ($en $(, $($arg)*)?))
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    const HELLO: Text = Text::new("你好", "Hello");

    #[test]
    fn a_text_is_read_in_the_language_in_use() {
        assert_eq!(current(), Lang::Zh, "Simplified Chinese until something sets another");
        let name = "x";
        let all = || (HELLO.s(), HELLO.to_string(), tr!("一", "one"), trf!("「{name}」{}", "“{name}” {}", 2));
        assert_eq!(all(), ("你好", "你好".into(), "一", "「x」2".into()));
        assert_eq!(with(Lang::En, all), ("Hello", "Hello".into(), "one", "“x” 2".into()));
        assert_eq!(current(), Lang::Zh, "`with` ends with its closure");
        assert_eq!((gap(), with(Lang::En, gap)), ("", " "));
    }

    #[test]
    fn a_text_and_the_values_in_it_are_in_one_language() {
        // Fixed for this thread while the values are read, so a `set` on another one does not reach them.
        let fixed = || HERE.with(Cell::get);
        assert_eq!(fixed(), None);
        assert_eq!(trf!("{:?}", "{:?}", fixed()), "Some(Zh)");
        assert_eq!(with(Lang::En, || trf!(zh: ("{:?}", fixed()), en: ("{:?}", fixed()))), "Some(En)");
    }

    #[test]
    fn with_ends_when_its_closure_panics() {
        assert!(std::panic::catch_unwind(|| with(Lang::En, || panic!("on purpose"))).is_err());
        assert_eq!(current(), Lang::Zh);
    }

    #[test]
    fn equal_is_what_reads_the_same() {
        let (a, b) = (Text::new("打开", "Open"), Text::new("打开", "Launch"));
        assert!(a == "打开" && b == "打开" && a == b);
        with(Lang::En, || assert!(a == "Open" && b != "Open" && a != b));
    }

    #[test]
    fn each_language_can_have_its_own_values() {
        let n = 1usize;
        let text = || trf!(zh: ("{n} 项"), en: ("{}", count(n, "item", "items")));
        assert_eq!((text(), with(Lang::En, text)), ("1 项".to_string(), "1 item".to_string()));
        assert_eq!(count(0u64, "item", "items"), "0 items");
        assert_eq!(count(2i32, "item", "items"), "2 items");
    }
}
