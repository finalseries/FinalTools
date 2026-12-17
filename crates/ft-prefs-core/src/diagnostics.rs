//! 复制诊断信息 (REQ-436, SAFE-406): the text is built from numbers only. [`Facts`] holds no string taken from user
//! data, so no entry name, path, alias, search text or clipboard content can reach it; the Windows display version,
//! the one string from the system, is kept only as letters and digits.

use ft_actions_core::settings::ActionSettings;
use ft_launcher_core::user::UserData;

use crate::prefs::Prefs;

/// The Windows version as the system reports it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Os {
    pub major: u32,
    pub minor: u32,
    pub build: u32,
    /// The update build revision; 0 when unknown.
    pub revision: u32,
    /// Such as `24H2`; letters and digits only, at most 8.
    display: String,
}

impl Os {
    pub fn new(major: u32, minor: u32, build: u32, revision: u32, display: &str) -> Os {
        let display: String = display.chars().filter(char::is_ascii_alphanumeric).take(8).collect();
        Os { major, minor, build, revision, display }
    }
}

/// One monitor: its size in physical pixels and its DPI.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Monitor {
    pub width: i32,
    pub height: i32,
    pub dpi: u32,
    pub primary: bool,
}

/// The clipboard history's counts (02's REQ-298), when the engine runs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ClipCounts {
    pub total: u32,
    pub text: u32,
    pub image: u32,
    pub files: u32,
    pub pinned: u32,
}

/// How many of each kind of data the program holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub user_items: usize,
    pub aliases: usize,
    pub pinned: usize,
    pub recents: usize,
    /// Pairs of a query and an entry with a count (01's learning).
    pub learned: usize,
    pub disabled_entries: usize,
    pub disabled_actions: usize,
    pub command_hotkeys: usize,
    pub no_summon: usize,
    pub engines: usize,
    pub engines_enabled: usize,
    pub clipboard: Option<ClipCounts>,
}

impl Counts {
    /// The counts of the data as the program holds it.
    pub fn of(user: &UserData, prefs: &Prefs, actions: &ActionSettings, clipboard: Option<ClipCounts>) -> Counts {
        Counts {
            user_items: user.user_items.len(),
            aliases: user.aliases.values().map(Vec::len).sum(),
            pinned: user.pinned.len(),
            recents: user.recents.len(),
            learned: user.history.by_query.values().map(|m| m.len()).sum(),
            disabled_entries: prefs.disabled_entries.iter().count(),
            disabled_actions: actions.disabled.len(),
            command_hotkeys: prefs.command_hotkeys.iter().count(),
            no_summon: prefs.no_summon.iter().count(),
            engines: actions.engines.len(),
            engines_enabled: actions.engines.iter().filter(|e| e.enabled).count(),
            clipboard,
        }
    }
}

/// Everything the text says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Facts {
    pub version: &'static str,
    pub os: Os,
    pub monitors: Vec<Monitor>,
    pub counts: Counts,
    pub verbose_log: bool,
}

/// The text 复制诊断信息 puts on the clipboard.
pub fn text(f: &Facts) -> String {
    let mut out = String::from("FinalTools 诊断信息\n");
    out.push_str(&format!("版本：{}\n", f.version));
    let os = &f.os;
    let mut v = format!("Windows {}.{}.{}", os.major, os.minor, os.build);
    if os.revision > 0 {
        v.push_str(&format!(".{}", os.revision));
    }
    if !os.display.is_empty() {
        v.push_str(&format!("（{}）", os.display));
    }
    out.push_str(&format!("操作系统：{v}\n"));
    out.push_str(&format!("屏幕：{} 块\n", f.monitors.len()));
    for (i, m) in f.monitors.iter().enumerate() {
        let primary = if m.primary { "（主屏）" } else { "" };
        let scale = (u64::from(m.dpi) * 100 + 48) / 96;
        out.push_str(&format!("  屏幕 {}{primary}：{} × {}，DPI {}（{scale}%）\n", i + 1, m.width, m.height, m.dpi));
    }
    let c = &f.counts;
    out.push_str("数量：\n");
    for (label, n) in [
        ("自添条目", c.user_items),
        ("别名", c.aliases),
        ("固定", c.pinned),
        ("最近区", c.recents),
        ("学习记录", c.learned),
        ("停用的条目", c.disabled_entries),
        ("停用的动作", c.disabled_actions),
        ("指令快捷键", c.command_hotkeys),
        ("不呼出名单", c.no_summon),
    ] {
        out.push_str(&format!("  {label}：{n}\n"));
    }
    out.push_str(&format!("  搜索引擎：{}（启用 {}）\n", c.engines, c.engines_enabled));
    match c.clipboard {
        Some(k) => out.push_str(&format!(
            "  剪贴板历史：共 {} 条（文本 {}、图片 {}、文件 {}），置顶 {} 条\n",
            k.total, k.text, k.image, k.files, k.pinned
        )),
        None => out.push_str("  剪贴板历史：不可用\n"),
    }
    out.push_str(&format!("详细日志：{}\n", if f.verbose_log { "开" } else { "关" }));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use ft_actions_core::search::Engine;
    use ft_launcher_core::catalog::EntryKey;
    use ft_launcher_core::user::UserItem;

    const SECRET: &str = "secret-示例";

    /// User data, preferences and engines that hold the secret everywhere a string can be held.
    fn fixture() -> (UserData, Prefs, ActionSettings) {
        let mut user = UserData::default();
        user.user_items.push(UserItem { path: format!(r"C:\Users\someone\{SECRET}.txt"), is_dir: false });
        let key = EntryKey(format!("user|c:\\users\\someone\\{SECRET}.txt").into());
        user.aliases.insert(key.clone(), vec![SECRET.to_string(), "zb".into()]);
        user.pinned.push(key.clone());
        user.recents.push(key.clone());
        user.history.by_query.entry(SECRET.to_string()).or_default().insert(key, Default::default());
        let mut actions = ActionSettings::default();
        actions.engines.push(Engine::new(SECRET, &format!("https://example.com/{SECRET}?q={{q}}"), false).expect("valid"));
        (user, Prefs::default(), actions)
    }

    fn facts(display: &str) -> Facts {
        let (user, prefs, actions) = fixture();
        let clip = Some(ClipCounts { total: 10, text: 8, image: 1, files: 1, pinned: 2 });
        Facts {
            version: "0.0.0",
            os: Os::new(10, 0, 26_300, 1234, display),
            monitors: vec![
                Monitor { width: 2560, height: 1440, dpi: 144, primary: true },
                Monitor { width: 1920, height: 1080, dpi: 96, primary: false },
            ],
            counts: Counts::of(&user, &prefs, &actions, clip),
            verbose_log: false,
        }
    }

    #[test]
    fn the_text_holds_no_name_path_alias_or_query() {
        let t = text(&facts("24H2"));
        assert!(!t.contains(SECRET), "{t}");
        assert!(!t.contains("someone"), "{t}");
        assert!(!t.contains("example.com"), "{t}");
        assert!(!t.contains("zb"), "{t}");
        assert!(!t.contains(":\\"), "{t}");
    }

    #[test]
    fn the_display_version_keeps_letters_and_digits_only() {
        let t = text(&facts(&format!("{SECRET}/../x")));
        assert!(!t.contains(SECRET) && !t.contains('/'), "{t}");
        assert_eq!(Os::new(10, 0, 1, 0, "24H2 x").display, "24H2x");
    }

    #[test]
    fn the_text_says_version_system_screens_and_counts() {
        let t = text(&facts("24H2"));
        assert!(t.contains("版本：0.0.0\n"), "{t}");
        assert!(t.contains("操作系统：Windows 10.0.26300.1234（24H2）\n"), "{t}");
        assert!(t.contains("屏幕：2 块\n"), "{t}");
        assert!(t.contains("屏幕 1（主屏）：2560 × 1440，DPI 144（150%）\n"), "{t}");
        assert!(t.contains("屏幕 2：1920 × 1080，DPI 96（100%）\n"), "{t}");
        assert!(t.contains("自添条目：1\n") && t.contains("别名：2\n") && t.contains("固定：1\n"), "{t}");
        assert!(t.contains("最近区：1\n") && t.contains("学习记录：1\n"), "{t}");
        assert!(t.contains("搜索引擎：4（启用 3）\n"), "{t}");
        assert!(t.contains("剪贴板历史：共 10 条（文本 8、图片 1、文件 1），置顶 2 条\n"), "{t}");
        assert!(t.ends_with("详细日志：关\n"), "{t}");
    }
}
