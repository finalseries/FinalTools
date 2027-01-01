//! The 应用与动作 page's model (REQ-417, REQ-419, REQ-424 to REQ-427): every command the program knows as one row, those only a
//! hotkey still names included, the filter by category, by having a hotkey and by name, what each row allows, and the list of aliases. Pure: the page draws what this gives and sends the edits
//! back to the app, which applies them through 01's session, `preferences.json` and 03's `actions.json`.

use std::collections::HashSet;

use ft_common::tr;
use ft_actions_core::registry::{Builtin, ContentKind, Named, CONTENT, NAMED};
use ft_actions_core::settings::ActionSettings;
use ft_common::matcher::Matcher;
use ft_common::name::IndexedName;
use ft_common::summon::Hotkey;
use ft_common::text::Query;
use ft_launcher_core::catalog::{EntryKey, LaunchTarget};
use ft_launcher_core::search::SearchSet;
use ft_launcher_core::session::key_name;
use ft_launcher_core::user::{AliasError, UserData};

use crate::prefs::Prefs;

/// The four kinds of command REQ-424 lists, in the order the page shows them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Category {
    /// An entry from the system's sources (01's REQ-20).
    System,
    /// 自添条目 (01's REQ-30).
    UserItem,
    /// 命名动作 (03's 2.1).
    Named,
    /// 内容动作 (03's 2.2).
    Content,
}

impl Category {
    pub const ALL: [Category; 4] = [Category::System, Category::UserItem, Category::Named, Category::Content];

    pub fn title(self) -> &'static str {
        match self {
            Category::System => tr!("应用", "Apps"),
            Category::UserItem => tr!("我添加的", "Added by Me"),
            Category::Named => tr!("动作", "Actions"),
            Category::Content => tr!("按内容出现的动作", "Content Actions"),
        }
    }
}

/// What the list can be narrowed to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Filter {
    #[default]
    All,
    Of(Category),
    /// Those with a hotkey: the list of the command hotkeys (REQ-417).
    Bound,
}

/// 全部, then each category, then 有快捷键.
pub const FILTERS: [Filter; 6] =
    [Filter::All, Filter::Of(Category::System), Filter::Of(Category::UserItem), Filter::Of(Category::Named), Filter::Of(Category::Content), Filter::Bound];

impl Filter {
    pub fn title(self) -> &'static str {
        match self {
            Filter::All => tr!("全部", "All"),
            Filter::Of(Category::System) => tr!("应用", "Apps"),
            Filter::Of(Category::UserItem) => tr!("我的", "Mine"),
            Filter::Of(Category::Named) => tr!("动作", "Actions"),
            Filter::Of(Category::Content) => tr!("按内容出现", "Content"),
            Filter::Bound => tr!("有快捷键", "Shortcuts"),
        }
    }

    fn lists(self, r: &Row) -> bool {
        match self {
            Filter::All => true,
            Filter::Of(c) => r.category == c,
            Filter::Bound => !r.hotkeys.is_empty(),
        }
    }
}

/// What a row is.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CommandId {
    Entry(EntryKey),
    Named(Named),
    Content(ContentKind),
}

impl CommandId {
    /// The key it is pinned, recent, aliased and bound by; a content action has none (03's REQ-305).
    pub fn key(&self) -> Option<EntryKey> {
        match self {
            CommandId::Entry(k) => Some(k.clone()),
            CommandId::Named(n) => Some(EntryKey::for_named(*n)),
            CommandId::Content(_) => None,
        }
    }

    /// The built-in action 03's switch turns off; `None` for an entry.
    pub fn builtin(&self) -> Option<Builtin> {
        match self {
            CommandId::Entry(_) => None,
            CommandId::Named(n) => Some(Builtin::Named(*n)),
            CommandId::Content(c) => Some(Builtin::Content(*c)),
        }
    }
}

/// One command as the overview shows it (REQ-424).
#[derive(Clone, Debug)]
pub struct Row {
    pub id: CommandId,
    pub category: Category,
    pub name: String,
    /// An entry's target: the file its open location selects, else what its launch hands to the system.
    pub location: Option<String>,
    /// `location` is a packaged app's id, which is no place.
    pub packaged: bool,
    pub aliases: Vec<String>,
    /// The command hotkeys bound to it, named as every text names a hotkey.
    pub hotkeys: Vec<String>,
    pub pinned: bool,
    pub disabled: bool,
    /// A user item whose path is gone (01's REQ-32).
    pub broken: bool,
    /// Nothing the program knows now: only its hotkeys are left (REQ-419).
    pub absent: Option<Absent>,
    /// Every name the search matches: the display name, aliases and synonyms of an entry, the lookup names of an action.
    names: Vec<IndexedName>,
}

/// Why a hotkey's command is not there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Absent {
    /// The catalog has not been read whole: it may still come.
    Reading,
    Gone,
}

/// Something a row may be asked to do (REQ-425, REQ-426).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Pin,
    Disable,
    Alias,
    Remove,
    /// 绑定快捷键 (REQ-425): a new command hotkey for the row.
    Bind,
    /// Its hotkeys given to another command (REQ-419).
    Retarget,
}

impl Row {
    /// A user item whose file is gone, or hotkeys whose command is: it stands before all others, to be seen to.
    pub fn needs_care(&self) -> bool {
        self.lost_file() || self.absent == Some(Absent::Gone)
    }

    /// A user item whose file is gone, which 全部移除 removes.
    pub fn lost_file(&self) -> bool {
        self.category == Category::UserItem && self.broken
    }

    /// What the row says under its name (REQ-424): that its file is gone or that it is disabled, its aliases, and where
    /// it is, the last cut to its file's name.
    pub fn note(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        parts.extend(self.absent.map(|a| a.title().to_string()));
        for (on, mark) in [(self.broken, text::MISSING), (self.disabled, text::DISABLED)] {
            if on {
                parts.push(mark.to_string());
            }
        }
        if !self.aliases.is_empty() {
            parts.push(format!("{}{}", text::ALIASES, self.aliases.join(tr!("、", ", "))));
        }
        parts.extend(self.location.as_deref().map(|l| if self.packaged { text::PACKAGED.to_string() } else { short_location(l) }));
        parts.join(text::JOIN)
    }

    /// Whether the row can be asked for `op`: only what it allows is offered.
    pub fn allows(&self, op: Op) -> bool {
        if self.absent.is_some() {
            return op == Op::Retarget;
        }
        match (op, &self.id) {
            // REQ-425: anything but a content action can be pinned and be a command hotkey's target; a disabled one too
            // (REQ-419: its row is marked and a press says it is disabled).
            (Op::Pin | Op::Bind, id) => !matches!(id, CommandId::Content(_)),
            (Op::Disable, id) => *id != CommandId::Named(Named::Settings),
            (Op::Alias, id) => matches!(id, CommandId::Entry(_)),
            (Op::Remove, _) => self.category == Category::UserItem,
            (Op::Retarget, _) => false,
        }
    }

    pub fn matches(&self, q: &Query, m: &mut Matcher) -> bool {
        self.names.iter().any(|n| m.is_match(q, n))
    }
}

impl Absent {
    pub fn title(self) -> &'static str {
        match self {
            Absent::Reading => text::UNKNOWN_OWNER.s(),
            Absent::Gone => text::LOST.s(),
        }
    }
}

/// A location as a row has room for: its first part and its last (`C:\…\7zFM.exe`).
fn short_location(location: &str) -> String {
    let parts: Vec<&str> = location.split('\\').collect();
    match parts.as_slice() {
        [first, _, .., last] if !first.is_empty() => format!("{first}\\…\\{last}"),
        // A share: its server is what tells one from another.
        ["", "", server, _, .., last] => format!("\\\\{server}\\…\\{last}"),
        _ => location.to_string(),
    }
}

/// What the rows are built from.
pub struct Inputs<'a> {
    /// Every entry, disabled ones included, with its aliases: 01's session's search set.
    pub entries: &'a SearchSet,
    pub user: &'a UserData,
    pub actions: &'a ActionSettings,
    pub prefs: &'a Prefs,
    /// Whether this build runs a named action; one it does not run shows nowhere, so not here either.
    pub runs: fn(Named) -> bool,
    /// The catalog has been read whole: a command it lacks is gone rather than not read yet.
    pub scanned: bool,
    /// The name every text gives a hotkey.
    pub hotkey_name: &'a dyn Fn(Hotkey) -> String,
}

/// Every command: the system entries, then the user items, each by name; then the named and the content actions in
/// their tables' order; then what only a hotkey names, in the hotkeys' order.
pub fn rows(i: &Inputs<'_>) -> Vec<Row> {
    // The launcher limits how many pins it shows, not how many it stores. Keep short lists allocation-free.
    let pins = &i.user.pinned;
    let pin_index = (pins.len() > 64).then(|| pins.iter().collect::<HashSet<_>>());
    let is_pinned = |key: &EntryKey| match &pin_index {
        Some(index) => index.contains(key),
        None => pins.contains(key),
    };
    let hotkeys_of = |key: &EntryKey| -> Vec<String> {
        i.prefs.command_hotkeys.iter().filter(|c| c.target.key() == key).map(|c| (i.hotkey_name)(c.hotkey)).collect()
    };
    let mut entries: Vec<Row> = i
        .entries
        .items
        .iter()
        .map(|item| {
            let e = &item.entry;
            let location = e.location.clone().or_else(|| match e.launch_target() {
                LaunchTarget::ShellFile { file, .. } => Some(file.clone()),
                LaunchTarget::Packaged { app_id } => Some(app_id.clone()),
            });
            let mut names = vec![e.name.clone()];
            names.extend(e.synonyms.iter().cloned());
            names.extend(item.aliases.iter().map(|a| a.name.clone()));
            Row {
                id: CommandId::Entry(e.key.clone()),
                category: if e.is_system() { Category::System } else { Category::UserItem },
                name: e.name.display.to_string(),
                location,
                packaged: e.location.is_none() && matches!(e.launch_target(), LaunchTarget::Packaged { .. }),
                aliases: item.aliases.iter().map(|a| a.text.to_string()).collect(),
                hotkeys: hotkeys_of(&e.key),
                pinned: is_pinned(&e.key),
                disabled: i.prefs.disabled_entries.contains(&e.key),
                broken: e.broken,
                absent: None,
                names,
            }
        })
        .collect();
    entries.sort_by(|a, b| (a.category, &a.name, &a.id).cmp(&(b.category, &b.name, &b.id)));
    let named = NAMED.iter().filter(|r| (i.runs)(r.action)).map(|r| {
        let key = EntryKey::for_named(r.action);
        Row {
            id: CommandId::Named(r.action),
            category: Category::Named,
            name: r.display.to_string(),
            location: None,
            packaged: false,
            aliases: Vec::new(),
            hotkeys: hotkeys_of(&key),
            pinned: is_pinned(&key),
            disabled: r.action != Named::Settings && !i.actions.enabled(r.action),
            broken: false,
            absent: None,
            names: r.names.iter().map(|n| IndexedName::new(n)).collect(),
        }
    });
    let content = CONTENT.iter().map(|r| Row {
        id: CommandId::Content(r.kind),
        category: Category::Content,
        name: r.display.to_string(),
        location: None,
        packaged: false,
        aliases: Vec::new(),
        hotkeys: Vec::new(),
        pinned: false,
        disabled: !i.actions.enabled(Builtin::Content(r.kind)),
        broken: false,
        absent: None,
        names: r.names.iter().map(|n| IndexedName::new(n)).collect(),
    });
    entries.extend(named);
    entries.extend(content);
    let known: HashSet<EntryKey> = entries.iter().filter_map(|r| r.id.key()).collect();
    let mut seen = HashSet::new();
    let absent = i.prefs.command_hotkeys.iter().map(|c| c.target.key()).filter(|k| !known.contains(k) && seen.insert(*k)).map(|key| {
        let name = key_name(key);
        Row {
            id: CommandId::Entry(key.clone()),
            category: match key.as_str().split_once('|') {
                Some(("item", _)) => Category::UserItem,
                Some(("action", _)) => Category::Named,
                _ => Category::System,
            },
            location: None,
            packaged: false,
            aliases: Vec::new(),
            hotkeys: hotkeys_of(key),
            pinned: false,
            disabled: false,
            broken: false,
            // An action this build does not run comes with no scan.
            absent: Some(if i.scanned || key.named().is_some() { Absent::Gone } else { Absent::Reading }),
            names: vec![IndexedName::new(&name)],
            name,
        }
    });
    entries.extend(absent.collect::<Vec<_>>());
    entries
}

/// The rows the page lists for a filter and a search text, by index into `rows`, in their order.
/// A text that is empty after REQ-41 folding filters nothing; otherwise a row is listed when 01's matcher (01's 2.5)
/// matches any of its names.
pub fn filter(rows: &[Row], filter: Filter, query: &str, m: &mut Matcher) -> Vec<usize> {
    let q = Query::parse(query);
    rows.iter()
        .enumerate()
        .filter(|(_, r)| filter.lists(r))
        .filter(|(_, r)| q.as_ref().is_none_or(|q| r.matches(q, m)))
        .map(|(i, _)| i)
        .collect()
}

/// The rows of the list under one name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    /// What waits for the person ([`Row::needs_care`]).
    Broken,
    Of(Category),
}

impl Group {
    pub fn title(self) -> &'static str {
        match self {
            Group::Broken => text::BROKEN_TITLE.s(),
            Group::Of(c) => c.title(),
        }
    }
}

/// `shown` (the rows listed, in the order of [`rows`]) in the groups of the page: what needs care first, then each category;
/// a group with no row is left out.
pub fn grouped(rows: &[Row], shown: &[usize]) -> Vec<(Group, Vec<usize>)> {
    let of = |r: &Row| if r.needs_care() { Group::Broken } else { Group::Of(r.category) };
    std::iter::once(Group::Broken)
        .chain(Category::ALL.map(Group::Of))
        .map(|g| (g, shown.iter().copied().filter(|&i| of(&rows[i]) == g).collect::<Vec<_>>()))
        .filter(|(_, rows)| !rows.is_empty())
        .collect()
}

/// The user items whose path is gone, which 全部移除 removes.
pub fn broken_items(rows: &[Row]) -> Vec<EntryKey> {
    rows.iter()
        .filter(|r| r.lost_file())
        .filter_map(|r| r.id.key())
        .collect()
}

/// One alias with its entry (REQ-427).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AliasRow {
    pub key: EntryKey,
    pub alias: String,
    /// The entry's name; `None` when the entry is not there.
    pub owner: Option<String>,
    /// The entry is gone: the catalog has been read whole and holds no such entry.
    pub lost: bool,
}

impl AliasRow {
    /// What the alias belongs to: the entry's name; the identity its key keeps (a path, or a source's own id) when the
    /// entry is gone, which is said; that it is being read while the catalog is not read whole.
    pub fn owner_line(&self) -> String {
        match (&self.owner, self.lost) {
            (Some(owner), _) => owner.clone(),
            (None, true) => {
                let k = self.key.as_str();
                format!("{}{}{}", text::LOST, text::JOIN, k.split_once('|').map_or(k, |(_, rest)| rest))
            }
            (None, false) => text::UNKNOWN_OWNER.to_string(),
        }
    }
}

/// Every alias, by entry name and then in the entry's own order. `scanned`: the catalog has been read whole, so an
/// entry it lacks is gone rather than not read yet.
pub fn alias_rows(entries: &SearchSet, user: &UserData, scanned: bool) -> Vec<AliasRow> {
    let mut out: Vec<AliasRow> = Vec::new();
    for (key, list) in &user.aliases {
        let owner = entries.get(key).map(|i| i.entry.name.display.to_string());
        let lost = owner.is_none() && scanned;
        out.extend(list.iter().map(|a| AliasRow { key: key.clone(), alias: a.clone(), owner: owner.clone(), lost }));
    }
    out.sort_by(|a, b| (a.owner.is_none(), &a.owner, &a.key).cmp(&(b.owner.is_none(), &b.owner, &b.key)));
    out
}

/// The line for an alias refused by 01's rule.
pub fn alias_refusal(e: &AliasError) -> String {
    match e {
        AliasError::Empty => text::ALIAS_EMPTY.to_string(),
        AliasError::Same(old) => text::alias_same(old),
        AliasError::NoSuchAlias => text::NO_SUCH_ALIAS.to_string(),
    }
}

/// The page's texts (REQ-424 to REQ-427).
pub mod text {
    use ft_common::lang::{count, Text};
    use ft_common::trf;

    pub const TITLE: Text = Text::new("应用与动作", "Apps & Actions");
    pub const QUERY: Text = Text::new("查找应用或动作", "Search apps and actions");
    pub const NO_MATCH: Text = Text::new("没有匹配的应用或动作", "No matching apps or actions");
    pub const NO_HOTKEYS: Text = Text::new("还没有快捷键。选一个应用或动作，再点「录制…」。", "No shortcuts yet. Select an app or action, then click “Record…”.");
    pub const NO_ITEMS: Text = Text::new("还没有添加。点「+」添加文件或文件夹，也可以把它们拖到这里。", "Nothing here yet. Click “+” to add a file or folder, or drag it here.");
    pub const BROKEN_TITLE: Text = Text::new("需要处理", "Needs Attention");
    pub const REMOVE_BROKEN: Text = Text::new("全部移除…", "Remove All…");
    pub const ADD_FILE: Text = Text::new("添加文件…", "Add File…");
    pub const ADD_FOLDER: Text = Text::new("添加文件夹…", "Add Folder…");
    pub const DISABLED: Text = Text::new("已停用", "Off");
    pub const MISSING: Text = Text::new("找不到文件", "File not found");
    pub const PACKAGED: Text = Text::new("Windows 应用", "Windows App");
    pub const ALIASES: Text = Text::new("别名 ", "Aliases ");
    pub const JOIN: &str = " · ";

    pub const MISSING_FILE: Text = Text::new("找不到这个文件", "This File Can’t Be Found");
    pub const MISSING_NOTE: Text = Text::new("它可能被移动、改名或删除了。文件回到原来的位置后就能再用。", "It may have been moved, renamed, or deleted. If you put it back, this item works again.");
    pub const ABSENT_NOTE: Text = Text::new("它可能被卸载或移除了，按下快捷键只会提示失败。装回来后快捷键就能再用；也可以把快捷键换给别的应用或动作，或者删除。", "It may have been uninstalled or removed, so its shortcut only shows an error. If it comes back, the shortcut works again. You can also give the shortcut to another app or action, or delete it.");
    pub const HOTKEY: Text = Text::new("快捷键", "Shortcut");
    pub const HOTKEY_NOTE: Text = Text::new("在任何窗口按下，直接打开或执行。", "Press the shortcut in any window to open or run this.");
    /// Under a row's name: one of its hotkeys is not in force (REQ-416 ③).
    pub const HOTKEY_OFF: Text = Text::new("快捷键不可用", "Shortcut unavailable");
    pub const RECORD: Text = Text::new("录制…", "Record…");
    pub const RECORD_MORE: Text = Text::new("再加一个…", "Add Another…");
    pub const ALIAS: Text = Text::new("别名", "Alias");
    pub const ALIAS_NOTE: Text = Text::new("在输入窗里输入别名也能找到它。", "You can also type an alias in the launcher to find this.");
    pub const ADD_ALIAS: Text = Text::new("添加…", "Add…");
    pub const PIN: Text = Text::new("固定", "Pin");
    pub const PIN_NOTE: Text = Text::new("一打开输入窗就能看到。", "Appears as soon as you open the launcher.");
    pub const ENABLE: Text = Text::new("启用", "Turn On");
    /// The switch: it names what is on or off, and [`ENABLE`] is the menu's verb.
    pub const ENABLED: Text = Text::new("启用", "Use this");
    pub const ENABLE_NOTE: Text = Text::new("关闭后搜索不到，快捷键也不会执行它；其他设置都会保留。", "When this is off, it doesn’t appear in search and its shortcut doesn’t work. Its other settings are kept.");
    pub const LOCATION: Text = Text::new("位置", "Location");
    pub const REMOVE: Text = Text::new("移除…", "Remove…");

    pub const MENU_UNPIN: Text = Text::new("取消固定", "Unpin");
    pub const MENU_DISABLE: Text = Text::new("停用", "Turn Off");
    pub const MENU_RECORD: Text = Text::new("录制快捷键…", "Record Shortcut…");
    pub const MENU_ALIAS: Text = Text::new("添加别名…", "Add Alias…");

    pub const ALIASES_TITLE: Text = Text::new("全部别名", "All Aliases");
    pub const NO_ALIASES: Text = Text::new("还没有别名", "No Aliases");
    pub const NEW_ALIAS: Text = Text::new("添加别名…", "Add Alias…");
    pub const PICK_ENTRY: Text = Text::new("给哪个应用或文件添加别名？", "Choose an app or file for the alias");
    pub const DONE: Text = Text::new("完成", "Done");
    pub const LOST: Text = Text::new("条目已经不在了", "This item no longer exists");
    /// The entry of an alias while the catalog is still being read.
    pub const UNKNOWN_OWNER: Text = Text::new("正在读取条目…", "Loading items…");
    pub const NO_SUCH_ALIAS: Text = Text::new("这个别名已经不在了。", "This alias no longer exists.");

    pub const CANCEL: Text = Text::new("取消", "Cancel");
    pub const CONFIRM_REMOVE: Text = Text::new("移除", "Remove");
    pub const REMOVE_ALL: Text = Text::new("全部移除", "Remove All");
    pub const NO_DISABLE_SETTINGS: Text = Text::new("「FinalTools 设置」不能停用。", "“FinalTools Settings” can’t be turned off.");
    pub const NO_BROKEN: Text = Text::new("没有找不到文件的条目。", "No items have missing files.");
    /// While 全部移除 checks the items again before it removes them.
    pub const CHECKING: Text = Text::new("正在确认这些条目是否仍然失效…", "Checking whether these files are still missing…");
    /// The failed items are no longer the ones the confirm row named: it asks again with the new count.
    pub const BROKEN_CHANGED: Text = Text::new("找不到文件的条目有变化，请重新确认。", "The list of items with missing files has changed. Confirm again.");
    /// 全部移除 while its last check is still pending. It does not promise that waiting helps: a check that
    /// never returns stays pending until the page goes, so it says what lets the user try again.
    pub const CHECK_PENDING: Text = Text::new("上一次的确认还没有结束，不能再次确认。切换到其他页面再回来，或重新打开设置，即可重新开始。", "The last check is still in progress, so another one can’t start. To start over, go to another page and back, or reopen Settings.");
    /// The check could not start, or ended without an answer.
    pub const CHECK_LOST: Text = Text::new("确认没有完成，未移除任何条目。", "The check couldn’t be completed. No items were removed.");
    /// A 移除 question whose item changed since it was shown: the click removed nothing and the row is shown again.
    pub const ITEM_CHANGED: Text = Text::new("这个条目有变化，请重新确认。", "This item has changed. Confirm again.");
    /// A check's answer came while another confirm row is open: nothing was removed, and that row stays.
    pub const CHANGED_DURING_CHECK: Text = Text::new("确认期间条目有变化，未移除任何条目。", "Items changed during the check. No items were removed.");
    pub const ALIAS_EMPTY: Text = Text::new("别名不能为空。", "Enter an alias.");
    pub const GONE: Text = Text::new("这一项已经不在了。", "This item no longer exists.");

    pub fn exists(name: &str) -> String {
        trf!("「{name}」已经添加过了。", "“{name}” is already added.")
    }

    /// After adding: `added` new items, `existing` already there.
    pub fn added(added: usize, existing: usize) -> String {
        if existing == 0 {
            trf!(zh: ("已添加 {added} 个条目。"), en: ("Added {}.", count(added, "item", "items")))
        } else {
            trf!(zh: ("已添加 {added} 个条目，{existing} 个已经存在。"), en: ("Added {}. {existing} already there.", count(added, "item", "items")))
        }
    }

    pub fn confirm_remove(name: &str) -> String {
        trf!("移除「{name}」？", "Remove “{name}”?")
    }

    pub fn confirm_remove_broken(n: usize) -> String {
        trf!(zh: ("移除 {n} 个找不到文件的条目？"), en: ("Remove {} with missing files?", count(n, "item", "items")))
    }

    /// What goes with a removal, and what does not.
    pub const REMOVE_NOTE: Text = Text::new("别名、固定和使用记录会一并删除。磁盘上的文件不会被删除。", "Its aliases, pin, and usage history will also be removed. Files on your disk won’t be deleted.");

    pub fn removed(n: usize) -> String {
        trf!(zh: ("已移除 {n} 个条目。"), en: ("Removed {}.", count(n, "item", "items")))
    }

    /// Items the check could not say were gone: nothing is removed.
    pub fn unknown_paths(n: usize) -> String {
        trf!(zh: ("有 {n} 个条目无法确认文件是否还在，未移除任何条目。"), en: ("FinalTools can’t tell whether the files of {} still exist. No items were removed.", count(n, "item", "items")))
    }

    /// Picked items the system gave no file system path for, left out.
    pub fn unreadable(n: usize) -> String {
        trf!(zh: ("{n} 个所选项目没有文件路径，未添加。"), en: ("Not added because they have no file path: {}.", count(n, "selected item", "selected items")))
    }

    pub fn alias_same(old: &str) -> String {
        trf!("与这个条目已有的别名「{old}」相同。", "This is the same as the existing alias “{old}”.")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prefs::{CommandHotkey, CommandHotkeys, CommandTarget, DisabledEntries};
    use ft_launcher_core::catalog::{CatalogBuilder, RawItem, RawTarget, ScanOutcome, SourceId, SOURCES};

    fn app(name: &str) -> RawItem {
        RawItem {
            source: SourceId::StartMenuUser,
            file: Some(format!(r"C:\Menu\{name}.lnk")),
            display_name: name.into(),
            target: RawTarget::File { path: format!(r"C:\Apps\{name}.exe"), arguments: String::new(), working_dir: String::new() },
        }
    }

    struct World {
        apps: Vec<RawItem>,
        missing: HashSet<EntryKey>,
        set: SearchSet,
        user: UserData,
        actions: ActionSettings,
        prefs: Prefs,
        scanned: bool,
    }

    impl World {
        fn new(apps: &[&str], items: &[&str], missing: &[&str]) -> World {
            let mut user = UserData::default();
            for p in items {
                user.add_user_item(p, false);
            }
            let mut w = World {
                apps: apps.iter().map(|a| app(a)).collect(),
                missing: missing.iter().map(|p| EntryKey::for_user_item(p)).collect(),
                set: SearchSet::default(),
                user,
                actions: ActionSettings::default(),
                prefs: Prefs::default(),
                scanned: true,
            };
            w.reset();
            w
        }

        /// The search set again, after the user data changed.
        fn reset(&mut self) {
            let mut b = CatalogBuilder::new();
            for src in SOURCES {
                let list = if src == SourceId::StartMenuUser { self.apps.clone() } else { Vec::new() };
                b.apply(src, ScanOutcome::Ok(list));
            }
            self.set = SearchSet::new(&b.build(), &self.user, &self.missing);
        }

        fn key_of(&self, name: &str) -> EntryKey {
            self.set.items.iter().find(|i| &*i.entry.name.display == name).unwrap().entry.key.clone()
        }

        fn rows(&self) -> Vec<Row> {
            let name = |hk: Hotkey| format!("vk{}", hk.virtual_key);
            rows(&Inputs { entries: &self.set, user: &self.user, actions: &self.actions, prefs: &self.prefs, runs: |_| true, scanned: self.scanned, hotkey_name: &name })
        }
    }

    fn by_name<'a>(rows: &'a [Row], name: &str) -> &'a Row {
        rows.iter().find(|r| r.name == name).unwrap_or_else(|| panic!("{name}"))
    }

    #[test]
    fn req_424_every_command_in_four_categories() {
        let w = World::new(&["Bravo", "Alpha"], &[r"C:\Docs\note.txt"], &[]);
        let rows = w.rows();
        let cats: Vec<(Category, &str)> = rows.iter().map(|r| (r.category, r.name.as_str())).collect();
        assert_eq!(&cats[..3], &[(Category::System, "Alpha"), (Category::System, "Bravo"), (Category::UserItem, "note.txt")]);
        assert_eq!(rows.iter().filter(|r| r.category == Category::Named).count(), NAMED.len());
        assert_eq!(rows.iter().filter(|r| r.category == Category::Content).count(), CONTENT.len());
        assert_eq!(by_name(&rows, "Alpha").location.as_deref(), Some(r"C:\Apps\Alpha.exe"));
        assert_eq!(by_name(&rows, "note.txt").location.as_deref(), Some(r"C:\Docs\note.txt"));
        assert_eq!(by_name(&rows, "关机").location, None);
    }

    #[test]
    fn req_424_a_row_shows_aliases_hotkeys_pin_and_disabled() {
        let mut w = World::new(&["Alpha"], &[r"C:\gone.txt"], &[r"C:\gone.txt"]);
        let alpha = w.key_of("Alpha");
        w.user.add_alias(&alpha, "aa");
        w.user.add_alias(&alpha, "bb");
        w.user.pin(&alpha);
        w.reset();
        w.prefs.disabled_entries = DisabledEntries::new([alpha.clone()]).unwrap();
        let k = Hotkey { ctrl: true, alt: true, shift: false, win: false, virtual_key: 0x4B };
        w.prefs.command_hotkeys = CommandHotkeys::new(vec![CommandHotkey { hotkey: k, target: CommandTarget::new(alpha.clone()).unwrap() }]).unwrap();
        w.actions.disabled.insert(Builtin::Named(Named::ShutDown));
        let rows = w.rows();
        let a = by_name(&rows, "Alpha");
        assert_eq!(a.note(), r"已停用 · 别名 aa、bb · C:\…\Alpha.exe");
        assert!(a.pinned && a.disabled);
        assert_eq!(a.hotkeys, ["vk75"]);
        assert_eq!(by_name(&rows, "gone.txt").note(), r"找不到文件 · C:\gone.txt");
        assert_eq!(by_name(&rows, "关机").note(), "已停用");
        assert_eq!(broken_items(&rows), vec![EntryKey::for_user_item(r"C:\gone.txt")]);
    }

    #[test]
    fn req_424_long_pin_lists_preserve_row_order_and_membership() {
        let mut w = World::new(&["Bravo", "Alpha"], &[r"C:\Docs\note.txt"], &[]);
        let alpha = w.key_of("Alpha");
        w.user.pinned = vec![EntryKey::for_named(Named::Settings), alpha.clone(), alpha];
        let flags = |w: &World| w.rows().into_iter().map(|r| (r.id, r.pinned)).collect::<Vec<_>>();
        let expected = flags(&w);
        assert_eq!(expected.iter().filter(|(_, pinned)| *pinned).count(), 2);

        let missing = (0..100).map(|n| EntryKey::new(format!("missing-{n}")));
        w.user.pinned.splice(..0, missing);
        assert_eq!(flags(&w), expected);
    }

    /// What needs care stands first and only there; the others by category; a group with nothing in it is not named.
    #[test]
    fn the_rows_in_their_groups() {
        let w = World::new(&["Alpha"], &[r"C:\a.txt", r"C:\gone.txt"], &[r"C:\gone.txt"]);
        let rows = w.rows();
        let named = |shown: &[usize]| grouped(&rows, shown).into_iter().map(|(g, r)| (g.title(), r.iter().map(|&i| rows[i].name.as_str()).collect::<Vec<_>>())).collect::<Vec<_>>();
        let of = |c| filter(&rows, c, "", &mut Matcher::new());
        let all = named(&of(Filter::All));
        assert_eq!(all[..3], [("需要处理", vec!["gone.txt"]), ("应用", vec!["Alpha"]), ("我添加的", vec!["a.txt"])]);
        assert_eq!(all[3..].iter().map(|(t, _)| *t).collect::<Vec<_>>(), ["动作", "按内容出现的动作"]);
        assert_eq!(named(&of(Filter::Of(Category::UserItem))), [("需要处理", vec!["gone.txt"]), ("我添加的", vec!["a.txt"])]);
        assert!(named(&[]).is_empty());
    }

    #[test]
    fn a_location_is_cut_to_its_ends() {
        for (whole, short) in [
            (r"C:\Program Files\7-Zip\7zFM.exe", r"C:\…\7zFM.exe"),
            (r"C:\Tools\a.exe", r"C:\…\a.exe"),
            (r"C:\a.exe", r"C:\a.exe"),
            (r"\\nas\share\docs\a.txt", r"\\nas\…\a.txt"),
            (r"\\nas\a.txt", r"\\nas\a.txt"),
            (r"C:\wow!\a.txt", r"C:\…\a.txt"),
            ("https://example.com/a!b", "https://example.com/a!b"),
        ] {
            assert_eq!(short_location(whole), short, "{whole}");
        }
        // Only what the catalog holds as a packaged app is called one.
        let w = World::new(&["Alpha"], &[], &[]);
        let mut row = by_name(&w.rows(), "Alpha").clone();
        assert!(!row.packaged);
        row.location = Some("Microsoft.WindowsCalculator_8wekyb3d8bbwe!App".to_string());
        row.packaged = true;
        assert_eq!(row.note(), text::PACKAGED);
    }

    #[test]
    fn req_424_filter_keeps_the_same_rows_as_ranked_matching() {
        let mut w = World::new(&["Quarterly Financial Report", "音乐", "微信--App++", "银行"], &[r"C:\Docs\report.xlsx"], &[]);
        w.user.add_alias(&w.key_of("银行"), "Quarterly");
        w.reset();
        let rows = w.rows();
        let mut ranked = Matcher::new();
        let mut predicate = Matcher::new();
        for text in ["Ｑ uar", "report", ".xls", "qfr", "yinyue", "yinhang", "yh", "wxapp", "weixin--app++", "wx-app", "zyz"] {
            let q = Query::parse(text).unwrap();
            let expected: Vec<_> = rows.iter().enumerate()
                .filter(|(_, row)| row.names.iter().any(|n| ranked.match_name(&q, n).is_some()))
                .map(|(i, _)| i)
                .collect();
            assert_eq!(filter(&rows, Filter::All, text, &mut predicate), expected, "{text}");
        }
    }

    #[test]
    fn req_424_filter_by_category_and_by_name() {
        let mut w = World::new(&["Alpha", "Bravo"], &[r"C:\Docs\note.txt"], &[]);
        let bravo = w.key_of("Bravo");
        w.user.add_alias(&bravo, "browser");
        w.reset();
        let rows = w.rows();
        let mut m = Matcher::new();
        let names = |ix: Vec<usize>| ix.into_iter().map(|i| rows[i].name.clone()).collect::<Vec<_>>();
        assert_eq!(names(filter(&rows, Filter::Of(Category::System), "", &mut m)), ["Alpha", "Bravo"]);
        assert_eq!(names(filter(&rows, Filter::Of(Category::UserItem), "  ", &mut m)), ["note.txt"]);
        assert_eq!(names(filter(&rows, Filter::All, "browser", &mut m)), ["Bravo"], "an alias finds its entry");
        assert_eq!(names(filter(&rows, Filter::All, "ＡＬＰ", &mut m)), ["Alpha"], "REQ-41 folding");
        assert_eq!(names(filter(&rows, Filter::Of(Category::Named), "guanji", &mut m)), ["关机"], "01's readings");
        assert_eq!(names(filter(&rows, Filter::Of(Category::Named), "Shutdown", &mut m)), ["关机"], "every lookup name");
        assert_eq!(names(filter(&rows, Filter::Of(Category::Content), "Open URL", &mut m)), ["打开网址"]);
        assert!(filter(&rows, Filter::Of(Category::Content), "Alpha", &mut m).is_empty());
        assert_eq!(filter(&rows, Filter::All, "", &mut m).len(), rows.len());
    }

    #[test]
    fn localized_system_settings_and_finaltools_are_both_searchable() {
        let mut w = World::new(&["设置", "calc"], &[], &[]);
        w.apps[0].target = RawTarget::Packaged { app_id: "Windows.ImmersiveControlPanel_123!App".into() };
        w.reset();
        let rows = w.rows();
        for q in ["setting", "設定"] {
            let found = filter(&rows, Filter::All, q, &mut Matcher::new());
            let names: Vec<_> = found.iter().map(|&i| rows[i].name.as_str()).collect();
            assert!(names.contains(&"设置") && names.contains(&"FinalTools 设置"));
        }
        assert!(filter(&rows, Filter::Of(Category::System), "计算器", &mut Matcher::new()).is_empty());
        assert_eq!(text::NO_DISABLE_SETTINGS, "「FinalTools 设置」不能停用。");
    }

    #[test]
    fn req_425_what_each_row_allows() {
        let w = World::new(&["Alpha"], &[r"C:\x.txt"], &[]);
        let rows = w.rows();
        let settings = by_name(&rows, "FinalTools 设置");
        assert!(!settings.allows(Op::Disable), "K-420, SAFE-401");
        let url = by_name(&rows, "打开网址");
        let all = [Op::Pin, Op::Disable, Op::Alias, Op::Remove, Op::Bind];
        assert!(rows.iter().all(|r| !r.allows(Op::Retarget)), "one hotkey at a time, by its own menu");
        let allowed = |r: &Row| all.map(|op| r.allows(op));
        assert_eq!(allowed(settings), [true, false, false, false, true]);
        assert_eq!(allowed(url), [false, true, false, false, false]);
        assert_eq!(allowed(by_name(&rows, "关机")), [true, true, false, false, true]);
        assert_eq!(allowed(by_name(&rows, "Alpha")), [true, true, true, false, true]);
        assert_eq!(allowed(by_name(&rows, "x.txt")), [true, true, true, true, true]);
        assert_eq!(by_name(&rows, "关机").id.key(), Some(EntryKey::for_named(Named::ShutDown)));
        assert_eq!(url.id.key(), None);
        assert_eq!(url.id.builtin(), Some(Builtin::Content(ContentKind::OpenUrl)));
    }

    #[test]
    fn req_427_aliases_with_their_entries_and_lost_ones() {
        let mut w = World::new(&["Alpha"], &[], &[]);
        let alpha = w.key_of("Alpha");
        w.user.add_alias(&alpha, "zz");
        w.user.add_alias(&EntryKey::new("lnk|gone"), "old");
        let rows = alias_rows(&w.set, &w.user, true);
        assert_eq!(rows.iter().map(|r| (r.alias.as_str(), r.owner_line())).collect::<Vec<_>>(), [("zz", "Alpha".to_string()), ("old", "条目已经不在了 · gone".to_string())]);
        let loading = alias_rows(&w.set, &w.user, false);
        assert!(!loading[1].lost, "not lost before the catalog is read whole");
        assert_eq!(loading[1].owner_line(), "正在读取条目…");
        assert_eq!(alias_refusal(&AliasError::Same("Web".into())), "与这个条目已有的别名「Web」相同。");
        assert_eq!(alias_refusal(&AliasError::Empty), "别名不能为空。");
    }

    #[test]
    fn texts() {
        assert_eq!(text::added(2, 0), "已添加 2 个条目。");
        assert_eq!(text::added(1, 1), "已添加 1 个条目，1 个已经存在。");
        assert_eq!(text::exists("a.txt"), "「a.txt」已经添加过了。");
        assert_eq!(text::confirm_remove_broken(3), "移除 3 个找不到文件的条目？");
        assert_eq!(FILTERS.map(Filter::title), ["全部", "应用", "我的", "动作", "按内容出现", "有快捷键"]);
        assert_eq!(text::unreadable(2), "2 个所选项目没有文件路径，未添加。");
        assert_eq!(text::unknown_paths(1), "有 1 个条目无法确认文件是否还在，未移除任何条目。");
    }

    /// REQ-425's 绑定快捷键: offered for entries, user items and named actions, a disabled one included; never for a
    /// content action.
    #[test]
    fn every_command_but_a_content_action_can_be_bound() {
        let mut w = World::new(&["Alpha"], &[r"C:\x.txt"], &[]);
        w.prefs.disabled_entries = DisabledEntries::new([w.key_of("Alpha")]).unwrap();
        let rows = w.rows();
        assert!(by_name(&rows, "Alpha").disabled);
        for r in &rows {
            assert_eq!(r.allows(Op::Bind), r.category != Category::Content, "{}", r.name);
        }
        assert!(rows.iter().any(|r| r.category == Category::Content), "a content action is listed");
        assert!(rows.iter().any(|r| r.category == Category::Named), "a named action is listed");
    }

    /// REQ-417, REQ-419: 有快捷键 lists what has a hotkey, in the page's groups. One whose command is gone keeps a row of its own
    /// before the others, from which its hotkeys can be given to another command and nothing else; 全部移除 leaves it
    /// alone. Until the catalog has been read whole it is not called gone.
    #[test]
    fn req_417_the_hotkeys_are_listed_with_those_whose_command_is_gone() {
        let mut w = World::new(&["Alpha", "Bravo"], &[r"C:\gone.txt"], &[r"C:\gone.txt"]);
        let key = |vk| Hotkey { ctrl: true, alt: true, shift: false, win: false, virtual_key: vk };
        let bind = |vk, target: &EntryKey| CommandHotkey { hotkey: key(vk), target: CommandTarget::new(target.clone()).unwrap() };
        let (bravo, old, lost) = (w.key_of("Bravo"), EntryKey::for_user_item(r"C:\Old\tool.exe"), EntryKey::new("lnk|uninstalled"));
        w.prefs.command_hotkeys = CommandHotkeys::new(vec![bind(0x41, &bravo), bind(0x42, &old), bind(0x43, &lost), bind(0x44, &old), bind(0x45, &EntryKey::for_named(Named::Lock))]).unwrap();
        let rows = w.rows();
        let listed = grouped(&rows, &filter(&rows, Filter::Bound, "", &mut Matcher::new()));
        let listed: Vec<(&str, Vec<&str>)> = listed.iter().map(|(g, r)| (g.title(), r.iter().map(|&i| rows[i].name.as_str()).collect())).collect();
        assert_eq!(listed, [("需要处理", vec!["TOOL.EXE", "uninstalled"]), ("应用", vec!["Bravo"]), ("动作", vec!["锁屏"])]);
        let gone = by_name(&rows, "TOOL.EXE");
        assert_eq!((gone.absent, gone.hotkeys.as_slice(), gone.note()), (Some(Absent::Gone), ["vk66".to_string(), "vk68".to_string()].as_slice(), text::LOST.to_string()));
        assert_eq!(gone.id.key(), Some(old.clone()));
        let all = [Op::Pin, Op::Disable, Op::Alias, Op::Remove, Op::Bind, Op::Retarget];
        assert_eq!(all.map(|op| gone.allows(op)), [false, false, false, false, false, true]);
        assert_eq!(broken_items(&rows), [EntryKey::for_user_item(r"C:\gone.txt")]);

        w.scanned = false;
        let rows = w.rows();
        let reading = by_name(&rows, "uninstalled");
        assert_eq!((reading.absent, reading.needs_care(), reading.note()), (Some(Absent::Reading), false, text::UNKNOWN_OWNER.to_string()));
        assert!(reading.allows(Op::Retarget), "it can be seen to all the same");
    }
}
