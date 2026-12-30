//! `plugins.json` in the data folder: the store switch (允许连接扩展商店) and 自动更新扩展, both on by default, and each
//! installed plug-in's settings (the keywords the person chose over the manifest's; whether it is turned off is the plug-ins folder's
//! `disabled.txt`, [`crate::install::DISABLED`]). Its own file, outside `preferences.json`
//! and outside the backup, in the same outer shape as the other settings files (`{ "v": 1, "data": { ... } }`), as
//! `update.json` is. A file that cannot be read gives the defaults; the app logs it. Taking a plug-in out removes
//! its settings with its folder.

use std::collections::BTreeMap;

use ft_plugin_core::manifest::{is_keyword, Plugin, MAX_KEYWORDS};
use serde::{Deserialize, Serialize};

pub const FILE: &str = "plugins.json";
/// The longest `plugins.json` read: as long as the index may be ([`crate::index::MAX_INDEX`]), far more than the
/// settings of every plug-in it can list. A longer one is read as one that cannot be read.
pub const MAX_FILE: usize = crate::index::MAX_INDEX;
pub const FORMAT: u32 = 1;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
    /// The keywords the person chose on the installed page; `None` means the manifest's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keywords: Option<Vec<String>>,
    /// The installation these settings belong to (the mark in the plug-in's folder, [`crate::install::MARK`]); a
    /// folder with another mark is another installation, and these settings are not its own. `None` in a file written
    /// before the mark existed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub install: Option<String>,
    /// The folder the store itself made or updated ([`crate::install::folder_name`]): it runs without being asked
    /// about. Unlike `install` it is never taken from what a folder says of itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placed: Option<String>,
    /// The folder put there by hand that the person allowed to run ([`crate::install::Found::allowance`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allowed: Option<String>,
    /// Whether a plug-in that runs all the time, or may, does (在后台运行); `None` is what its manifest says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<bool>,
    /// Whether a plug-in that shows something in the input row does (在输入栏显示); `None` means that it does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gauges: Option<bool>,
}

fn yes() -> bool {
    true
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    #[serde(default = "yes")]
    pub store_allowed: bool,
    /// Whether plug-ins of the store are updated without being asked ([`crate::auto`]).
    #[serde(default = "yes")]
    pub auto_update: bool,
    #[serde(default)]
    pub plugins: BTreeMap<String, Settings>,
}

impl Default for Record {
    fn default() -> Record {
        Record { store_allowed: true, auto_update: true, plugins: BTreeMap::new() }
    }
}

impl Record {
    pub fn settings(&self, id: &str) -> Settings {
        self.plugins.get(id).cloned().unwrap_or_default()
    }

    /// The person's keywords for `id`, checked; `None` puts the manifest's back. The settings are bound to `install`,
    /// the mark of the installation on disk (none for a folder that has no mark): settings that name another
    /// installation are not carried over, and settings that name none take this one's.
    pub fn set_keywords(&mut self, id: &str, keywords: Option<Vec<String>>, install: Option<&str>) -> Result<(), KeywordsRefusal> {
        if let Some(k) = &keywords {
            check_keywords(k)?;
        }
        self.of_installation(id, install).keywords = keywords;
        Ok(())
    }

    /// The settings of `id`, those of the installation `install` from here on.
    fn of_installation(&mut self, id: &str, install: Option<&str>) -> &mut Settings {
        let s = self.plugins.entry(id.to_string()).or_default();
        if s.install.is_some() && s.install.as_deref() != install {
            *s = Settings::default();
        }
        s.install = install.map(str::to_string);
        s
    }

    /// The person switched 在后台运行 of `plugin`, as installed with the mark `install`.
    pub fn set_background(&mut self, plugin: &Plugin, on: bool, install: Option<&str>) {
        self.of_installation(&plugin.id, install).background = (on != plugin.background).then_some(on);
    }

    /// Whether `plugin`, installed with the mark `install`, is to run all the time: as the person said, and until then if it is
    /// made to. One that is not even made to be asked about never is.
    pub fn in_background(&self, plugin: &Plugin, install: Option<&str>) -> bool {
        let said = self.plugins.get(&plugin.id).filter(|s| s.install.as_deref() == install).and_then(|s| s.background);
        (plugin.background || plugin.may_stay) && said.unwrap_or(plugin.background)
    }

    /// The person switched 在输入栏显示 of `id`, as installed with the mark `install`.
    pub fn set_gauges(&mut self, id: &str, on: bool, install: Option<&str>) {
        self.of_installation(id, install).gauges = (!on).then_some(false);
    }

    /// Whether `id`, installed with the mark `install`, shows in the input row if it is made to: unless the person said not.
    pub fn in_input_row(&self, id: &str, install: Option<&str>) -> bool {
        self.plugins.get(id).is_none_or(|s| s.gauges != Some(false) || s.install.as_deref() != install)
    }

    /// The person allowed the folder of `id` that `allowance` names to run.
    pub fn allow(&mut self, id: &str, allowance: String) {
        self.plugins.entry(id.to_string()).or_default().allowed = Some(allowance);
    }

    /// The plug-in's settings go with it.
    pub fn forget(&mut self, id: &str) {
        self.plugins.remove(id);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeywordsRefusal {
    /// None, more than eight, or a repeat.
    Count,
    /// One is longer than 32 characters or holds white space or a control character.
    Word,
}

pub fn check_keywords(k: &[String]) -> Result<(), KeywordsRefusal> {
    if k.is_empty() || k.len() > MAX_KEYWORDS || k.iter().enumerate().any(|(i, w)| k[..i].contains(w)) {
        return Err(KeywordsRefusal::Count);
    }
    if k.iter().any(|w| !is_keyword(w)) {
        return Err(KeywordsRefusal::Word);
    }
    Ok(())
}

/// The keywords as typed in one field: split on white space, as the manifest's rule draws a keyword (white space is
/// the one thing a keyword cannot hold, so a comma is part of the word it is in).
pub fn parse_keywords(text: &str) -> Vec<String> {
    text.split_whitespace().map(str::to_string).collect()
}

/// The keywords as the field shows them.
pub fn join_keywords(k: &[String]) -> String {
    k.join(" ")
}

#[derive(Serialize, Deserialize)]
struct File {
    v: u32,
    data: Record,
}

pub fn encode(r: &Record) -> String {
    serde_json::to_string_pretty(&File { v: FORMAT, data: r.clone() }).unwrap_or_else(|_| "{}".to_string())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DecodeError {
    Json(String),
    Format(u32),
}

pub fn decode(text: &str) -> Result<Record, DecodeError> {
    let f: File = serde_json::from_str(text).map_err(|e| DecodeError::Json(e.to_string()))?;
    if f.v != FORMAT {
        return Err(DecodeError::Format(f.v));
    }
    Ok(f.data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_defaults_are_the_switches_on_and_no_plug_ins() {
        let r = Record::default();
        assert!(r.store_allowed && r.auto_update && r.plugins.is_empty());
        assert_eq!(r.settings("echo"), Settings::default());
        assert_eq!(decode(r#"{"v":1,"data":{}}"#), Ok(Record::default()));
        assert_eq!(decode(r#"{"v":1,"data":{"plugins":{"echo":{}}}}"#).unwrap().settings("echo"), Settings::default());
    }

    #[test]
    fn the_file_round_trips_and_a_bad_one_says_why() {
        let mut r = Record { store_allowed: false, auto_update: false, ..Record::default() };
        r.set_keywords("echo", Some(vec!["e".into(), "回声".into()]), Some("1")).unwrap();
        r.plugins.insert("unit".into(), Settings { install: Some("7".into()), ..Settings::default() });
        let text = encode(&r);
        assert!(text.starts_with("{\n  \"v\": 1,"), "{text}");
        assert_eq!(decode(&text), Ok(r.clone()));
        assert!(matches!(decode("nope"), Err(DecodeError::Json(_))));
        assert_eq!(decode(r#"{"v":2,"data":{}}"#), Err(DecodeError::Format(2)));
        r.forget("echo");
        assert!(!r.plugins.contains_key("echo") && r.plugins.contains_key("unit"));
    }

    #[test]
    fn a_plugin_runs_in_the_background_until_the_person_says_not_for_that_installation() {
        let mut r = Record::default();
        let e = &Plugin { background: true, ..plugin("e") };
        assert!(r.in_background(e, Some("1")));
        r.set_keywords("e", Some(vec!["k".into()]), Some("1")).unwrap();
        r.set_background(e, false, Some("1"));
        assert!(!r.in_background(e, Some("1")) && r.in_background(e, Some("2")));
        assert!(r.settings("e").keywords.is_some(), "the keywords stay");
        assert_eq!(decode(&encode(&r)), Ok(r.clone()));
        r.set_background(e, true, Some("1"));
        assert!(r.in_background(e, Some("1")) && !encode(&r).contains("background"));
        let hand_made = &Plugin { background: true, ..plugin("hand-made") };
        r.set_background(hand_made, false, None);
        assert!(!r.in_background(hand_made, None));
        // 在输入栏显示 is a switch of its own.
        r.set_gauges("e", false, Some("1"));
        assert!(!r.in_input_row("e", Some("1")) && r.in_input_row("e", Some("2")) && r.in_background(e, Some("1")));
        assert_eq!(decode(&encode(&r)), Ok(r.clone()));
        r.set_gauges("e", true, Some("1"));
        assert!(r.in_input_row("e", Some("1")) && !encode(&r).contains("gauges"));
    }

    fn plugin(id: &str) -> Plugin {
        let m = ft_plugin_core::manifest::Manifest { id: id.into(), ..crate::package::tests::manifest() };
        ft_plugin_core::manifest::check(&m).unwrap()
    }

    #[test]
    fn one_that_may_stay_does_once_the_person_says_so_and_any_other_never() {
        let mut r = Record::default();
        let e = &Plugin { may_stay: true, ..plugin("e") };
        assert!(!r.in_background(e, Some("1")));
        r.set_background(e, true, Some("1"));
        assert!(r.in_background(e, Some("1")) && !r.in_background(e, Some("2")), "another installation is asked about anew");
        assert_eq!(decode(&encode(&r)), Ok(r.clone()));
        assert!(!r.in_background(&plugin("e"), Some("1")), "a version that no longer may does not");
        r.set_background(e, false, Some("1"));
        assert!(!r.in_background(e, Some("1")) && !encode(&r).contains("background"));
    }

    #[test]
    fn keywords_are_checked_as_the_manifest_checks_them() {
        let mut r = Record::default();
        assert_eq!(r.set_keywords("e", Some(vec![]), None), Err(KeywordsRefusal::Count));
        assert_eq!(r.set_keywords("e", Some((0..=MAX_KEYWORDS).map(|i| i.to_string()).collect()), None), Err(KeywordsRefusal::Count));
        assert_eq!(r.set_keywords("e", Some(vec!["a".into(), "a".into()]), None), Err(KeywordsRefusal::Count));
        assert_eq!(r.set_keywords("e", Some(vec!["a b".into()]), None), Err(KeywordsRefusal::Word));
        assert_eq!(r.set_keywords("e", Some(vec!["k".repeat(33)]), None), Err(KeywordsRefusal::Word));
        assert_eq!(r.set_keywords("e", Some(vec!["tr".into(), "翻译".into()]), None), Ok(()));
        assert_eq!(r.settings("e").keywords.as_deref(), Some(&["tr".to_string(), "翻译".to_string()][..]));
        assert_eq!(r.set_keywords("e", None, None), Ok(()));
        assert_eq!(r.settings("e").keywords, None);
    }

    #[test]
    fn typed_keywords_split_on_white_space_only() {
        assert_eq!(parse_keywords("tr  翻译\tfy\u{3000}yi\n"), ["tr", "翻译", "fy", "yi"]);
        // A comma is a character a keyword may hold: `a,b` is one keyword, as the manifest would take it.
        assert_eq!(parse_keywords("a,b 1，2 x;y"), ["a,b", "1，2", "x;y"]);
        assert!(parse_keywords("a,b").iter().all(|k| is_keyword(k)));
        assert_eq!(parse_keywords("   "), Vec::<String>::new());
        assert_eq!(join_keywords(&["a".into(), "b".into()]), "a b");
    }
}
