//! Which folders are searched, and which of them are secondary (14's REQ-1403, REQ-1410).

use std::collections::HashSet;
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

/// Where a folder's names stand. The order is the order in which they are searched.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Zone {
    Personal,
    Usual,
    Secondary,
}

impl Zone {
    pub const ALL: [Zone; 3] = [Zone::Personal, Zone::Usual, Zone::Secondary];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Range {
    /// 个人文件夹
    Personal,
    /// 常用文件: the fixed drives without the secondary places.
    Usual,
    /// 所有文件
    All,
}

/// The secondary places every computer has, besides the Windows folder, which the caller adds with its path.
pub const SECONDARY: [&str; 9] = [
    "$Recycle.Bin",
    "System Volume Information",
    r"AppData\Local\Temp",
    r"AppData\Local\Packages",
    r".git\objects",
    "node_modules",
    "__pycache__",
    ".venv",
    ".cache",
];

/// The whole list of secondary places as it is before the person changes it.
pub fn secondary(windows: &str) -> Vec<String> {
    SECONDARY.iter().map(|s| s.to_string()).chain([windows.to_owned()]).collect()
}

/// A folder with this file in it is a cache, and so secondary.
pub const CACHE_MARK: &str = "CACHEDIR.TAG";

/// What the person chose. Paths are full paths without a separator at the end, a drive being `C:`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    pub range: Range,
    /// The fixed drives that can be searched.
    pub drives: Vec<String>,
    pub personal: Vec<String>,
    /// 另外搜索的文件夹
    pub added: Vec<String>,
    /// 不搜索的文件夹: these win over everything else.
    pub excluded: Vec<String>,
    /// Full paths, or the last one or more parts of a path.
    pub secondary: Vec<String>,
}

/// A [`Choice`] made ready for asking about one folder after another.
pub struct Rules {
    range: Range,
    drives: Vec<String>,
    personal: Vec<String>,
    added: Vec<String>,
    excluded: Vec<String>,
    /// Beginning with a separator unless it is a full path.
    secondary: Vec<String>,
    /// The last part of every path above: most folders have none of these names and need no path.
    last: HashSet<String>,
    /// The beginnings of the secondary places that are given by several last parts: `\appdata`, `\appdata\local`.
    begun: Vec<String>,
    /// The last part of every folder a rule is about something below of.
    above: HashSet<String>,
    /// Logical roots for repeated placement checks. A new choice or drive list gets a new Rules.
    placement_roots: OnceLock<Vec<(String, Zone)>>,
}

/// A path as the rules compare it.
fn clean(path: &str) -> String {
    path.trim().replace('/', r"\").trim_end_matches('\\').to_lowercase()
}

/// Whether two entries of a list are the same rule.
pub fn same(a: &str, b: &str) -> bool {
    clean(a) == clean(b)
}

fn tidy(paths: &[String]) -> Vec<String> {
    paths.iter().map(|p| clean(p)).filter(|p| !p.is_empty()).collect()
}

fn last(path: &str) -> &str {
    path.rsplit('\\').next().unwrap_or(path)
}

/// Every folder over this one, as the beginning of its path.
fn over(path: &str) -> impl Iterator<Item = &str> {
    path.match_indices('\\').map(|(at, _)| &path[..at]).filter(|p| !p.is_empty())
}

fn is_full(path: &str) -> bool {
    path.as_bytes().get(1) == Some(&b':')
}

impl Rules {
    pub fn new(choice: &Choice) -> Rules {
        let secondary: Vec<String> = tidy(&choice.secondary)
            .into_iter()
            .map(|p| if is_full(&p) { p } else { format!(r"\{}", p.trim_start_matches('\\')) })
            .collect();
        let mut rules = Rules {
            range: choice.range,
            drives: tidy(&choice.drives),
            personal: tidy(&choice.personal),
            added: tidy(&choice.added),
            excluded: tidy(&choice.excluded),
            secondary,
            last: HashSet::new(),
            begun: Vec::new(),
            above: HashSet::new(),
            placement_roots: OnceLock::new(),
        };
        let parts = rules.secondary.iter().filter(|p| !is_full(p));
        rules.begun = parts.flat_map(|p| over(p)).map(str::to_owned).collect();
        let all = [&rules.personal, &rules.added, &rules.excluded, &rules.secondary];
        rules.last = all.into_iter().flatten().map(|p| last(p).to_owned()).collect();
        rules.above = all.into_iter().flatten().flat_map(|p| over(p)).map(|p| last(p).to_owned()).collect();
        rules
    }

    fn is_secondary(&self, path: &str) -> bool {
        self.secondary.iter().any(|s| if is_full(s) { s == path } else { path.ends_with(&**s) })
    }

    /// The zone of folder `name` in a folder of zone `parent`; `None` when it is not searched. `path` gives the path
    /// of the parent.
    pub fn child(&self, parent: Zone, name: &str, path: impl FnOnce() -> Option<String>) -> Option<Zone> {
        let name = name.to_lowercase();
        if !self.last.contains(&name) {
            return Some(parent);
        }
        let Some(path) = path() else { return Some(parent) };
        self.step(parent, &format!(r"{}\{name}", path.to_lowercase()))
    }

    /// Whether a rule is about something below the folder `name`, whose path is `path`: when the folder is moved, the
    /// rules may say something else about what is in it.
    pub fn below(&self, name: &str, path: impl FnOnce() -> Option<String>) -> bool {
        if !self.above.contains(last(&name.to_lowercase())) {
            return false;
        }
        let Some(path) = path().map(|p| p.to_lowercase()) else { return false };
        let is_over = |p: &String| p.strip_prefix(&*path).is_some_and(|rest| rest.starts_with('\\'));
        [&self.personal, &self.added, &self.excluded, &self.secondary].into_iter().flatten().any(is_over)
            || self.begun.iter().any(|b| path.ends_with(&**b))
    }

    pub fn excludes_any(&self) -> bool {
        !self.excluded.is_empty()
    }

    /// The names, in lower case, of the excluded folders that stand in the folder `name`, whose path is `path`.
    pub fn excluded_in(&self, name: &str, path: impl FnOnce() -> Option<String>) -> Vec<&str> {
        if !self.excludes_any() || !self.above.contains(last(&name.to_lowercase())) {
            return Vec::new();
        }
        let Some(path) = path().map(|p| p.to_lowercase()) else { return Vec::new() };
        let inside = |p: &'_ String| p.rsplit_once('\\').is_some_and(|(over, _)| over == path);
        self.excluded.iter().filter(|p| inside(p)).map(|p| last(p)).collect()
    }

    /// `path` is lower case.
    fn step(&self, parent: Zone, path: &str) -> Option<Zone> {
        if self.excluded.iter().any(|p| p == path) {
            return None;
        }
        if self.is_secondary(path) {
            let wanted = self.range != Range::Usual || self.added.iter().any(|p| p == path);
            return wanted.then_some(Zone::Secondary);
        }
        if parent == Zone::Secondary {
            return Some(parent);
        }
        Some(if self.personal.iter().any(|p| p == path) { Zone::Personal } else { parent })
    }

    /// The zone of what is in a folder that has a [`CACHE_MARK`]; `None` when it is not searched.
    pub fn cache(&self) -> Option<Zone> {
        (self.range != Range::Usual).then_some(Zone::Secondary)
    }

    /// The zone of a folder by its path alone, whether or not anything over it is searched.
    fn by_path(&self, path: &str) -> Option<Zone> {
        let mut zone = Zone::Usual;
        for (end, _) in path.match_indices('\\').chain([(path.len(), "")]) {
            let part = &path[..end];
            if self.excluded.iter().any(|p| p == part) {
                return None;
            }
            if self.is_secondary(part) {
                zone = Zone::Secondary;
            } else if zone != Zone::Secondary && self.personal.iter().any(|p| p == part) {
                zone = Zone::Personal;
            }
        }
        Some(zone)
    }

    /// Whether the walk from a root at `root` comes to `path`.
    fn reaches(&self, root: &str, path: &str) -> bool {
        let Some(rest) = path.strip_prefix(root).filter(|r| r.is_empty() || r.starts_with('\\')) else { return false };
        let Some(mut zone) = self.by_path(root) else { return false };
        let mut at = root.len();
        for part in rest.split('\\').skip(1) {
            at += 1 + part.len();
            match self.step(zone, &path[..at]) {
                Some(z) => zone = z,
                None => return false,
            }
        }
        true
    }

    /// The folders to begin at, each reached from no other, with their zones: lower case, personal ones first.
    pub fn roots(&self) -> Vec<(String, Zone)> {
        let mut all: Vec<&String> = match self.range {
            Range::Personal => self.personal.iter().collect(),
            _ => self.drives.iter().collect(),
        };
        let on_drive = |p: &&String| {
            self.drives.iter().any(|d| p.strip_prefix(&**d).is_some_and(|r| r.is_empty() || r.starts_with('\\')))
        };
        all.extend(&self.added);
        all.retain(on_drive);
        all.sort_by_key(|p| (p.len(), p.as_str()));
        all.dedup();
        let mut out: Vec<(String, Zone)> = Vec::new();
        for p in all {
            if out.iter().any(|(root, _)| self.reaches(root, p)) {
                continue;
            }
            if let Some(zone) = self.by_path(p) {
                out.push((p.clone(), zone));
            }
        }
        out.sort_by_key(|(_, zone)| *zone);
        out
    }

    /// Whether what is at `path` is searched, and its zone. For a root of an earlier choice.
    pub fn place(&self, path: &str) -> Option<Zone> {
        let path = path.to_lowercase();
        let zone = self.by_path(&path)?;
        let roots = self.placement_roots.get_or_init(|| self.roots());
        roots.iter().any(|(root, _)| self.reaches(root, &path)).then_some(zone)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub fn choice(range: Range) -> Choice {
        let all = |p: &[&str]| p.iter().map(|p| p.to_string()).collect();
        let mut secondary: Vec<String> = all(&SECONDARY);
        secondary.push(r"C:\Windows".into());
        Choice {
            range,
            drives: all(&["C:", "D:"]),
            personal: all(&[r"C:\Users\me\Documents", r"C:\Users\me\Desktop"]),
            added: vec![],
            excluded: vec![],
            secondary,
        }
    }

    fn walk(rules: &Rules, path: &str) -> Option<Zone> {
        rules.place(path)
    }

    #[test]
    fn three_ranges() {
        let r = Rules::new(&choice(Range::All));
        assert_eq!(r.roots(), [("c:".into(), Zone::Usual), ("d:".into(), Zone::Usual)]);
        for (path, zone) in [
            (r"C:\Users\me", Zone::Usual),
            (r"C:\Users\me\Documents\a", Zone::Personal),
            (r"C:\Users\me\Documents\node_modules\a", Zone::Secondary),
            (r"C:\Windows\Fonts", Zone::Secondary),
            (r"D:\Windows", Zone::Usual),
            (r"C:\Users\me\AppData\Local\Temp", Zone::Secondary),
            (r"C:\Temp", Zone::Usual),
            (r"D:\a\.git\objects\00", Zone::Secondary),
        ] {
            assert_eq!(walk(&r, path), Some(zone), "{path}");
        }
        let r = Rules::new(&choice(Range::Usual));
        assert_eq!(walk(&r, r"C:\Windows\Fonts"), None);
        assert_eq!(walk(&r, r"D:\a\node_modules"), None);
        assert_eq!(walk(&r, r"D:\a\.git"), Some(Zone::Usual));
        assert_eq!(r.cache(), None);
        let r = Rules::new(&choice(Range::Personal));
        assert_eq!(r.roots().len(), 2);
        assert_eq!(walk(&r, r"C:\Users\me"), None);
        assert_eq!(walk(&r, r"C:\Users\me\Documents\node_modules"), Some(Zone::Secondary));
    }

    #[test]
    fn placement_roots_belong_to_one_choice() {
        let mut c = choice(Range::Personal);
        c.added = vec![r"D:\work".into(), r"E:\archive".into()];
        let original = Rules::new(&c);
        assert_eq!(original.place(r"D:\work"), Some(Zone::Usual));
        assert_eq!(original.place(r"E:\archive"), None);

        c.drives = vec!["C:".into(), "E:".into()];
        c.excluded.push(r"C:\Users\me\Documents".into());
        let changed = Rules::new(&c);
        assert_eq!(changed.place(r"E:\archive"), Some(Zone::Usual));
        assert_eq!(changed.place(r"D:\work"), None);
        assert_eq!(changed.place(r"C:\Users\me\Documents\a"), None);
        assert_eq!(original.place(r"C:\Users\me\Documents\a"), Some(Zone::Personal));
        assert_eq!(original.place(r"D:\work"), Some(Zone::Usual));
    }

    #[test]
    fn placement_with_many_disjoint_roots() {
        let mut c = choice(Range::Personal);
        c.added = (0..256).map(|i| format!(r"D:\work\{i}")).collect();
        c.added.extend(["d:/WORK/0/".into(), r"D:\work\1\child".into()]);
        c.excluded.push(r"D:\work\128".into());
        let rules = Rules::new(&c);
        for i in 0..256 {
            let zone = (i != 128).then_some(Zone::Usual);
            assert_eq!(rules.place(&format!(r"D:\Work\{i}\child")), zone);
        }
        let roots = rules.placement_roots.get().unwrap();
        assert_eq!(roots.len(), c.personal.len() + 255);
        assert_eq!(roots, &rules.roots());
        assert_eq!(rules.place(r"D:\work\1\node_modules"), Some(Zone::Secondary));
        assert_eq!(rules.place(r"D:\work\256"), None);
    }

    #[test]
    fn rules_about_something_below() {
        let mut c = choice(Range::All);
        c.excluded = vec![r"D:\new\project\private".into(), r"D:\new\other".into()];
        let r = Rules::new(&c);
        for (path, yes) in [
            ("D:", true),
            (r"D:\New", true),
            (r"D:\new\project", true),
            (r"D:\new\project\private", false),
            (r"D:\project", false),
            (r"C:\new", false),
            (r"D:\a\AppData", true),
            (r"D:\a\AppData\Local", true),
            (r"D:\a\Local", false),
            (r"D:\a\.git", true),
            (r"D:\a", false),
            (r"C:\Users\me", true),
        ] {
            assert_eq!(r.below(last(path), || Some(path.into())), yes, "{path}");
        }
        assert_eq!(r.excluded_in("New", || Some(r"D:\New".into())), ["other"]);
        assert_eq!(r.excluded_in("project", || Some(r"D:\new\project".into())), ["private"]);
        assert!(r.excluded_in("new", || Some(r"C:\new".into())).is_empty());
    }

    #[test]
    fn added_and_excluded_folders() {
        let mut c = choice(Range::Usual);
        c.added = vec![r"C:\Windows\Fonts\".into(), r"D:\work".into(), r"E:\gone".into()];
        c.excluded = vec!["d:/work/secret".into(), r"C:\Windows\Fonts\old".into()];
        let r = Rules::new(&c);
        // D:\work is reached from D:, and there is no drive E:.
        assert_eq!(
            r.roots(),
            [("c:".into(), Zone::Usual), ("d:".into(), Zone::Usual), (r"c:\windows\fonts".into(), Zone::Secondary)]
        );
        assert_eq!(walk(&r, r"C:\Windows\Fonts\new"), Some(Zone::Secondary));
        assert_eq!(walk(&r, r"C:\Windows\Fonts\node_modules"), None);
        assert_eq!(walk(&r, r"C:\Windows\Temp"), None);
        assert_eq!(walk(&r, r"C:\Windows\Fonts\old"), None);
        assert_eq!(walk(&r, r"D:\Work\Secret\a"), None);
        c.range = Range::Personal;
        let r = Rules::new(&c);
        assert_eq!(r.roots().len(), 4);
        assert_eq!(walk(&r, r"D:\work\a"), Some(Zone::Usual));
    }
}
