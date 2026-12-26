//! What the notes' window says.

use std::path::{Path, PathBuf};

use super::Flushed;

use ft_notes_core::library::FolderError;
use ft_notes_win::export::Exported;
use ft_notes_win::files::Unusable;
use ft_notes_win::picture::Refused;

pub(super) const FAILING: &str = "没有保存成功。内容还在这个窗口里，会自动重试；请检查磁盘空间，以及数据文件夹能不能写入。";
pub(super) const TOO_LONG: &str = "一条笔记的文字最多 1 MB，这次的内容放不下，没有加入。";
pub(super) const PICTURES_GONE: &str = "粘贴的内容里有图片已经永久删除，没有放入。";
pub(super) const PICTURE_MISSING: &str = "这张图片不见了，或者已经损坏。";
pub(super) const NOT_COPIED: &str = "没有复制图片：剪贴板被其他程序占用。";
pub(super) const NOT_SAVED_AS: &str = "图片没有存成文件。请换一个位置再试。";
pub(super) const TAKE_BACK: &str = "撤销";
pub(super) const NOT_EXPORTED: &str = "没有开始导出。请再试一次。";
pub(super) const NOTHING_TO_EXPORT: &str = "这里没有可以导出的笔记。";
pub(super) const STILL_READING: &str = "笔记还没有读完，请稍后再试。";
pub(super) const STILL_EXPORTING: &str = "上一次导出还没有完成，请稍后再试。";
/// The new folder that an export of everything makes.
pub(super) const EXPORT_FOLDER: &str = "FinalTools 笔记";

pub(super) const QUIT_TITLE: &str = "退出 FinalTools";
pub(super) const QUIT: &str = "退出";
pub(super) const UPDATE_TITLE: &str = "更新 FinalTools";
pub(super) const UPDATE: &str = "更新";

pub(super) const DELETE_TITLE: &str = "永久删除";
pub(super) const EMPTY_TITLE: &str = "清空最近删除";
pub(super) const EMPTY: &str = "清空";
pub(super) const FOLDER_TITLE: &str = "删除文件夹";
pub(super) const DELETE: &str = "删除";

/// REQ-1136: what is lost when the program ends now. `None` when that is nothing.
pub(super) fn leaving(done: Flushed, when: &str, ok: &str) -> Option<String> {
    let all = [
        (done.notes, "有笔记没有保存成功", "没有保存的改动会丢失"),
        (done.pictures, "有图片还没有放进笔记，或者没能放进", "那些图片不会留在笔记里"),
        (done.files, "另存的图片还没有写完，或者没有写成", "那个文件可能不会出现"),
        (done.exported, "导出还没有完成，或者没有全部导出", "导出的文件会不齐全"),
    ];
    let (is, lost): (Vec<&str>, Vec<&str>) = all.into_iter().filter(|(done, ..)| !done).map(|(_, is, lost)| (is, lost)).unzip();
    (!is.is_empty()).then(|| format!("{}。{when}，{}。确定{ok}吗？", is.join("；"), lost.join("，")))
}

/// REQ-1137: how an export ended. It says no name and no path.
pub(super) fn exported(done: &Exported) -> String {
    use std::io::ErrorKind;
    let missing = match done.missing {
        0 => String::new(),
        n => format!("有 {n} 张图片不见了，或者已经损坏，没有导出。"),
    };
    let Some(why) = done.stopped else {
        return format!("已导出 {} 条笔记。{missing}", done.notes);
    };
    let why = match why {
        ErrorKind::StorageFull => "磁盘已满",
        ErrorKind::PermissionDenied => "没有权限写入那个位置",
        ErrorKind::NotFound => "那个位置不见了",
        _ => "那个位置写不进去",
    };
    let left = if done.left { "有一条没有写完的留在了那里。" } else { "" };
    format!("导出没有完成：{why}。已导出 {} 条笔记。{missing}{left}", done.notes)
}

pub(super) fn trashed(count: usize) -> String {
    format!("已删除 {count} 条笔记，可以在「最近删除」里找到。")
}

pub(super) fn days(left: u64) -> String {
    format!("还剩 {left} 天")
}

/// REQ-1134.
pub(super) fn delete_for_good(count: usize) -> String {
    match count {
        1 => "这条笔记和它的图片会从磁盘上移除，不能恢复。确定永久删除吗？".into(),
        _ => format!("这 {count} 条笔记和它们的图片会从磁盘上移除，不能恢复。确定永久删除吗？"),
    }
}

/// REQ-1134.
pub(super) fn empty_trash(count: usize) -> String {
    format!("「最近删除」里的 {count} 条笔记和它们的图片会从磁盘上移除，不能恢复。确定清空吗？")
}

/// REQ-1127.
pub(super) fn delete_folder(name: &str, count: usize) -> String {
    format!("文件夹「{}」里有 {count} 条笔记，删除后它们会进入「最近删除」。确定删除吗？", clipped(name, 30))
}

/// REQ-1125.
pub(super) fn folder_refused(why: FolderError) -> &'static str {
    match why {
        FolderError::EmptyName => "名称不能为空",
        FolderError::NameTaken => "已经有这个名称了",
        FolderError::IdTaken => "没有建成，请再试一次",
        FolderError::Unreadable => "文件夹的记录读不出来，现在不能改动",
    }
}

/// SAFE-1102: what could not be read, and where it is. `None` when all was.
pub(super) fn unreadable(unusable: &[(PathBuf, Unusable)], dir: &Path) -> Option<String> {
    if unusable.is_empty() {
        return None;
    }
    let count = |why| unusable.iter().filter(|(_, w)| *w == why).count();
    let reasons = [(Unusable::Damaged, "已损坏"), (Unusable::Newer, "来自更新的版本"), (Unusable::NoAccess, "无法读取")];
    let reasons: Vec<String> =
        reasons.into_iter().map(|(why, says)| (count(why), says)).filter(|(n, _)| *n > 0).map(|(n, says)| format!("{n} 个{says}")).collect();
    Some(format!("有笔记文件读不出来：{}。它们原样留在 {}，其他笔记不受影响。", reasons.join("，"), dir.display()))
}

/// REQ-1117, REQ-1121: what was not put in, and why. `None` when all was.
pub(super) fn refused(pictures: &[(Option<PathBuf>, Refused)]) -> Option<String> {
    const NAMED: usize = 3;
    let what = |file: &Option<PathBuf>| match file.as_deref().and_then(Path::file_name) {
        Some(name) => format!("「{}」", clipped(&name.to_string_lossy(), 40)),
        None => "剪贴板里的图片".into(),
    };
    let mut says: Vec<String> = pictures.iter().take(NAMED).map(|(file, why)| format!("{}{}", what(file), reason(*why))).collect();
    if pictures.len() > NAMED {
        says.push(format!("另外 {} 个也没有放入", pictures.len() - NAMED));
    }
    (!says.is_empty()).then(|| format!("没有放入：{}。", says.join("；")))
}

/// Chosen things that are no files with a path, a phone's for one: Windows gives them no name to say.
pub(super) fn left_out(count: usize) -> String {
    format!("选中的有 {count} 个不是这台电脑上的文件，没有放入；请先复制到这台电脑。")
}

fn reason(why: Refused) -> &'static str {
    match why {
        Refused::Unsupported => "不是支持的图片（PNG、JPEG、WebP、GIF、BMP）",
        Refused::Damaged => "已经损坏",
        Refused::TooLarge => "太大（文件最多 20 MB，宽 × 高 × 4 最多 64 MB）",
        Refused::NoAccess => "读不到",
        Refused::Network => "在另一台电脑上，请先复制到这台电脑",
        Refused::NotKept => "没能保存副本，请检查磁盘空间",
    }
}

/// The first `most` characters of a text, with dots when there are more.
pub(super) fn clipped(text: &str, most: usize) -> String {
    match text.char_indices().nth(most) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_that_would_be_lost_is_named() {
        let says = |notes, pictures, files| leaving(Flushed { notes, pictures, files, exported: true }, "现在退出", QUIT);
        assert_eq!(says(true, true, true), None);
        assert_eq!(says(false, true, true).unwrap(), "有笔记没有保存成功。现在退出，没有保存的改动会丢失。确定退出吗？");
        assert!(!says(true, true, false).unwrap().contains("笔记"));
        let all = "有笔记没有保存成功；有图片还没有放进笔记，或者没能放进；另存的图片还没有写完，或者没有写成。\
                   现在退出，没有保存的改动会丢失，那些图片不会留在笔记里，那个文件可能不会出现。确定退出吗？";
        assert_eq!(says(false, false, false).unwrap(), all);
        let export = leaving(Flushed { exported: false, ..Flushed::ALL }, "现在退出", QUIT).unwrap();
        assert_eq!(export, "导出还没有完成，或者没有全部导出。现在退出，导出的文件会不齐全。确定退出吗？");
    }

    #[test]
    fn the_end_of_an_export_says_what_is_there_and_what_is_not() {
        let done = |notes, missing, stopped| exported(&Exported { notes, missing, stopped, left: false });
        assert_eq!(done(3, 0, None), "已导出 3 条笔记。");
        assert_eq!(done(3, 1, None), "已导出 3 条笔记。有 1 张图片不见了，或者已经损坏，没有导出。");
        let full = done(2, 0, Some(std::io::ErrorKind::StorageFull));
        assert_eq!(full, "导出没有完成：磁盘已满。已导出 2 条笔记。");
        let left = exported(&Exported { stopped: Some(std::io::ErrorKind::Other), left: true, ..Exported::default() });
        assert_eq!(left, "导出没有完成：那个位置写不进去。已导出 0 条笔记。有一条没有写完的留在了那里。");
    }

    #[test]
    fn every_picture_that_was_refused_has_its_reason() {
        assert_eq!(refused(&[]), None);
        let file = |name: &str| Some(PathBuf::from(format!(r"C:\a\{name}")));
        let all = [Refused::Unsupported, Refused::Damaged, Refused::TooLarge, Refused::NoAccess, Refused::Network, Refused::NotKept];
        let mut says: Vec<String> = all.iter().map(|why| refused(&[(file("b.txt"), *why)]).unwrap()).collect();
        assert!(says.iter().all(|s| s.contains("「b.txt」") && !s.contains(r"C:\a")), "{says:?}");
        says.dedup();
        assert_eq!(says.len(), all.len());
        assert!(refused(&[(None, Refused::TooLarge)]).unwrap().contains("剪贴板里的图片"));
        let many: Vec<_> = (0..5).map(|i| (file(&format!("{i}.txt")), Refused::Unsupported)).collect();
        let says = refused(&many).unwrap();
        assert!(says.contains("「2.txt」") && !says.contains("「3.txt」") && says.contains("另外 2 个"), "{says}");
    }

    #[test]
    fn what_cannot_be_read_is_counted_by_reason() {
        let dir = Path::new(r"C:\data\notes");
        assert_eq!(unreadable(&[], dir), None);
        let one = |why| (dir.join("x.json"), why);
        let says = unreadable(&[one(Unusable::Damaged), one(Unusable::Newer), one(Unusable::Damaged)], dir).unwrap();
        assert!(says.contains("2 个已损坏，1 个来自更新的版本") && !says.contains("无法读取") && says.contains(r"C:\data\notes"), "{says}");
    }

    #[test]
    fn a_long_name_is_cut_between_characters() {
        assert_eq!(clipped("一二三", 3), "一二三");
        assert_eq!(clipped("一二三四", 3), "一二三…");
    }
}
