//! 复制诊断信息 (REQ-436, SAFE-406): the text is built from numbers only. [`Facts`] holds no string taken from user
//! data, so no entry name, path, alias, search text or clipboard content can reach it; the Windows display version,
//! the one string from the system, is kept only as letters and digits.

use ft_common::lang::count;
use ft_common::{tr, trf};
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

/// How many notes there are (11's REQ-1138), and nothing else of them (11's SAFE-1105).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NoteCounts {
    pub kept: usize,
    /// In 最近删除.
    pub trashed: usize,
}

/// What 15 finds: how many of each kind, and of how many the text is known. Nothing else of them (15's SAFE-1505).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ShotCounts {
    pub shots: u64,
    pub films: u64,
    /// The other images.
    pub pictures: u64,
    pub read: u64,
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
    /// `None` while they are not read yet.
    pub notes: Option<NoteCounts>,
    /// `None` while they are not searched.
    pub shots: Option<ShotCounts>,
}

impl Counts {
    /// The counts of the data as the program holds it.
    pub fn of(user: &UserData, prefs: &Prefs, actions: &ActionSettings, clipboard: Option<ClipCounts>, notes: Option<NoteCounts>, shots: Option<ShotCounts>) -> Counts {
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
            notes,
            shots,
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

/// 剪贴板历史's counts, as the diagnostics and the 数据 page say them.
fn clip_counts(k: ClipCounts) -> String {
    trf!(
        zh: ("共 {} 条（文本 {}、图片 {}、文件 {}），置顶 {} 条", k.total, k.text, k.image, k.files, k.pinned),
        en: ("{} in total ({} text, {}, {}), {} pinned", k.total, k.text, count(k.image, "image", "images"), count(k.files, "file", "files"), k.pinned)
    )
}

/// 截图与录屏的搜索's counts, as the diagnostics and the 数据 page say them.
fn shot_counts(k: Option<ShotCounts>) -> String {
    let Some(k) = k else { return tr!("没有开启", "Off").to_string() };
    trf!(
        zh: ("截图 {} 张，录屏 {} 部，其他图片 {} 张，已识别 {} 张", k.shots, k.films, k.pictures, k.read),
        en: ("{}, {}, {}, text recognized in {}", count(k.shots, "screenshot", "screenshots"), count(k.films, "recording", "recordings"), count(k.pictures, "other image", "other images"), k.read)
    )
}

/// The text 复制诊断信息 puts on the clipboard.
pub fn text(f: &Facts) -> String {
    let mut out = String::from(tr!("FinalTools 诊断信息\n", "FinalTools diagnostics\n"));
    out.push_str(&trf!("版本：{}\n", "Version: {}\n", f.version));
    let os = &f.os;
    let mut v = format!("Windows {}.{}.{}", os.major, os.minor, os.build);
    if os.revision > 0 {
        v.push_str(&format!(".{}", os.revision));
    }
    if !os.display.is_empty() {
        v.push_str(&trf!("（{}）", " ({})", os.display));
    }
    out.push_str(&trf!("操作系统：{v}\n", "Operating system: {v}\n"));
    out.push_str(&trf!("屏幕：{} 块\n", "Displays: {}\n", f.monitors.len()));
    for (i, m) in f.monitors.iter().enumerate() {
        let primary = if m.primary { tr!("（主屏）", " (primary)") } else { "" };
        let scale = (u64::from(m.dpi) * 100 + 48) / 96;
        out.push_str(&trf!("  屏幕 {}{primary}：{} × {}，DPI {}（{scale}%）\n", "  Display {}{primary}: {} × {}, {} DPI ({scale}%)\n", i + 1, m.width, m.height, m.dpi));
    }
    let c = &f.counts;
    out.push_str(tr!("数量：\n", "Counts:\n"));
    for (label, n) in [
        (tr!("自添条目", "Items added"), c.user_items),
        (tr!("别名", "Aliases"), c.aliases),
        (tr!("固定", "Pinned"), c.pinned),
        (tr!("最近区", "Recent"), c.recents),
        (tr!("学习记录", "Learning records"), c.learned),
        (tr!("停用的条目", "Turned-off items"), c.disabled_entries),
        (tr!("停用的动作", "Turned-off actions"), c.disabled_actions),
        (tr!("应用与动作的快捷键", "App and action shortcuts"), c.command_hotkeys),
        (tr!("不呼出名单", "Do-Not-Summon List"), c.no_summon),
    ] {
        out.push_str(&trf!("  {label}：{n}\n", "  {label}: {n}\n"));
    }
    out.push_str(&trf!("  搜索引擎：{}（启用 {}）\n", "  Search engines: {} ({} on)\n", c.engines, c.engines_enabled));
    match c.clipboard {
        Some(k) => out.push_str(&trf!("  剪贴板历史：{}\n", "  Clipboard history: {}\n", clip_counts(k))),
        None => out.push_str(tr!("  剪贴板历史：不可用\n", "  Clipboard history: unavailable\n")),
    }
    match c.notes {
        Some(n) => out.push_str(&trf!("  笔记：{} 条，最近删除 {} 条\n", "  Notes: {}, recently deleted: {}\n", n.kept, n.trashed)),
        None => out.push_str(tr!("  笔记：还没有读完\n", "  Notes: still loading\n")),
    }
    out.push_str(&trf!("  截图与录屏的搜索：{}\n", "  Screenshot search: {}\n", shot_counts(c.shots)));
    out.push_str(&trf!("详细日志：{}\n", "Detailed log: {}\n", if f.verbose_log { tr!("开", "on") } else { tr!("关", "off") }));
    out
}

/// The bytes 使用历史 (最近区 and 学习记录) takes in `userdata.json`, estimated as the length of its compact JSON.
pub fn usage_bytes(user: &UserData) -> u64 {
    serde_json::to_vec(&(&user.recents, &user.history)).map_or(0, |v| v.len() as u64)
}

/// The 数据 page's readouts (REQ-431), one line each, without what they are of: the page says that over them.
pub mod readout {
    use ft_common::lang::count;
    use ft_common::{tr, trf};

    use super::{ClipCounts, Counts, NoteCounts, ShotCounts};
    use crate::clipfields::readout_size;

    /// 设置，以及应用与动作的数据: what the settings files and the rest of `userdata.json` hold, and their size.
    pub fn settings(c: &Counts, bytes: u64) -> String {
        let size = readout_size(bytes);
        trf!(
            zh: (
                "自添条目 {} 项，别名 {} 个，固定 {} 项，停用的条目 {} 项，停用的动作 {} 个，快捷键 {} 个；约 {size}",
                c.user_items, c.aliases, c.pinned, c.disabled_entries, c.disabled_actions, c.command_hotkeys
            ),
            en: (
                "{} added, {}, {} pinned, {} off, {} off, {}; about {size}",
                count(c.user_items, "item", "items"),
                count(c.aliases, "alias", "aliases"),
                c.pinned,
                count(c.disabled_entries, "item", "items"),
                count(c.disabled_actions, "action", "actions"),
                count(c.command_hotkeys, "shortcut", "shortcuts")
            )
        )
    }

    /// 使用历史: 最近区 and 学习记录, and their estimated share of `userdata.json`.
    pub fn usage(c: &Counts, bytes: u64) -> String {
        let size = readout_size(bytes);
        trf!(
            zh: ("最近区 {} 项，学习记录 {} 条；约 {size}", c.recents, c.learned),
            en: ("{} recent, {}; about {size}", c.recents, count(c.learned, "learning record", "learning records"))
        )
    }

    /// 剪贴板历史: 02's readouts (REQ-298), or that the history is not available.
    pub fn clipboard(r: Option<(ClipCounts, u64, u64)>) -> String {
        match r {
            Some((k, image, disk)) => {
                trf!("{}；图片 {}，磁盘占用 {}", "{}; images {}, on disk {}", super::clip_counts(k), readout_size(image), readout_size(disk))
            }
            None => tr!("不可用", "Unavailable").to_string(),
        }
    }

    /// 笔记 (11's REQ-1138): how many, and the space all their files take, those of 最近删除 included. `bytes` is `None` until it
    /// was counted.
    pub fn notes(n: Option<NoteCounts>, bytes: Option<u64>) -> String {
        let Some(n) = n else { return tr!("正在读取", "Loading").to_string() };
        let trashed = if n.trashed > 0 { trf!("，最近删除 {} 条", ", {} recently deleted", n.trashed) } else { String::new() };
        let size = bytes.map_or(tr!("正在计算占用空间", "calculating space used").to_string(), |b| trf!("磁盘占用 {}", "{} on disk", readout_size(b)));
        trf!(zh: ("{} 条{trashed}；{size}", n.kept), en: ("{}{trashed}; {size}", count(n.kept, "note", "notes")))
    }

    /// The index of the file search: how many files and folders are in it, and its size on the drive.
    pub fn files(names: u64, bytes: u64) -> String {
        trf!(zh: ("{names} 个文件和文件夹；磁盘占用 {}", readout_size(bytes)), en: ("{}; {} on disk", count(names, "file or folder", "files and folders"), readout_size(bytes)))
    }

    /// 截图与录屏的搜索: what is found, and the space the records and the recognized text take. Records are kept while it is off,
    /// too (15's REQ-1501).
    pub fn shots(n: Option<ShotCounts>, bytes: u64) -> String {
        trf!("{}；磁盘占用 {}", "{}; {} on disk", super::shot_counts(n), readout_size(bytes))
    }

    /// 日志: the files there are and their size together (REQ-431); in normal operation at most two of about 1 MB
    /// each (REQ-437). `bytes` has the crash records too.
    pub fn log(files: usize, bytes: u64, crashes: usize, troubles: usize) -> String {
        trf!(
            zh: ("{files} 个文件（正常情况下最多保留两个，各约 1 MB），崩溃记录 {crashes} 份，异常记录 {troubles} 份；共 {}", readout_size(bytes)),
            en: ("{} (normally at most two are kept, about 1 MB each), {}, {}; {} in total", count(files, "file", "files"), count(crashes, "crash record", "crash records"), count(troubles, "problem report", "problem reports"), readout_size(bytes))
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_log_readout_names_the_files_there_are() {
        assert_eq!(readout::log(0, 0, 0, 0), "0 个文件（正常情况下最多保留两个，各约 1 MB），崩溃记录 0 份，异常记录 0 份；共 0 B");
        assert_eq!(readout::log(2, 1536, 3, 1), "2 个文件（正常情况下最多保留两个，各约 1 MB），崩溃记录 3 份，异常记录 1 份；共 1.5 KB");
    }

    #[test]
    fn the_notes_readout_counts_the_deleted_ones_apart() {
        let n = |kept, trashed| Some(NoteCounts { kept, trashed });
        assert_eq!(readout::notes(None, None), "正在读取");
        assert_eq!(readout::notes(n(0, 0), None), "0 条；正在计算占用空间");
        assert_eq!(readout::notes(n(12, 0), Some(1536)), "12 条；磁盘占用 1.5 KB");
        assert_eq!(readout::notes(n(12, 3), Some(0)), "12 条，最近删除 3 条；磁盘占用 0 B");
    }

    #[test]
    fn the_shots_readout_says_what_is_found_and_what_it_takes() {
        use ft_common::lang::{with, Lang};
        let n = ShotCounts { shots: 182, films: 1, pictures: 27, read: 40 };
        assert_eq!(readout::shots(Some(n), 1536), "截图 182 张，录屏 1 部，其他图片 27 张，已识别 40 张；磁盘占用 1.5 KB");
        assert_eq!(readout::shots(None, 100), "没有开启；磁盘占用 100 B");
        with(Lang::En, || {
            assert_eq!(readout::shots(Some(n), 0), "182 screenshots, 1 recording, 27 other images, text recognized in 40; 0 B on disk");
            assert_eq!(readout::shots(None, 0), "Off; 0 B on disk");
        });
    }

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
            counts: Counts::of(&user, &prefs, &actions, clip, Some(NoteCounts { kept: 7, trashed: 2 }), Some(ShotCounts { shots: 5, films: 3, pictures: 4, read: 6 })),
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
    fn the_readouts_say_counts_and_sizes() {
        let (user, prefs, actions) = fixture();
        let c = Counts::of(&user, &prefs, &actions, None, None, None);
        let s = readout::settings(&c, 3 * 1024 + 512);
        assert!(s.contains("自添条目 1 项") && s.contains("别名 2 个") && s.ends_with("约 3.5 KB"), "{s}");
        assert_eq!(readout::usage(&c, 100), "最近区 1 项，学习记录 1 条；约 100 B");
        use ft_common::lang::{with, Lang};
        assert_eq!(with(Lang::En, || readout::usage(&c, 100)), "1 recent, 1 learning record; about 100 B");
        let one = Counts { aliases: 1, command_hotkeys: 1, ..c };
        let en = with(Lang::En, || readout::settings(&one, 1));
        assert!(en.contains(", 1 alias, ") && en.contains(" 1 shortcut;"), "{en}");
        assert_eq!(readout::clipboard(None), "不可用");
        assert_eq!(readout::files(12_345, 3 * 1024 * 1024), "12345 个文件和文件夹；磁盘占用 3.0 MB");
        let k = ClipCounts { total: 3, text: 2, image: 1, files: 0, pinned: 1 };
        assert_eq!(readout::clipboard(Some((k, 1024 * 1024, 0))), "共 3 条（文本 2、图片 1、文件 0），置顶 1 条；图片 1.0 MB，磁盘占用 0 B");
        assert!(!s.contains(SECRET) && !readout::usage(&c, 1).contains(SECRET));
        assert!(usage_bytes(&user) > 0);
        assert_eq!(usage_bytes(&UserData::default()), usage_bytes(&{
            let mut u = user.clone();
            u.clear_history();
            u
        }));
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
        assert!(t.contains("搜索引擎：4（启用 1）\n"), "{t}");
        assert!(t.contains("剪贴板历史：共 10 条（文本 8、图片 1、文件 1），置顶 2 条\n"), "{t}");
        assert!(t.contains("笔记：7 条，最近删除 2 条\n"), "{t}");
        assert!(t.contains("截图与录屏的搜索：截图 5 张，录屏 3 部，其他图片 4 张，已识别 6 张\n"), "{t}");
        assert!(t.ends_with("详细日志：关\n"), "{t}");
    }
}
