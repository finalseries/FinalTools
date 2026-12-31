//! The 搜索文件 page (14-files, REQ-1428 to REQ-1433): what the file search does and how it is, which places it searches,
//! how much memory it may take, and the folders that are left out or added. Every option says what it does, for whom
//! it is and what it costs, without a press.
//!
//! What it shows comes from the app through [`FilesHooks`], and each edit goes back through them.

use std::cell::RefCell;

use ft_files_core::rules::same;
use ft_files_core::tier::Tier;
use ft_files_core::wire::{Computer, State as Reading};
use ft_launcher_core::settings::{FileRange, FileSearch};

use super::kit::{self, Event, FieldText, Group, Id, Item, Offer, Row, Says as _, Set};
use crate::files::{Health, Why};
use ft_ui::input_window::preview::Offer as PluginOffer;

pub const ID_START: Id = 1400;
pub const ID_REBUILD: Id = 1401;
pub const ID_RANGE: Id = 1402;
pub const ID_TIER: Id = 1403;
/// The row that says how it is, and the first of the drives that cannot be searched.
const ID_STATE: Id = 1404;
const ID_DRIVE: Id = 1460;
pub const ID_PREVIEW: Id = 1406;
pub const ID_PREVIEWER: Id = 1407;
pub const ID_PLACE: Id = 1420;

/// The ranges, as the page lists them.
pub const RANGES: [FileRange; 4] = [FileRange::All, FileRange::Usual, FileRange::Personal, FileRange::Off];

/// 预览文件 (04's REQ-453).
#[derive(Clone, Debug, PartialEq)]
pub struct PreviewNow {
    pub on: bool,
    /// What there is to do about the plug-in that shows files; nothing while it is here.
    pub offer: Option<PluginOffer>,
    /// The name of the one that is here, if it is not 文件预览.
    pub other: Option<String>,
}

/// What the page shows.
#[derive(Clone, Debug, PartialEq)]
pub struct FilesNow {
    pub choice: FileSearch,
    pub health: Health,
    /// Nothing until it has been looked at, which takes a moment.
    pub computer: Option<Computer>,
    pub preview: PreviewNow,
}

/// One of the lists of folders.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum List {
    Added,
    Excluded,
    Secondary,
}

impl List {
    pub const ALL: [List; 3] = [List::Added, List::Excluded, List::Secondary];

    fn ids(self) -> Ids {
        let first = ID_PLACE + self as Id * 10;
        Ids { list: first, add: first + 1, remove: first + 2, name: first + 3, enter: first + 4, back: first + 5 }
    }

    /// What of `c` it lists.
    pub fn of(self, c: &FileSearch) -> Vec<String> {
        match self {
            List::Added => c.added.clone(),
            List::Excluded => c.excluded.clone(),
            List::Secondary => c.secondary.clone().unwrap_or_else(crate::files::secondary),
        }
    }
}

struct Ids {
    list: Id,
    /// 添加文件夹…
    add: Id,
    remove: Id,
    /// The box for a name, its button, and 恢复默认: of 次要位置 only.
    name: Id,
    enter: Id,
    back: Id,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FilesEdit {
    Range(FileRange),
    Tier(Tier),
    /// The recommended range and tier, by one press.
    Recommended,
    Add(List, String),
    Remove(List, String),
    /// 次要位置 as it was at first.
    Default,
}

impl FilesEdit {
    /// The list it is about.
    pub fn list(&self) -> Option<List> {
        match self {
            FilesEdit::Add(list, _) | FilesEdit::Remove(list, _) => Some(*list),
            FilesEdit::Default => Some(List::Secondary),
            _ => None,
        }
    }

    /// Whether it can be made after `now`: while nothing is searched only the range can be changed (REQ-1429).
    pub fn fits(&self, now: &FileSearch) -> bool {
        now.wanted().is_some() || matches!(self, FilesEdit::Range(_) | FilesEdit::Recommended)
    }
}

#[derive(Clone, Copy)]
pub struct FilesHooks {
    /// The values the page shows now; `None` if the app state is in use.
    pub current: fn() -> Option<FilesNow>,
    /// Applies an edit over the choice in force. What it says is why it was not saved.
    pub apply: fn(FilesEdit) -> Result<(), &'static str>,
    pub rebuild: fn(),
    /// Has the computer looked at, off this thread; the page is told when that is done.
    pub look: fn(),
    /// 预览文件 is on or off from now on.
    pub preview: fn(bool),
    /// 安装, 重试, 启用 or 更新 of the plug-in that shows files.
    pub previewer: fn(),
}

/// The choice after `edit`. `None` when it changes nothing or does not fit.
pub fn edited(now: &FileSearch, edit: &FilesEdit, recommended: Tier) -> Option<FileSearch> {
    if !edit.fits(now) {
        return None;
    }
    let mut next = now.clone();
    match edit {
        FilesEdit::Range(r) => {
            next.range = *r;
            // The tier was never chosen: it is the one that is recommended.
            if now.range == FileRange::Unasked {
                next.tier = recommended;
            }
        }
        FilesEdit::Tier(t) => next.tier = *t,
        FilesEdit::Recommended => (next.range, next.tier) = (FileRange::All, recommended),
        FilesEdit::Add(list, path) => {
            let mut all = list.of(now);
            if all.iter().any(|p| same(p, path)) {
                return None;
            }
            all.push(path.clone());
            set(&mut next, *list, all);
        }
        FilesEdit::Remove(list, path) => {
            let mut all = list.of(now);
            all.remove(all.iter().position(|p| p == path)?);
            set(&mut next, *list, all);
        }
        FilesEdit::Default => next.secondary = None,
    }
    (next != *now).then_some(next)
}

fn set(c: &mut FileSearch, list: List, all: Vec<String>) {
    match list {
        List::Added => c.added = all,
        List::Excluded => c.excluded = all,
        List::Secondary => c.secondary = Some(all),
    }
}

/// A folder picked for `list`, as it is kept.
pub fn picked(list: List, path: String, now: &FilesNow) -> Result<String, &'static str> {
    if path.starts_with(r"\\") {
        return Err(text::NETWORK.s());
    }
    let on = |d: &String| path.get(..2).is_some_and(|p| p.eq_ignore_ascii_case(d));
    match list {
        List::Added if !now.computer.as_ref().is_some_and(|c| c.searched.iter().any(on)) => Err(text::NOT_SEARCHED.s()),
        List::Secondary if is_drive(&path) => Err(text::WHOLE_DRIVE.s()),
        _ => Ok(path),
    }
}

/// Whether it is a whole drive: `D:` or `D:\`.
fn is_drive(path: &str) -> bool {
    path.trim_end_matches('\\').ends_with(':')
}

/// A name or path typed for 次要位置, as it is kept.
pub fn typed(text: &str) -> Result<String, &'static str> {
    let name = text.trim().replace('/', r"\");
    if name.starts_with(r"\\") {
        return Err(text::NETWORK.s());
    }
    let name = name.trim_matches('\\');
    if name.is_empty() {
        return Err(text::NO_NAME.s());
    }
    // `C:` before the rest of a path is no part of a name.
    let rest = match name.split_once(':') {
        Some((drive, rest)) if matches!(drive.as_bytes(), [d] if d.is_ascii_alphabetic()) && (rest.is_empty() || rest.starts_with('\\')) => rest.strip_prefix('\\').unwrap_or(rest),
        _ => name,
    };
    let bad = |c: char| c.is_control() || r#":*?"<>|"#.contains(c);
    if rest.contains(bad) || rest.split('\\').any(|p| !rest.is_empty() && matches!(p.trim(), "" | "." | "..")) {
        return Err(text::BAD_NAME.s());
    }
    // It would be skipped in 常用文件 with everything on it: that is what the other list is for.
    if is_drive(name) {
        return Err(text::WHOLE_DRIVE.s());
    }
    Ok(name.to_string())
}

pub mod text {
    use ft_common::lang::{current, Lang, Text};
    use ft_common::{tr, trf};
    use ft_files_core::tier::Tier;
    use ft_files_core::wire::{Computer, Unsearched};
    use ft_launcher_core::settings::FileRange;

    pub const TITLE: Text = Text::new("搜索文件", "File Search");
    pub const ABOUT: Text = Text::new("在输入窗直接打字，就能找到这台电脑上的文件和文件夹。只搜索名称，不读取文件的内容。", "Type in the launcher to find the files and folders on this PC. Only names are searched; what is in the files is not read.");
    pub const PRIVACY: Text = Text::new("文件名，以及常见类型的文件最近变动的时间，保存在这台电脑上，不会上传。能以当前 Windows 用户身份读取文件的程序，包括已安装的扩展，都能读到。", "The names, and when files of common types last changed, are stored on this PC and are not uploaded. Any app that can read files as the current Windows user, including installed extensions, can read them.");
    pub const START: Text = Text::new("开启，用推荐的选择", "Turn On as Recommended");
    pub const LOOKING: Text = Text::new("正在检测这台电脑适合哪一档…", "Checking what suits this PC…");
    pub const UNASKED: Text = Text::new("没有扫描硬盘，也不占用内存。可以直接用推荐的选择，或在下面选一种范围。", "No drive has been scanned, and no memory is used. Use the recommended choices, or choose a range below.");
    pub const REBUILD: Text = Text::new("重新建立索引", "Rebuild the Index");
    pub const REBUILD_NOW: Text = Text::new("重新建立", "Rebuild");
    pub const REBUILD_NOTE: Text = Text::new("结果不对时使用：重新扫描硬盘。期间原有的结果照常可以搜索。", "For when results are wrong: the drives are scanned again. The results there are can be searched meanwhile.");
    pub const PREVIEW: Text = Text::new("预览", "Preview");
    pub const PREVIEW_FILES: Text = Text::new("预览文件", "Preview Files");
    pub const PREVIEW_NOTE: Text = Text::new("在输入窗选到文件时，右边会显示它的内容。会读取高亮的那一个文件，内容不会离开这台电脑。快捷键是 Alt+P。", "When a file is selected in the launcher, what is in it is shown on the right. The one file that is highlighted is read, and what is in it never leaves this PC. The shortcut is Alt+P.");
    pub const PREVIEWER: Text = Text::new("预览扩展", "Preview Extension");
    pub const PREVIEW_BY: Text = Text::new("内容由「文件预览」扩展显示。", "The “File Preview” extension shows it.");
    pub const PREVIEW_MISSING: Text = Text::new("它还没有安装。", "It isn’t installed yet.");
    pub const PREVIEW_OFF: Text = Text::new("它已停用。", "It is turned off.");
    pub const PREVIEW_ENABLE: Text = Text::new("启用", "Turn On");
    pub const PREVIEW_OLD: Text = Text::new("它的版本太旧，需要更新。", "Its version is too old and has to be updated.");
    pub const PREVIEW_COMES: Text = Text::new("正在准备…", "Getting it ready…");
    pub const RANGE: Text = Text::new("搜索范围", "Where to Search");
    pub const TIER: Text = Text::new("内存档位", "Memory Use");
    pub const TIER_NOTE: Text = Text::new("三档找到的结果完全一样，只有快慢和占用的内存不同。随时可以更换，马上生效，不需要重新扫描。显示的是文件搜索一直占用的内存，不含程序的其他部分。", "All three find exactly the same; only speed and memory differ. You can change it at any time. It takes effect at once, without another scan. The figures are what the file search keeps in memory all the time, without the rest of the program.");
    pub const MORE: Text = Text::new("进阶设置", "Advanced");
    pub const RECOMMENDED: Text = Text::new("推荐", "Recommended");
    pub const OFF: Text = Text::new("现在不搜索文件。在上面选一种搜索范围后，才能修改内存档位和进阶设置。", "Files aren’t searched now. Choose where to search above to change memory use and the advanced settings.");
    pub const RANGE_WHY: Text = Text::new("推荐「所有文件」：能找到的最多，常用的文件也不会被挤掉。", "“All files” is recommended: it finds the most, and the files you use aren’t pushed out.");
    pub const EXPAND: Text = Text::new("改选后会补上其余的文件，期间原有的结果照常可以搜索。", "After the change, the other files are added. The results there are can be searched meanwhile.");
    pub const NARROW: Text = Text::new("改选后，范围以外的结果马上消失，不需要重新扫描。", "After the change, results outside of it are gone at once, without another scan.");
    pub const OTHER: Text = Text::new("改选后，不再包含的结果马上消失，新包含的会补上，不需要从头扫描。", "After the change, results that are no longer included are gone at once and what is new is added, without scanning everything again.");
    pub const FIRST: Text = Text::new("选好要搜索的范围后开始扫描硬盘，已经读到的部分马上可以搜索。", "Once you choose what to search, the drives are scanned. What has been read can be searched at once.");
    pub const DELETES: Text = Text::new("改选后会删除索引，以后再开启要重新扫描。", "After the change, the index is deleted. Turning it on again takes another scan.");
    pub const SLOW: Text = Text::new("这台电脑有机械硬盘，搜索会比较慢。", "This PC has a hard disk drive, so searching will be slower.");
    pub const ADD: Text = Text::new("添加文件夹…", "Add Folder…");
    pub const PICK: Text = Text::new("选择文件夹", "Choose a Folder");
    pub const REMOVE: Text = Text::new("移除", "Remove");
    pub const NAME: Text = Text::new("按名称加入", "Add by name");
    pub const NAME_NOTE: Text = Text::new("填文件夹的名称或路径。", "Enter a folder’s name or path.");
    pub const CUE: Text = Text::new("例如 node_modules", "For example, node_modules");
    pub const ENTER: Text = Text::new("加入", "Add");
    pub const BACK: Text = Text::new("恢复默认", "Restore Defaults");
    pub const EMPTY: Text = Text::new("没有文件夹", "No folders");
    pub const NO_NAME: Text = Text::new("请输入文件夹的名称或路径。", "Enter the name or path of a folder.");
    pub const BAD_NAME: Text = Text::new("文件夹的名称不能含有这些字符：: * ? \" < > |，也不能是「.」或「..」。", "The name of a folder can’t contain any of these characters: : * ? \" < > |, and it can’t be “.” or “..”.");
    pub const NETWORK: Text = Text::new("不搜索网络上的位置。请选择这台电脑上的文件夹。", "Network locations aren’t searched. Choose a folder on this PC.");
    pub const NOT_SEARCHED: Text = Text::new("这个磁盘不能搜索。能搜索的是这台电脑内置的 NTFS 磁盘。", "This drive can’t be searched. The built-in NTFS drives of this PC can.");
    pub const WHOLE_DRIVE: Text = Text::new("整个磁盘不能当作次要位置。不想搜索它，请加到「不搜索的文件夹」。", "A whole drive can’t be a secondary place. If you don’t want it searched, add it to “Folders Not to Search”.");
    pub const UNKNOWN: Text = Text::new("没能检测这台电脑的磁盘。重新打开这一页会再检测一次。", "The drives of this PC couldn’t be checked. Open this page again to check once more.");
    pub const NOT_SAVED: Text = Text::new("设置未保存。", "Your change wasn’t saved.");
    pub const LEFT_OUT: Text = Text::new("不能搜索的磁盘", "Drives That Can’t Be Searched");
    pub const NONE_LEFT_OUT: Text = Text::new("没有。这台电脑上的磁盘都能搜索。", "None. All drives of this PC can be searched.");

    pub fn range(r: FileRange) -> &'static str {
        match r {
            FileRange::All => tr!("所有文件", "All files"),
            FileRange::Usual => tr!("常用文件", "Everyday files"),
            FileRange::Personal => tr!("个人文件夹", "Personal folders"),
            FileRange::Off | FileRange::Unasked => tr!("不搜索文件", "Don’t search files"),
        }
    }

    pub fn range_note(r: FileRange) -> &'static str {
        match r {
            FileRange::All => tr!("整个硬盘，除了你自己排除的文件夹，什么都不跳过。「次要位置」（默认是系统和临时文件等）排在结果的最后，不会挤掉常用的文件。适合想找到任何文件的人。", "The whole drive, with nothing skipped but the folders you leave out yourself. “Secondary Places”, which are system and temporary files and the like by default, come last in the results, so they don’t push out the files you use. For finding any file at all."),
            FileRange::Usual => tr!("整个硬盘，但跳过「次要位置」：默认是系统文件、临时文件，以及开发工具自动生成的文件夹，可以在进阶设置里修改。「另外搜索的文件夹」里的照常搜索。适合不想看到这些文件的人。", "The whole drive, except “Secondary Places”: by default system files, temporary files and the folders that development tools make by themselves. You can change them under Advanced. What is in “Folders to Search as Well” is searched all the same. For those who don’t want to see these files."),
            FileRange::Personal => tr!("桌面、文档、下载、图片、音乐、视频和 OneDrive。适合只找自己存的文件；放在其他位置的文件搜不到，可以在进阶设置里添加。", "Desktop, Documents, Downloads, Pictures, Music, Videos and OneDrive. For finding only the files you saved yourself. Files in other places aren’t found; you can add folders under Advanced."),
            FileRange::Off | FileRange::Unasked => tr!("输入窗只找应用、动作和笔记。不扫描硬盘，不占用内存。", "The launcher finds only apps, actions and notes. No drive is scanned, and no memory is used."),
        }
    }

    pub fn tier(t: Tier) -> &'static str {
        match t {
            Tier::Plain => tr!("极速", "Fastest"),
            Tier::Packed => tr!("快", "Fast"),
            Tier::Drive => tr!("省内存", "Least memory"),
        }
    }

    pub fn tier_note(t: Tier) -> &'static str {
        match t {
            Tier::Plain => tr!("文件名直接放在内存里，不压缩。最快，占用内存最多。适合内存充足的电脑。", "The names are in memory as they are, not compressed. Fastest, and takes the most memory. For PCs with plenty of it."),
            Tier::Packed => tr!("文件名压缩后放在内存里。占用的内存比「极速」少，文件多时不到一半，速度几乎一样。搜索时不读硬盘，机械硬盘也适用。适合大多数电脑。", "The names are compressed in memory. Takes less memory than “Fastest”, less than half with many files, and is almost as fast. Searching doesn’t read the drive, so it suits hard disk drives too. For most PCs."),
            Tier::Drive => tr!("只有个人文件夹的文件名放在内存里，其余放在硬盘上。占用内存最少。每次搜索都要读硬盘，结果会晚一点出现，搜索的一瞬间会临时多用一些内存，笔记本电脑可能多耗一点电。不建议机械硬盘使用，会明显变慢。适合内存小的电脑。", "Only the names in your personal folders are in memory; the rest are on the drive. Takes the least memory. Every search reads the drive, so results come a little later, a search takes some more memory for a moment, and a laptop may use a little more power. Not advised with a hard disk drive, where it is clearly slower. For PCs with little memory."),
        }
    }

    pub fn list(l: super::List) -> (&'static str, &'static str) {
        use super::List;
        match l {
            List::Added => (tr!("另外搜索的文件夹", "Folders to Search as Well"), tr!("范围没有包含、但也想搜索的文件夹。", "Folders that the range doesn’t include but that you want to search too.")),
            List::Excluded => (tr!("不搜索的文件夹", "Folders Not to Search"), tr!("这些文件夹和里面的文件不会出现在结果里，也不会记进索引。优先于其他设置。", "These folders and what is in them don’t show in the results and aren’t put in the index. This comes before every other setting.")),
            List::Secondary => (tr!("次要位置", "Secondary Places"), tr!("系统、临时和开发工具自动生成的文件夹。选「常用文件」时跳过它们（在「另外搜索的文件夹」里的除外），选「所有文件」时把它们排在最后。只写名称的，任何位置的同名文件夹都算。带有缓存标记文件（CACHEDIR.TAG）的文件夹也一样处理。", "Folders of the system, for temporary files, and made by development tools. “Everyday files” skips them, except those under “Folders to Search as Well”; “All files” puts them last. A bare name stands for every folder of that name. Folders with a cache tag file (CACHEDIR.TAG) are treated the same.")),
        }
    }

    pub fn unsearched(why: Unsearched) -> &'static str {
        match why {
            Unsearched::Network => tr!("网络磁盘", "A network drive"),
            Unsearched::Removable => tr!("可移动磁盘", "A removable drive"),
            Unsearched::Format => tr!("不支持的格式", "A format that isn’t supported"),
            Unsearched::Other => tr!("其他种类的磁盘", "Another kind of drive"),
            Unsearched::Closed => tr!("现在不能读取，例如已锁定", "Can’t be read now, for example because it is locked"),
        }
    }

    /// So many files, about: 约 1,636 万个.
    pub fn about(n: u64) -> String {
        let (from, short) = match current() {
            Lang::Zh => (10_000, grouped(n.div_ceil(5_000) / 2)),
            Lang::En => (1_000_000, format!("{:.1}", n as f64 / 1e6)),
        };
        if n >= from {
            return trf!("约 {} 万个", "about {} million", short);
        }
        trf!("{} 个", "{}", grouped(n))
    }

    /// 1,234,567
    pub fn grouped(n: u64) -> String {
        let s = n.to_string();
        let mut out = String::new();
        for (i, c) in s.chars().enumerate() {
            if i > 0 && (s.len() - i).is_multiple_of(3) {
                out.push(',');
            }
            out.push(c);
        }
        out
    }

    pub fn mb(bytes: u64) -> String {
        format!("{} MB", grouped(bytes.div_ceil(1 << 20)))
    }

    fn part(bytes: u64, of: u64) -> String {
        format!("{:.1}%", bytes as f64 * 100.0 / of.max(1) as f64)
    }

    // The question in the input window (REQ-1409, REQ-1433).
    pub const ASKS: Text = Text::new("现在可以搜索这台电脑上的文件", "You can now search the files on this PC");
    pub const ASKS_ON: Text = Text::new("开启", "Turn On");
    pub const ASKS_OTHER: Text = Text::new("改选…", "Change…");
    pub const ASKS_OFF: Text = Text::new("不搜索文件", "Don’t Search");
    pub const TURNED_ON: Text = Text::new("已开启，正在扫描硬盘", "On. The drives are being scanned");
    pub const TURNED_OFF: Text = Text::new("不搜索文件，可以在设置里开启", "Off. You can turn it on in Settings");

    /// What is recommended and why (REQ-1407), what it takes, and where the names are, in the room of three lines.
    pub fn asks_note(c: &Computer) -> String {
        let best = c.recommended();
        let (range, tier, less) = (range(FileRange::All), tier(best), tier(Tier::Drive));
        let first = match c.names.map(|n| best.most(n)) {
            None => trf!("推荐「{range}」和「{tier}」：不知道有多少个文件，这一档最均衡；文件越多，占用的内存越多。", "Recommended: “{range}”, “{tier}”: best balanced when the file count, and so the memory, is unknown. "),
            Some(most) if too_slow(c) => {
                let most = mb(most);
                trf!("推荐「{range}」和「{tier}」：最多约用 {most} 内存。这台电脑有机械硬盘，「{less}」会很慢。", "Recommended: “{range}”, “{tier}”: up to about {most} of memory. “{less}” is slow on hard disks. ")
            }
            Some(most) => {
                let (most, share, gb) = (mb(most), part(most, c.memory), gb(c));
                trf!("推荐「{range}」和「{tier}」：最多约用 {most} 内存，占这台电脑 {gb} GB 的 {share}。", "Recommended: “{range}”, “{tier}”. Takes up to about {most}, {share} of {gb} GB memory. ")
            }
        };
        let then = tr!("开启后才扫描硬盘，文件名保存在这台电脑的索引里。以后可以在设置里更改。", "File names are kept in an index on this PC. Change it in Settings.");
        format!("{first}{then}")
    }

    /// The memory installed, in GB.
    fn gb(c: &Computer) -> u64 {
        (c.memory + (1 << 29)) >> 30
    }

    /// 省内存 would be the one for this computer, if it had no hard disk drive.
    fn too_slow(c: &Computer) -> bool {
        let best = c.recommended();
        c.hard_disk && best == Tier::Packed && c.names.is_some_and(|n| u128::from(best.most(n)) * 50 > u128::from(c.memory))
    }

    /// Why the tier is recommended, with the numbers of this computer (REQ-1431).
    pub fn tier_why(c: &Computer) -> String {
        let best = c.recommended();
        let name = tier(best);
        let Some(names) = c.names else {
            return trf!("推荐「{name}」：不知道这台电脑大约有多少个文件，这一档的速度和内存最均衡。", "“{name}” is recommended: how many files this PC has isn’t known, and this one balances speed and memory best.");
        };
        let gb = gb(c);
        let files = about(names);
        let of = |t: Tier| (mb(t.most(names)), part(t.most(names), c.memory));
        let (most, share) = of(best);
        let first = trf!("推荐「{name}」：这台电脑有 {gb} GB 内存，{files}文件，「{name}」最多约用 {most}，占 {share}。", "“{name}” is recommended: this PC has {gb} GB of memory and {files} files. “{name}” takes at most about {most}, {share} of it.");
        let faster = Tier::ALL.into_iter().take_while(|t| *t != best).last();
        let faster = faster.map(|t| {
            let (name, (most, share)) = (tier(t), of(t));
            trf!("「{name}」要用到 {most}，占 {share}。", " “{name}” would take up to {most}, {share} of it.")
        });
        let slow = too_slow(c).then(|| tr!("「省内存」在机械硬盘上会明显变慢，所以不推荐。", " “Least memory” is clearly slower on a hard disk drive, so it isn’t recommended."));
        [Some(first), faster, slow.map(str::to_string)].into_iter().flatten().collect()
    }
}

/// What the search at the top finds the page by.
pub fn words() -> Vec<&'static str> {
    let lists = List::ALL.map(|l| text::list(l).0);
    [text::RANGE.s(), text::TIER.s(), text::REBUILD.s(), text::PREVIEW_FILES.s()].into_iter().chain(RANGES.map(text::range)).chain(lists).collect()
}

/// What to show when the computer could not be looked at.
pub fn unknown() -> Computer {
    Computer { memory: 0, names: None, hard_disk: false, searched: Vec::new(), left_out: Vec::new() }
}

#[derive(Default)]
struct State {
    /// What is selected in each list.
    selected: [Option<String>; 3],
    name: FieldText,
    /// Where the last edit was asked for, and why it was not made.
    asked: Place,
    said: String,
}

/// What of the page an edit is asked for at.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Place {
    #[default]
    Start,
    Range,
    Tier,
    List(List),
    /// The box for a name.
    Name,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

pub fn enter() {
    STATE.with(|s| *s.borrow_mut() = State::default());
}

/// What was said is in the language from before: it goes.
pub fn language_changed() {
    STATE.with(|s| s.borrow_mut().said.clear());
}

/// An edit is asked for: what was said of the one before goes.
fn asks(place: Place) {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        s.asked = place;
        s.said.clear();
    });
}

/// Why the edit last asked for was not made; `list` is the one it was about.
pub fn say(list: Option<List>, text: &str) {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        s.asked = match (list, s.asked) {
            (Some(List::Secondary), Place::Name) => Place::Name,
            (Some(list), _) => Place::List(list),
            (None, asked @ (Place::Start | Place::Tier)) => asked,
            (None, _) => Place::Range,
        };
        s.said = text.to_string();
    });
}

/// The edit is made, and this is how it is now. What was added is selected, which brings it into view, and a name that was
/// typed for it goes from its box.
pub fn done(edit: &FilesEdit, now: &FilesNow) {
    if let FilesEdit::Add(list, path) = edit {
        STATE.with(|s| {
            let mut s = s.borrow_mut();
            // It may have been there already, written in another way.
            s.selected[*list as usize] = list.of(&now.choice).into_iter().find(|p| same(p, path));
            if *list == List::Secondary && typed(s.name.text()).as_ref() == Ok(path) {
                s.name.show("");
            }
        });
    }
}

/// What the person did on the page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FilesSaid {
    Nothing,
    Edit(FilesEdit),
    /// 添加文件夹…
    Pick(List),
    Rebuild,
    Preview(bool),
    /// The button of [`PreviewNow::offer`].
    Previewer,
}

pub fn said(event: &Event, now: &FilesNow) -> FilesSaid {
    let on = now.choice.wanted().is_some();
    let edit = match event {
        // Which tier is recommended is known in a moment.
        Event::Click(ID_START) | Event::Choose(ID_RANGE, _) if !can_choose(now) => return FilesSaid::Nothing,
        Event::Click(ID_START) => {
            asks(Place::Start);
            FilesEdit::Recommended
        }
        Event::Click(ID_REBUILD) if on => return FilesSaid::Rebuild,
        Event::Click(ID_PREVIEW) if on => return FilesSaid::Preview(!now.preview.on),
        Event::Click(ID_PREVIEWER) if on && previewer(&now.preview).1.is_some() => return FilesSaid::Previewer,
        Event::Choose(ID_RANGE, i) => {
            asks(Place::Range);
            match RANGES.get(*i) {
                Some(r) => FilesEdit::Range(*r),
                None => return FilesSaid::Nothing,
            }
        }
        Event::Choose(ID_TIER, i) if on => {
            asks(Place::Tier);
            match Tier::ALL.get(*i) {
                Some(t) => FilesEdit::Tier(*t),
                None => return FilesSaid::Nothing,
            }
        }
        event => return on_list(event, now, on),
    };
    FilesSaid::Edit(edit)
}

fn can_choose(now: &FilesNow) -> bool {
    now.choice.range != FileRange::Unasked || now.computer.is_some()
}

/// Whether a folder can be searched is known once the computer has been looked at.
fn can_add(list: List, now: &FilesNow) -> bool {
    list != List::Added || now.computer.as_ref().is_some_and(|c| !c.searched.is_empty())
}

fn on_list(event: &Event, now: &FilesNow, on: bool) -> FilesSaid {
    for list in List::ALL {
        let ids = list.ids();
        match event {
            Event::Click(id) | Event::Enter(id) if *id == ids.enter || *id == ids.name => asks(Place::Name),
            Event::Click(id) if [ids.add, ids.remove, ids.back].contains(id) => asks(Place::List(list)),
            _ => {}
        }
        match event {
            Event::Select(id, row) if *id == ids.list => {
                let name = list.of(&now.choice).into_iter().nth(*row);
                STATE.with(|s| s.borrow_mut().selected[list as usize] = name);
            }
            Event::Click(id) if on && *id == ids.add && can_add(list, now) => return FilesSaid::Pick(list),
            Event::Click(id) if on && *id == ids.remove => {
                let name = STATE.with(|s| s.borrow().selected[list as usize].clone());
                return name.map_or(FilesSaid::Nothing, |n| FilesSaid::Edit(FilesEdit::Remove(list, n)));
            }
            Event::Typed(id, text) if on && *id == ids.name => STATE.with(|s| s.borrow_mut().name.typed(text.clone())),
            Event::Escape(id) if *id == ids.name => STATE.with(|s| s.borrow_mut().name.show("")),
            Event::Click(id) | Event::Enter(id) if on && (*id == ids.enter || *id == ids.name) => {
                return match typed(&STATE.with(|s| s.borrow().name.text().to_string())) {
                    Ok(name) => FilesSaid::Edit(FilesEdit::Add(list, name)),
                    Err(why) => {
                        say(Some(list), why);
                        FilesSaid::Nothing
                    }
                };
            }
            Event::Click(id) if on && *id == ids.back => return FilesSaid::Edit(FilesEdit::Default),
            _ => {}
        }
    }
    FilesSaid::Nothing
}

/// How the file search is.
#[derive(Default)]
struct How {
    is: &'static str,
    /// What that means, and the numbers.
    detail: String,
    /// What is wrong with it.
    warns: Vec<String>,
}

/// How the file search is, and what is to be known besides (REQ-1427, REQ-1428).
fn state(now: &FilesNow) -> How {
    use ft_common::{tr, trf};
    let how = |is, detail: &str| How { is, detail: detail.to_string(), warns: Vec::new() };
    let stopped = |why: &str| How { is: tr!("已停止", "Stopped"), warns: vec![why.to_string()], ..How::default() };
    let running = match &now.health {
        _ if now.choice.range == FileRange::Unasked => return how(tr!("还没有开启", "Not turned on yet"), text::UNASKED.s()),
        Health::Off => return how(tr!("没有开启", "Off"), tr!("不搜索文件，也不占用内存。以前的索引会自动删除。", "Files aren’t searched, and no memory is used. An index from before is deleted automatically.")),
        Health::Starting => return how(tr!("正在启动…", "Starting…"), ""),
        Health::Stopped(why) => {
            return stopped(match why {
                Why::NotStarted => tr!("索引程序没有启动，会自动再试。重新安装 FinalTools 可以补回缺少的文件。", "The index program didn’t start. FinalTools tries again automatically. Installing FinalTools again brings back a missing file."),
                Why::Ended => tr!("索引程序意外结束，会自动重新启动。", "The index program ended unexpectedly. It starts again automatically."),
                Why::Version => tr!("索引程序的版本不对。请重新安装 FinalTools。", "The index program is of another version. Install FinalTools again."),
                Why::NoFolder => tr!("不能使用保存索引的文件夹。请检查数据文件夹的权限和硬盘空间。", "The folder for the index can’t be used. Check the permissions of the data folder and the free space of the drive."),
            });
        }
        Health::Running(s) => s,
    };
    let (is, then) = match running.state {
        Reading::Building => (tr!("正在建立索引", "Building the index"), tr!("已经读到的部分可以搜索。", "What has been read can be searched. ")),
        Reading::CatchingUp => (tr!("正在补上变动", "Taking in changes"), tr!("照常可以搜索。", "You can search as usual. ")),
        Reading::Current => (tr!("索引是最新的", "The index is up to date"), ""),
        Reading::NoFolder => return stopped(tr!("不能使用保存索引的文件夹。", "The folder for the index can’t be used.")),
    };
    let (files, memory, disk) = (text::grouped(running.names), text::mb(running.memory), text::mb(running.disk));
    let mut detail = trf!("{then}{files} 个文件和文件夹，内存 {memory}，硬盘 {disk}。", "{then}{files} files and folders, {memory} of memory, {disk} on the drive.");
    if running.denied > 0 {
        let n = text::grouped(running.denied);
        detail.push('\n');
        detail.push_str(&trf!("有 {n} 个文件夹，你的 Windows 账户没有权限读取，里面的文件搜不到。", "Your Windows account isn’t allowed to read {n} folders. Files in them aren’t found."));
    }
    let mut warns = Vec::new();
    if !running.not_followed.is_empty() {
        let drives = running.not_followed.join(tr!("、", ", "));
        warns.push(trf!("{drives} 无法跟踪变动，改为定期重新扫描，结果可能不是最新。", "Changes on {drives} can’t be followed. It is scanned again from time to time, so results may be out of date."));
    }
    if running.full {
        warns.push(tr!("保存索引的硬盘满了：有些文件名只能留在内存里，占用会比预计多。", "The drive with the index is full: some names have to stay in memory, which takes more than expected.").to_string());
    }
    How { is, detail, warns }
}

fn ranges(now: &FilesNow) -> Vec<Offer> {
    let at = |r: FileRange| RANGES.iter().position(|x| *x == r);
    let current = at(now.choice.range);
    let offer = |r: &FileRange| {
        let here = at(*r);
        let then = match (current, here) {
            _ if here == current => "",
            // What a first choice brings is the same for all: it stands under them.
            (None | Some(3), _) => "",
            (_, Some(3)) => text::DELETES.s(),
            // Everything is in the first. Each of the other two has places that the other leaves out.
            (_, Some(0)) => text::EXPAND.s(),
            (Some(0), _) => text::NARROW.s(),
            _ => text::OTHER.s(),
        };
        let cost = match (r, &now.health, &now.computer) {
            (r, Health::Running(s), _) if *r == now.choice.range && s.state == Reading::Current => text::about(s.names),
            (FileRange::All, _, Some(Computer { names: Some(n), .. })) => text::about(*n),
            _ => String::new(),
        };
        let mark = if *r == FileRange::All { text::RECOMMENDED.s() } else { "" };
        Offer { label: text::range(*r).into(), mark: mark.into(), cost, text: joined(text::range_note(*r), then) }
    };
    RANGES.iter().map(offer).collect()
}

fn joined(a: &str, b: &str) -> String {
    let space = if b.is_empty() || ft_common::lang::current() == ft_common::lang::Lang::Zh { "" } else { " " };
    format!("{a}{space}{b}")
}

fn tiers(now: &FilesNow) -> Vec<Offer> {
    use ft_common::trf;
    // How many there are in the range chosen, or at most: only the whole drives can be told without reading them.
    let running = if let Health::Running(s) = &now.health { Some(s) } else { None };
    let known = running.filter(|s| s.state == Reading::Current).map(|s| s.names);
    let names = known.or_else(|| now.computer.as_ref()?.names.filter(|_| now.choice.range != FileRange::Personal));
    let best = now.computer.as_ref().map(Computer::recommended);
    let offer = |t: Tier| {
        let cost = match running.filter(|_| t == now.choice.tier) {
            Some(s) => trf!("现在用 {}", "{} now", text::mb(s.memory)),
            None => names.map_or(String::new(), |n| trf!("最多约 {}", "At most about {}", text::mb(t.most(n)))),
        };
        let slow = t == Tier::Drive && now.computer.as_ref().is_some_and(|c| c.hard_disk);
        Offer {
            label: text::tier(t).into(),
            mark: if best == Some(t) { text::RECOMMENDED.s().into() } else { String::new() },
            cost,
            text: joined(text::tier_note(t), if slow { text::SLOW.s() } else { "" }),
        }
    };
    Tier::ALL.map(offer).to_vec()
}

/// What is to be known of the plug-in, and what its button says, if there is one.
fn previewer(now: &PreviewNow) -> (String, Option<&'static str>) {
    use ft_common::trf;
    use ft_plugin_store::text as store;
    let by = text::PREVIEW_BY.s();
    let (more, button) = match &now.offer {
        None => return (now.other.as_ref().map_or_else(|| by.into(), |name| trf!("内容由「{name}」扩展显示。", "The “{name}” extension shows it.")), None),
        Some(PluginOffer::Install) => (text::PREVIEW_MISSING.s(), Some(store::INSTALL.s())),
        Some(PluginOffer::Enable) => (text::PREVIEW_OFF.s(), Some(text::PREVIEW_ENABLE.s())),
        Some(PluginOffer::Update) => (text::PREVIEW_OLD.s(), Some(store::UPDATE.s())),
        Some(PluginOffer::Getting(None)) => (text::PREVIEW_COMES.s(), None),
        Some(PluginOffer::Getting(Some(part))) => {
            let done = (part * 100.0) as u32;
            return (joined(by, &trf!("正在安装：{done}%。", "Installing: {done}%.")), None);
        }
        Some(PluginOffer::Failed(why)) => return (joined(by, why), Some(store::RETRY.s())),
    };
    (joined(by, more), button)
}

/// The notes there are, each on a line of its own.
fn notes(all: &[&str]) -> String {
    all.iter().filter(|n| !n.is_empty()).copied().collect::<Vec<_>>().join("\n")
}

pub fn items(now: &FilesNow, out: &mut Vec<Item>) {
    let on = now.choice.wanted().is_some();
    let unasked = now.choice.range == FileRange::Unasked;
    STATE.with(|s| {
        let s = s.borrow();
        let said = |place: Place| if s.asked == place { s.said.as_str() } else { "" };

        let how = state(now);
        let start = if unasked { Set::Buttons(vec![kit::strong_if(ID_START, text::START.s(), can_choose(now))]) } else { kit::info("") };
        let mut warns: Vec<&str> = how.warns.iter().map(String::as_str).collect();
        warns.push(said(Place::Start));
        let mut rows = vec![kit::row(ID_STATE, how.is, start).detail(&how.detail).warns(&notes(&warns))];
        if !unasked {
            rows.push(kit::row(ID_REBUILD, text::REBUILD.s(), kit::act(text::REBUILD_NOW.s())).detail(text::REBUILD_NOTE.s()).enabled(on));
        }
        out.push(Item::Group(kit::noted(kit::group("", rows), &notes(&[text::ABOUT.s(), text::PRIVACY.s()]))));

        let range = Set::Offers(ranges(now), RANGES.iter().position(|r| *r == now.choice.range));
        let note = notes(&[text::RANGE_WHY.s(), if on { "" } else { text::FIRST.s() }]);
        out.push(Item::Group(Group { warns: said(Place::Range).to_string(), note, ..kit::group(text::RANGE.s(), [kit::row(ID_RANGE, "", range).enabled(can_choose(now))]) }));

        let tier = Set::Offers(tiers(now), Tier::ALL.iter().position(|t| *t == now.choice.tier).filter(|_| !unasked));
        let why = now.computer.as_ref().map_or_else(|| text::LOOKING.s().to_string(), text::tier_why);
        let note = notes(&[if on { "" } else { text::OFF.s() }, text::TIER_NOTE.s(), &why]);
        out.push(Item::Group(Group { warns: said(Place::Tier).to_string(), note, ..kit::group(text::TIER.s(), [kit::row(ID_TIER, "", tier).enabled(on)]) }));

        // REQ-453: said also where it cannot be changed.
        let (says, button) = previewer(&now.preview);
        let row = kit::row(ID_PREVIEWER, text::PREVIEWER.s(), button.map_or_else(|| kit::info(""), kit::act)).enabled(on);
        let row = if matches!(now.preview.offer, Some(PluginOffer::Failed(_))) { row.warns(&says) } else { row.detail(&says) };
        let switch = kit::row(ID_PREVIEW, text::PREVIEW_FILES.s(), Set::Switch(now.preview.on)).detail(text::PREVIEW_NOTE.s()).enabled(on);
        out.push(Item::Group(kit::group(text::PREVIEW.s(), [switch, row])));

        for list in List::ALL {
            let (ids, (name, note), all) = (list.ids(), text::list(list), list.of(&now.choice));
            let row = s.selected[list as usize].as_ref().and_then(|k| all.iter().position(|p| p == k));
            let shown = all.len().clamp(1, 6) as u8;
            let mut buttons = vec![kit::button_if(ids.add, text::ADD.s(), on && can_add(list, now)), kit::button_if(ids.remove, text::REMOVE.s(), on && row.is_some())];
            if list == List::Secondary && now.choice.secondary.is_some() {
                buttons.push(kit::button_if(ids.back, text::BACK.s(), on));
            }
            let folders = Box::new(kit::list(ids.list, all.into_iter().map(Row::plain).collect(), row, shown, text::EMPTY.s()));
            let mut rows = vec![kit::row(ids.list, name, Set::List { list: folders, buttons }).detail(note).warns(said(Place::List(list))).enabled(on)];
            if list == List::Secondary {
                let field = Set::Field { field: Box::new(s.name.wide(ids.name, "", text::CUE.s())), masked: false, clears: false, short: false, buttons: vec![kit::button_if(ids.enter, text::ENTER.s(), on)] };
                rows.push(kit::row(ids.name, text::NAME.s(), field).detail(text::NAME_NOTE.s()).warns(said(Place::Name)).enabled(on));
            }
            out.push(Item::Group(kit::group(if list == List::Added { text::MORE.s() } else { "" }, rows)));
        }
        if let Some(c) = &now.computer {
            let drives = c.left_out.iter().zip(ID_DRIVE..).map(|((drive, why), id)| kit::row(id, drive, kit::info("")).detail(text::unsearched(*why)));
            let note = if *c == unknown() { text::UNKNOWN.s() } else if c.left_out.is_empty() { text::NONE_LEFT_OUT.s() } else { "" };
            out.push(Item::Group(kit::noted(kit::group(text::LEFT_OUT.s(), drives), note)));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use ft_common::lang::{self, Lang};
    use ft_files_core::wire::{Status, Unsearched};

    const GB: u64 = 1 << 30;

    fn computer(gb: u64) -> Computer {
        Computer { memory: gb * GB, names: Some(16_000_000), hard_disk: false, searched: vec!["C:".into()], left_out: vec![("D:".into(), Unsearched::Format)] }
    }

    fn now(range: FileRange, health: Health) -> FilesNow {
        FilesNow { choice: FileSearch { range, ..FileSearch::default() }, health, computer: Some(computer(32)), preview: PreviewNow { on: true, offer: None, other: None } }
    }

    fn running(names: u64) -> Health {
        Health::Running(Status { choice: 0, state: Reading::Current, names, memory: 212 << 20, disk: 189 << 20, denied: 3, not_followed: vec![], full: false })
    }

    fn page(now: &FilesNow) -> Vec<Item> {
        let mut out = Vec::new();
        items(now, &mut out);
        out
    }

    fn rows(items: &[Item]) -> impl Iterator<Item = &kit::Setting> {
        items.iter().flat_map(|i| if let Item::Group(g) = i { &g.rows[..] } else { panic!("{i:?}") })
    }

    fn offers(items: &[Item], of: Id) -> (Vec<Offer>, Option<usize>, bool) {
        rows(items).find_map(|r| if let Set::Offers(offers, selected) = &r.set { (r.id == of).then(|| (offers.clone(), *selected, !r.off)) } else { None }).unwrap()
    }

    /// REQ-1407 and REQ-1431: the reason has the numbers of this computer.
    #[test]
    fn says_why_a_tier_is_recommended() {
        let why = |gb: u64, hard_disk: bool| text::tier_why(&Computer { hard_disk, ..computer(gb) });
        assert_eq!(why(32, false), "推荐「极速」：这台电脑有 32 GB 内存，约 1,600 万个文件，「极速」最多约用 468 MB，占 1.4%。");
        assert_eq!(why(16, false), "推荐「快」：这台电脑有 16 GB 内存，约 1,600 万个文件，「快」最多约用 228 MB，占 1.4%。「极速」要用到 468 MB，占 2.9%。");
        assert!(why(8, false).starts_with("推荐「省内存」") && !why(8, false).contains("机械"));
        assert!(why(8, true).starts_with("推荐「快」") && why(8, true).ends_with("所以不推荐。"));
        assert!(text::tier_why(&Computer { names: None, ..computer(8) }).starts_with("推荐「快」：不知道"));
        lang::with(Lang::En, || assert!(why(32, false).contains("32 GB of memory and about 16.0 million files")));
    }

    /// REQ-1401 and REQ-1409: before a choice nothing is chosen, one press takes what is recommended.
    #[test]
    fn begins_with_what_is_recommended() {
        let n = now(FileRange::Unasked, Health::Off);
        let p = page(&n);
        assert_eq!((offers(&p, ID_RANGE).1, offers(&p, ID_TIER).1), (None, None));
        assert_eq!(said(&Event::Click(ID_START), &n), FilesSaid::Edit(FilesEdit::Recommended));
        let next = edited(&n.choice, &FilesEdit::Recommended, Tier::Plain).unwrap();
        assert_eq!((next.range, next.tier), (FileRange::All, Tier::Plain));
        let next = edited(&n.choice, &FilesEdit::Range(FileRange::Usual), Tier::Drive).unwrap();
        assert_eq!((next.range, next.tier), (FileRange::Usual, Tier::Drive));
        // Chosen once, the tier stays.
        let next = edited(&next, &FilesEdit::Range(FileRange::All), Tier::Plain).unwrap();
        assert_eq!(next.tier, Tier::Drive);
        // Not before it is known what is recommended.
        let n = FilesNow { computer: None, ..n };
        assert!(!offers(&page(&n), ID_RANGE).2);
        assert_eq!([said(&Event::Click(ID_START), &n), said(&Event::Choose(ID_RANGE, 0), &n)], [FilesSaid::Nothing, FilesSaid::Nothing]);
        assert_eq!(unknown().recommended(), Tier::Packed);
    }

    /// 04's REQ-453: the switch and what is to be known of it are there also while no files are searched, and cannot be used then.
    #[test]
    fn the_preview_of_files_is_switched_here() {
        let row = |items: &[Item], id: Id| rows(items).find(|r| r.id == id).cloned().unwrap();
        let switch = |items: &[Item]| if let r @ kit::Setting { set: Set::Switch(on), .. } = &row(items, ID_PREVIEW) { Some((*on, !r.off)) } else { None };
        let button = |items: &[Item]| if let r @ kit::Setting { set: Set::Button { label, .. }, .. } = &row(items, ID_PREVIEWER) { Some((label.clone(), !r.off)) } else { None };
        for (range, on) in [(FileRange::Usual, true), (FileRange::Off, false), (FileRange::Unasked, false)] {
            let n = now(range, Health::Off);
            assert_eq!((switch(&page(&n)), button(&page(&n))), (Some((true, on)), None));
            assert_eq!(row(&page(&n), ID_PREVIEW).detail, text::PREVIEW_NOTE.s(), "{range:?}");
            assert_eq!(said(&Event::Click(ID_PREVIEW), &n), if on { FilesSaid::Preview(false) } else { FilesSaid::Nothing });
            assert_eq!(said(&Event::Click(ID_PREVIEWER), &n), FilesSaid::Nothing, "there is no button");
            let n = FilesNow { preview: PreviewNow { on: false, offer: Some(PluginOffer::Install), other: None }, ..n };
            assert_eq!((switch(&page(&n)), button(&page(&n))), (Some((false, on)), Some(("安装".into(), on))));
            assert_eq!(said(&Event::Click(ID_PREVIEWER), &n), if on { FilesSaid::Previewer } else { FilesSaid::Nothing });
        }
        let of = |offer| FilesNow { preview: PreviewNow { on: true, offer: Some(offer), other: None }, ..now(FileRange::Usual, Health::Off) };
        for (offer, label) in [(PluginOffer::Enable, Some("启用")), (PluginOffer::Update, Some("更新")), (PluginOffer::Getting(None), None), (PluginOffer::Failed("连不上商店。".into()), Some("重试"))] {
            assert_eq!(button(&page(&of(offer))).map(|b| b.0).as_deref(), label);
        }
        assert_eq!(row(&page(&of(PluginOffer::Failed("连不上商店。".into()))), ID_PREVIEWER).warns, "内容由「文件预览」扩展显示。连不上商店。");
        let other = previewer(&PreviewNow { on: true, offer: None, other: Some("看图".into()) });
        assert_eq!((other.0.as_str(), other.1), ("内容由「看图」扩展显示。", None));
        assert!(previewer(&of(PluginOffer::Getting(Some(0.42))).preview).0.contains("42%"));
        for lang in [Lang::Zh, Lang::En] {
            let says = lang::with(lang, || text::PREVIEW_NOTE.s());
            assert!(says.contains("Alt+P"));
        }
    }

    /// REQ-1406 and REQ-1432: what each option costs, and what a change of it brings.
    #[test]
    fn says_what_a_change_costs() {
        let p = page(&now(FileRange::Usual, running(2_000_000)));
        let (ranges, at, _) = offers(&p, ID_RANGE);
        assert_eq!(at, Some(1));
        assert!(ranges[0].text.ends_with(text::EXPAND.s()) && ranges[0].cost == "约 1,600 万个" && ranges[0].mark == "推荐");
        assert_eq!((ranges[1].text.as_str(), ranges[1].cost.as_str()), (text::range_note(FileRange::Usual), "约 200 万个"));
        assert!(ranges[2].text.ends_with(text::OTHER.s()) && ranges[2].cost.is_empty());
        let from = |r| offers(&page(&now(r, running(5))), ID_RANGE).0.into_iter().map(|o| o.text).collect::<Vec<_>>();
        assert!(from(FileRange::All)[1..3].iter().all(|t| t.ends_with(text::NARROW.s())));
        assert!(from(FileRange::Personal)[1].ends_with(text::OTHER.s()), "what 常用文件 skips in personal folders goes");
        assert!(ranges[3].text.ends_with(text::DELETES.s()));
        let first = |r| format!("{:?}", page(&now(r, Health::Off))).matches(text::FIRST.s()).count();
        assert_eq!([FileRange::Unasked, FileRange::Off, FileRange::All].map(first), [1, 1, 0], "once, for all of them");
        let (tiers, at, enabled) = offers(&p, ID_TIER);
        assert_eq!((at, enabled), (Some(1), true));
        assert_eq!([&*tiers[0].cost, &*tiers[1].cost, &*tiers[2].cost], ["最多约 76 MB", "现在用 212 MB", "最多约 30 MB"]);
        assert_eq!(tiers[0].mark, "推荐");
    }

    /// REQ-1429: with nothing searched, only the range can be changed, and everything is still explained.
    #[test]
    fn only_the_range_can_be_changed_while_nothing_is_searched() {
        let n = now(FileRange::Off, Health::Off);
        let (tiers, _, enabled) = offers(&page(&n), ID_TIER);
        assert!(!enabled && tiers.iter().all(|t| !t.text.is_empty()));
        for id in [ID_REBUILD, List::Added.ids().add, List::Secondary.ids().enter, List::Secondary.ids().back] {
            assert_eq!(said(&Event::Click(id), &n), FilesSaid::Nothing, "{id}");
        }
        assert_eq!(said(&Event::Choose(ID_TIER, 0), &n), FilesSaid::Nothing);
        // Nor when it was switched off while a folder was picked.
        for edit in [FilesEdit::Tier(Tier::Plain), FilesEdit::Add(List::Added, r"C:\a".into()), FilesEdit::Default] {
            assert_eq!(edited(&FileSearch { secondary: Some(vec![]), ..n.choice.clone() }, &edit, Tier::Plain), None, "{edit:?}");
        }
        assert_eq!(said(&Event::Choose(ID_RANGE, 0), &n), FilesSaid::Edit(FilesEdit::Range(FileRange::All)));
    }

    /// REQ-1433: the question in the input window recommends what the page does, with the same number.
    #[test]
    fn the_question_says_what_the_page_says() {
        for lang in [Lang::Zh, Lang::En] {
            lang::with(lang, || {
                let c = computer(32);
                let (note, n) = (text::asks_note(&c), now(FileRange::Unasked, Health::Off));
                let marked = |offers: Vec<Offer>| offers.into_iter().find(|o| !o.mark.is_empty()).unwrap();
                let (range, best) = (marked(ranges(&n)), marked(tiers(&n)));
                let most = text::mb(c.recommended().most(c.names.unwrap()));
                assert!(best.cost.contains(&most) && note.contains(&most) && note.contains(&best.label) && note.contains(&range.label), "{note}");
                // Why, where it is not the share of the memory.
                assert!(note.contains("32 GB") && note.contains('%'), "{note}");
                let slow = text::asks_note(&Computer { hard_disk: true, ..computer(8) });
                assert!(slow.contains(text::tier(Tier::Packed)) && slow.contains(text::tier(Tier::Drive)) && slow.contains(" MB") && !slow.contains('%'), "{slow}");
                let unknown = text::asks_note(&unknown());
                assert!(unknown.contains(text::tier(Tier::Packed)) && unknown.contains(["不知道", "unknown"][usize::from(lang == Lang::En)]) && !unknown.contains(" MB"), "{unknown}");
            });
        }
    }

    #[test]
    fn the_lists_are_edited() {
        let mut n = now(FileRange::All, running(5));
        let ids = List::Secondary.ids();
        assert_eq!(said(&Event::Click(List::Excluded.ids().add), &n), FilesSaid::Pick(List::Excluded));
        for computer in [None, Some(unknown())] {
            let n = FilesNow { computer, ..n.clone() };
            assert_eq!(said(&Event::Click(List::Added.ids().add), &n), FilesSaid::Nothing);
            assert_eq!(format!("{:?}", page(&n)).contains(text::UNKNOWN.s()), n.computer.is_some());
        }
        said(&Event::Typed(ids.name, " build/out/ ".into()), &n);
        let FilesSaid::Edit(edit) = said(&Event::Enter(ids.name), &n) else { panic!() };
        assert_eq!(edit, FilesEdit::Add(List::Secondary, r"build\out".into()));
        let name = || STATE.with(|s| s.borrow().name.text().to_string());
        done(&FilesEdit::Add(List::Secondary, "another".into()), &n);
        assert_eq!(name(), " build/out/ ", "until it is saved");
        // With nothing searched its box is off, and what is in it stays.
        let field = |n: &FilesNow| rows(&page(n)).find(|r| r.id == ids.name).map(|r| (r.off, r.set.clone())).unwrap();
        let (off, there) = (field(&now(FileRange::Off, Health::Off)), field(&n));
        assert_eq!((off.0, there.0, name().as_str()), (true, false, " build/out/ "));
        let boxed = |set: Set| if let Set::Field { field, .. } = set { *field } else { panic!() };
        assert_eq!(boxed(off.1), boxed(there.1), "the window leaves its text alone");
        done(&edit, &n);
        assert_eq!(name(), "");
        // What is there already, or is not, leaves the list the one that FinalTools comes with.
        let first = crate::files::secondary()[0].to_uppercase();
        assert_eq!(edited(&n.choice, &FilesEdit::Add(List::Secondary, first), Tier::Plain), None);
        assert_eq!(edited(&n.choice, &FilesEdit::Remove(List::Secondary, "x".into()), Tier::Plain), None);
        n.choice = edited(&n.choice, &edit, Tier::Plain).unwrap();
        let all = List::Secondary.of(&n.choice);
        assert_eq!((all.len(), all.last().map(String::as_str)), (crate::files::secondary().len() + 1, Some(r"build\out")));
        assert_eq!(edited(&n.choice, &FilesEdit::Add(List::Secondary, r"BUILD\out".into()), Tier::Plain), None, "there already");
        said(&Event::Select(ids.list, 0), &n);
        let FilesSaid::Edit(edit) = said(&Event::Click(ids.remove), &n) else { panic!() };
        assert_eq!(edit, FilesEdit::Remove(List::Secondary, all[0].clone()));
        assert_eq!(edited(&n.choice, &FilesEdit::Default, Tier::Plain).unwrap().secondary, None);
        for bad in ["", " \\ ", "a*b", "..", r"a\..\b", "a:b:c", r"C:\a\\b", r"C:\\a", "C://a", "*:", r"1:\a", r"字:\a", r"\\server\share", "//server/share", "D:", r"D:\"] {
            assert!(typed(bad).is_err(), "{bad:?}");
        }
        n.choice.excluded = vec![r"C:\École".into()];
        assert_eq!(edited(&n.choice, &FilesEdit::Add(List::Excluded, r"c:\école\".into()), Tier::Plain), None, "the same to the rules");
        assert!(picked(List::Excluded, r"\\server\share".into(), &n).is_err() && picked(List::Added, r"d:\a".into(), &n).is_err());
        assert!(picked(List::Added, r"E:\a".into(), &n).is_err() && picked(List::Secondary, r"C:\".into(), &n).is_err());
        assert!(picked(List::Excluded, r"D:\a".into(), &n).is_ok() && picked(List::Added, r"c:\a".into(), &n).is_ok());
        assert!(picked(List::Excluded, r"D:\".into(), &n).is_ok() && picked(List::Secondary, r"C:\a".into(), &n).is_ok());
        assert_eq!(typed(r"D:\Games\").as_deref(), Ok(r"D:\Games"));
        enter();
    }

    /// REQ-405: why something was not done is said where it was asked for. 恢复默认 is there once there is something to put back.
    #[test]
    fn a_refusal_is_said_where_it_was_asked_for() {
        enter();
        let mut n = now(FileRange::All, running(5));
        let ids = List::Secondary.ids();
        let warns = |n: &FilesNow| {
            let all = page(n);
            let mut at: Vec<Id> = rows(&all).filter(|r| !r.warns.is_empty()).map(|r| r.id).collect();
            at.extend(all.iter().filter_map(|i| if let Item::Group(g) = i { (!g.warns.is_empty()).then(|| g.rows[0].id) } else { None }));
            at
        };
        said(&Event::Enter(ids.name), &n);
        assert_eq!(warns(&n), [ids.name]);
        for (event, list, at) in [(Event::Click(ids.add), Some(List::Secondary), ids.list), (Event::Choose(ID_TIER, 0), None, ID_TIER), (Event::Choose(ID_RANGE, 0), None, ID_RANGE)] {
            said(&event, &n);
            say(list, "no");
            assert_eq!(warns(&n), [at], "{event:?}");
        }
        said(&Event::Click(ids.add), &n);
        assert!(warns(&n).is_empty(), "not on another row while the folder is picked");
        let back = |n: &FilesNow| rows(&page(n)).any(|r| matches!(&r.set, Set::List { buttons, .. } if buttons.iter().any(|b| b.id == ids.back)));
        assert!(!back(&n));
        n.choice.secondary = Some(vec![]);
        assert!(back(&n));
        enter();
    }

    /// REQ-1430: all of it in both languages, and nothing the page says holds a path but those the person added.
    #[test]
    fn everything_is_said_in_both_languages() {
        let healths = [Health::Off, Health::Starting, running(1234), Health::Stopped(Why::Ended), Health::Stopped(Why::NoFolder)];
        for health in healths {
            let n = now(FileRange::All, health);
            let texts = |l: Lang| lang::with(l, || format!("{:?}", page(&n)));
            let (zh, en) = (texts(Lang::Zh), texts(Lang::En));
            assert!(zh.contains("个人文件夹") && en.contains("Personal folders"));
            assert!(!en.chars().any(|c| ('\u{4e00}'..'\u{9fff}').contains(&c)), "{en}");
        }
    }
}
