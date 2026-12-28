//! What the notes' window says.

use ft_common::lang::Text;
use ft_common::{lang, tr, trf};
use std::path::{Path, PathBuf};

use super::Flushed;

use ft_notes_core::library::FolderError;
use ft_notes_win::export::Exported;
use ft_notes_win::files::Unusable;
use ft_notes_win::picture::Refused;

pub(super) const FAILING: Text = Text::new("没有保存成功。内容还在这个窗口里，会自动重试；请检查磁盘空间，以及数据文件夹能不能写入。", "Not saved yet. Your changes are still in this window, and FinalTools will keep trying to save them. Make sure the disk has free space and the data folder can be written to.");
pub(super) const TOO_LONG: Text = Text::new("一条笔记的文字最多 1 MB，这次的内容放不下，没有加入。", "A note can hold up to 1 MB of text. This doesn’t fit, so it wasn’t added.");
pub(super) const PICTURES_GONE: Text = Text::new("粘贴的内容里有图片已经永久删除，没有放入。", "An image in the pasted content was permanently deleted, so it wasn’t added.");
pub(super) const PICTURE_MISSING: Text = Text::new("这张图片不见了，或者已经损坏。", "This image is missing or damaged.");
pub(super) const NOT_COPIED: Text = Text::new("没有复制图片：剪贴板被其他程序占用。", "The image wasn’t copied because another app is using the clipboard.");
pub(super) const NOT_SAVED_AS: Text = Text::new("图片没有存成文件。请换一个位置再试。", "The image couldn’t be saved. Try another location.");
pub(super) const TAKE_BACK: Text = Text::new("撤销", "Undo");
pub(super) const NOT_EXPORTED: Text = Text::new("没有开始导出。请再试一次。", "The export couldn’t start. Try again.");
pub(super) const NOTHING_TO_EXPORT: Text = Text::new("这里没有可以导出的笔记。", "There are no notes to export.");
pub(super) const STILL_READING: Text = Text::new("笔记还没有读完，请稍后再试。", "Your notes are still loading. Try again later.");
pub(super) const STILL_EXPORTING: Text = Text::new("上一次导出还没有完成，请稍后再试。", "The last export is still in progress. Try again later.");
/// The new folder that an export of everything makes.
pub(super) const EXPORT_FOLDER: &str = "FinalTools 笔记";

pub(super) const QUIT_TITLE: Text = Text::new("退出 FinalTools", "Quit FinalTools");
pub(super) const QUIT: Text = Text::new("退出", "Quit");
pub(super) const UPDATE_TITLE: Text = Text::new("更新 FinalTools", "Update FinalTools");
pub(super) const UPDATE: Text = Text::new("更新", "Update");

pub(super) const DELETE_TITLE: Text = Text::new("永久删除", "Delete Permanently");
pub(super) const EMPTY_TITLE: Text = Text::new("清空最近删除", "Empty Recently Deleted");
pub(super) const EMPTY: Text = Text::new("清空", "Empty");
pub(super) const FOLDER_TITLE: Text = Text::new("删除文件夹", "Delete Folder");
pub(super) const DELETE: Text = Text::new("删除", "Delete");

/// REQ-1136: what is lost when the program ends now. `None` when that is nothing.
pub(super) fn leaving(done: Flushed, when: &str, ok: &str) -> Option<String> {
    let all = [
        (done.notes, tr!("有笔记没有保存成功", "Some notes weren’t saved"), tr!("没有保存的改动会丢失", "unsaved changes will be lost")),
        (done.pictures, tr!("有图片还没有放进笔记，或者没能放进", "Some images aren’t in their notes yet, or couldn’t be added"), tr!("那些图片不会留在笔记里", "those images won’t be kept in your notes")),
        (done.files, tr!("另存的图片还没有写完，或者没有写成", "An image is still being saved to a file, or couldn’t be saved"), tr!("那个文件可能不会出现", "that file may be missing")),
        (done.exported, tr!("导出还没有完成，或者没有全部导出", "An export isn’t finished, or some items couldn’t be exported"), tr!("导出的文件会不齐全", "the exported files will be incomplete")),
    ];
    let (is, lost): (Vec<&str>, Vec<&str>) = all.into_iter().filter(|(done, ..)| !done).map(|(_, is, lost)| (is, lost)).unzip();
    (!is.is_empty()).then(|| trf!("{}。{when}，{}。确定{ok}吗？", "{}. {when}, {}. {ok} anyway?", is.join(tr!("；", ". ")), lost.join(tr!("，", ", "))))
}

/// REQ-1137: how an export ended. It says no name and no path.
pub(super) fn exported(done: &Exported) -> String {
    use std::io::ErrorKind;
    let missing = match done.missing {
        0 => String::new(),
        n => trf!(zh: ("有 {n} 张图片不见了，或者已经损坏，没有导出。"), en: (" Not exported because they’re missing or damaged: {}.", lang::count(n, "image", "images"))),
    };
    let Some(why) = done.stopped else {
        return trf!(zh: ("已导出 {} 条笔记。{missing}", done.notes), en: ("Exported {}.{missing}", lang::count(done.notes, "note", "notes")));
    };
    let why = match why {
        ErrorKind::StorageFull => tr!("磁盘已满", "the disk is full"),
        ErrorKind::PermissionDenied => tr!("没有权限写入那个位置", "you don’t have permission to write to this location"),
        ErrorKind::NotFound => tr!("那个位置不见了", "the location no longer exists"),
        _ => tr!("那个位置写不进去", "the location can’t be written to"),
    };
    let left = if done.left { tr!("有一条没有写完的留在了那里。", " An unfinished note was left there.") } else { "" };
    trf!(zh: ("导出没有完成：{why}。已导出 {} 条笔记。{missing}{left}", done.notes), en: ("The export couldn’t be completed: {why}. Exported {}.{missing}{left}", lang::count(done.notes, "note", "notes")))
}

pub(super) fn trashed(count: usize) -> String {
    trf!(zh: ("已删除 {count} 条笔记，可以在「最近删除」里找到。"), en: ("Deleted {}. To recover deleted notes, go to Recently Deleted.", lang::count(count, "note", "notes")))
}

pub(super) fn days(left: u64) -> String {
    trf!(zh: ("还剩 {left} 天"), en: ("{} left", lang::count(left, "day", "days")))
}

/// REQ-1134.
pub(super) fn delete_for_good(count: usize) -> String {
    match count {
        1 => tr!("这条笔记和它的图片会从磁盘上移除，不能恢复。确定永久删除吗？", "This note and its images will be deleted from this PC. You can’t undo this action. Delete permanently?").into(),
        _ => trf!("这 {count} 条笔记和它们的图片会从磁盘上移除，不能恢复。确定永久删除吗？", "These {count} notes and their images will be deleted from this PC. You can’t undo this action. Delete permanently?"),
    }
}

/// REQ-1134.
pub(super) fn empty_trash(count: usize) -> String {
    trf!(zh: ("「最近删除」里的 {count} 条笔记和它们的图片会从磁盘上移除，不能恢复。确定清空吗？"), en: ("{} in Recently Deleted, including all images, will be deleted from this PC. You can’t undo this action. Empty Recently Deleted?", lang::count(count, "note", "notes")))
}

/// REQ-1127.
pub(super) fn delete_folder(name: &str, count: usize) -> String {
    trf!(zh: ("文件夹「{}」里有 {count} 条笔记，删除后它们会进入「最近删除」。确定删除吗？", clipped(name, 30)), en: ("The folder “{}” contains {}. Deleting the folder moves its contents to Recently Deleted. Delete it?", clipped(name, 30), lang::count(count, "note", "notes")))
}

/// REQ-1125.
pub(super) fn folder_refused(why: FolderError) -> &'static str {
    match why {
        FolderError::EmptyName => tr!("名称不能为空", "Enter a name"),
        FolderError::NameTaken => tr!("已经有这个名称了", "This name is already in use. Choose another name"),
        FolderError::IdTaken => tr!("没有建成，请再试一次", "The folder couldn’t be created. Try again"),
        FolderError::Unreadable => tr!("文件夹的记录读不出来，现在不能改动", "The folder list can’t be read, so folders can’t be changed right now"),
    }
}

/// SAFE-1102: what could not be read, and where it is. `None` when all was.
pub(super) fn unreadable(unusable: &[(PathBuf, Unusable)], dir: &Path) -> Option<String> {
    if unusable.is_empty() {
        return None;
    }
    let count = |why| unusable.iter().filter(|(_, w)| *w == why).count();
    let reasons = [(Unusable::Damaged, tr!("已损坏", "damaged")), (Unusable::Newer, tr!("来自更新的版本", "from a newer version")), (Unusable::NoAccess, tr!("无法读取", "unreadable"))];
    let reasons: Vec<String> =
        reasons.into_iter().map(|(why, says)| (count(why), says)).filter(|(n, _)| *n > 0).map(|(n, says)| trf!("{n} 个{says}", "{n} {says}")).collect();
    Some(trf!("有笔记文件读不出来：{}。它们原样留在 {}，其他笔记不受影响。", "Some notes couldn’t be read: {}. Their files are unchanged in {}, and your other notes aren’t affected.", reasons.join(tr!("，", ", ")), dir.display()))
}

/// REQ-1117, REQ-1121: what was not put in, and why. `None` when all was.
pub(super) fn refused(pictures: &[(Option<PathBuf>, Refused)]) -> Option<String> {
    const NAMED: usize = 3;
    let what = |file: &Option<PathBuf>| match file.as_deref().and_then(Path::file_name) {
        Some(name) => trf!("「{}」", "“{}”", clipped(&name.to_string_lossy(), 40)),
        None => tr!("剪贴板里的图片", "The image on the clipboard").into(),
    };
    let mut says: Vec<String> = pictures.iter().take(NAMED).map(|(file, why)| trf!("{}{}", "{} ({})", what(file), reason(*why))).collect();
    if pictures.len() > NAMED {
        says.push(trf!(zh: ("另外 {} 个也没有放入", pictures.len() - NAMED), en: ("{} also not added", lang::count(pictures.len() - NAMED, "more was", "more were"))));
    }
    (!says.is_empty()).then(|| trf!("没有放入：{}。", "Not added: {}.", says.join(tr!("；", "; "))))
}

/// Chosen things that are no files with a path, a phone's for one: Windows gives them no name to say.
pub(super) fn left_out(count: usize) -> String {
    trf!(zh: ("选中的有 {count} 个不是这台电脑上的文件，没有放入；请先复制到这台电脑。"), en: ("{} not on this PC and can’t be added. Copy to this PC first.", lang::count(count, "selected file is", "selected files are")))
}

fn reason(why: Refused) -> &'static str {
    match why {
        Refused::Unsupported => tr!("不是支持的图片（PNG、JPEG、WebP、GIF、BMP）", "unsupported format; use PNG, JPEG, WebP, GIF, or BMP"),
        Refused::Damaged => tr!("已经损坏", "damaged"),
        Refused::TooLarge => tr!("太大（文件最多 20 MB，宽 × 高 × 4 最多 64 MB）", "too large; the limit is 20 MB per file, and 64 MB for width × height × 4"),
        Refused::NoAccess => tr!("读不到", "can’t be read"),
        Refused::Network => tr!("在另一台电脑上，请先复制到这台电脑", "on another computer; copy it to this PC first"),
        Refused::NotKept => tr!("没能保存副本，请检查磁盘空间", "couldn’t save a copy; make sure the disk has free space"),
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
        let says = |notes, pictures, files| leaving(Flushed { notes, pictures, files, exported: true }, "现在退出", QUIT.s());
        assert_eq!(says(true, true, true), None);
        assert_eq!(says(false, true, true).unwrap(), "有笔记没有保存成功。现在退出，没有保存的改动会丢失。确定退出吗？");
        assert!(!says(true, true, false).unwrap().contains("笔记"));
        let all = "有笔记没有保存成功；有图片还没有放进笔记，或者没能放进；另存的图片还没有写完，或者没有写成。\
                   现在退出，没有保存的改动会丢失，那些图片不会留在笔记里，那个文件可能不会出现。确定退出吗？";
        assert_eq!(says(false, false, false).unwrap(), all);
        let export = leaving(Flushed { exported: false, ..Flushed::ALL }, "现在退出", QUIT.s()).unwrap();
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
        let ends = |n: usize| lang::with(lang::Lang::En, || refused(&many[..n]).unwrap());
        assert!(ends(4).ends_with("; 1 more was not added either.") && ends(5).ends_with("; 2 more were not added either."), "{}", ends(4));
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
