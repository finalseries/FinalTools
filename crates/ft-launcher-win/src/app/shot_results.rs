//! The rows of 15-shots in the input window, and what is done with one of them. What finds them is [`super::shots`].

use std::cell::RefCell;
use std::sync::{Arc, OnceLock};

use ft_actions_core::action::{Failure, Outcome};
use ft_actions_core::offer::CopyPath;
use ft_clip_core::content::{Alpha, ImageBody};
use ft_clip_core::model::{ItemId, Time};
use ft_launcher_core::files::{FilePath, FileUse};
use ft_launcher_core::settings::ReadPictures;
use ft_launcher_core::shots::{ShotItem, ShotPart};
use ft_launcher_core::session::{LaunchRequest, View};
use ft_shots_core::index::Hit;
use ft_shots_core::record::Own;
use ft_shots_core::wire::Source;
use ft_shots_core::{Class, Place};
use ft_ui::input_window::THUMB;

use super::*;

// ------------------------------------------------------------------------------------------------- rows

/// The heading of a part; how many there are once all of them show (15's REQ-1517).
pub(super) fn heading(section: Section, v: &View) -> String {
    let part = if section == Section::OtherPictures { ShotPart::Others } else { ShotPart::Main };
    match (section, v.shots_totals[part as usize]) {
        (Section::Films, None) => tr!("录屏", "Recordings").into(),
        (Section::Films, Some(n)) => trf!("录屏（共找到 {n} 个）", "Recordings ({n} found)"),
        (Section::OtherPictures, None) => tr!("其他图片", "Other Images").into(),
        (Section::OtherPictures, Some(n)) => trf!("其他图片（共找到 {n} 个）", "Other Images ({n} found)"),
        (_, None) => tr!("截图", "Screenshots").into(),
        (_, Some(n)) => trf!("截图（共找到 {n} 个）", "Screenshots ({n} found)"),
    }
}

/// 15's REQ-1518.
pub(super) fn explains_reading() -> &'static str {
    tr!(
        "开启后可以用图里的文字查找。文字在这台电脑上识别，图片不会上传，认出的文字加密保存在本机。",
        "Turn this on to search for the text in images. Text is recognized on this PC, your images are never uploaded, and the recognized text is stored encrypted on this PC."
    )
}

pub(super) fn answer_label(on: bool) -> &'static str {
    if on { tr!("开启", "Turn On") } else { tr!("不用了", "No Thanks") }
}

/// The row of `hit`. Called inside [`with`]: the thumbnail is asked for without the app's state.
pub(super) fn row(hit: &Hit, selected: bool, dpi: u32) -> SceneLine {
    let film = hit.class == Class::Film;
    let glyph = if film { '\u{E714}' } else { '\u{E8B9}' };
    let picture = shots::thumb(&hit.place, px(dpi, THUMB.0 as u32) as u32, px(dpi, THUMB.1 as u32) as u32);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64);
    SceneLine::Shot { selected, name: name(hit), second: second(hit, now), picture, glyph, film }
}

fn name(hit: &Hit) -> Marked {
    if !hit.name.is_empty() {
        return Marked { text: hit.name.clone(), marks: hit.name_marks.clone() };
    }
    let class = match hit.class {
        Class::Shot => tr!("截图", "Screenshot"),
        Class::LongShot => tr!("长截图", "Scrolling Screenshot"),
        Class::Film => tr!("录屏", "Recording"),
        Class::Picture => tr!("图片", "Image"),
    };
    Marked::plain(match hit.size {
        Some((w, h)) => format!("{class} {w} × {h}"),
        None => class.into(),
    })
}

/// When, in which program and how long, as far as it is known; or the text of the picture that was looked for. The time
/// comes first in both, where the end of a long line cannot cut it off.
fn second(hit: &Hit, now: i64) -> Marked {
    const BETWEEN: &str = "  ·  ";
    let mut text = crate::history::ago(Time(now), Time(hit.at));
    let mut add = |more: &str| {
        text.push_str(BETWEEN);
        text.push_str(more);
    };
    if let Some(s) = &hit.snippet {
        add("");
        let shift = text.chars().count() as u32;
        text.push_str(&s.text);
        return Marked { text, marks: s.marks.iter().map(|m| m + shift).collect() };
    }
    if let Some(program) = hit.program.as_deref().filter(|p| !p.is_empty()) {
        add(program);
    }
    if let Some(ms) = hit.length_ms {
        add(&length(ms));
    }
    Marked::plain(text)
}

/// `0:10`, or `1:02:03`.
fn length(ms: u32) -> String {
    let s = (u64::from(ms) + 500) / 1000;
    match s / 3600 {
        0 => format!("{}:{:02}", s / 60, s % 60),
        h => format!("{h}:{:02}:{:02}", s / 60 % 60, s % 60),
    }
}

pub(super) fn look(item: &ShotItem) -> (u8, char, String) {
    let (_, folder, open_location) = item_look(&MenuItem::OpenLocation);
    let (_, copy, copy_path) = file_look(&FileItem::CopyPath);
    match item {
        ShotItem::Open => (0, '\u{E8E5}', tr!("打开", "Open").into()),
        ShotItem::CopyPicture => (0, copy, tr!("复制图片", "Copy Image").into()),
        ShotItem::CopyFile => (0, copy, tr!("复制文件", "Copy File").into()),
        ShotItem::Pin => (0, '\u{E840}', tr!("贴图", "Pin to Screen").into()),
        ShotItem::OpenLocation => (1, folder, open_location),
        ShotItem::CopyPath => (1, copy, copy_path),
    }
}

/// Why something of the menu failed (15's REQ-1523). A file that is gone, or did not open, has its own notice.
pub(super) fn failed_text(item: ShotItem, failure: Failure) -> String {
    match (item, failure) {
        (ShotItem::CopyPath, _) => file_failed_text(ContentKind::CopyPath, failure),
        (_, Failure::ClipboardBusy) => file_failed_text(ContentKind::CopyPath, failure),
        (ShotItem::CopyFile, Failure::ClipboardEmptied) => tr!("复制文件没有完成，剪贴板已被清空。", "The file couldn’t be copied, and the clipboard is now empty.").into(),
        (ShotItem::CopyFile, Failure::ClipboardLate) => tr!("复制文件没有及时完成，剪贴板可能稍后改变。", "Copying the file is taking longer than expected. The clipboard may still change.").into(),
        (ShotItem::CopyFile, Failure::TooLate) => tr!("没有复制文件：已超时或已重新呼出。", "The file wasn’t copied because it took too long, or the launcher was opened again.").into(),
        (ShotItem::CopyFile, _) => tr!("没有复制文件：这个文件现在无法读取。", "The file wasn’t copied because it can’t be read right now.").into(),
        (_, Failure::ClipboardEmptied) => tr!("复制图片没有完成，剪贴板已被清空。", "The image couldn’t be copied, and the clipboard is now empty.").into(),
        (_, Failure::ClipboardLate) => tr!("复制图片没有及时完成，剪贴板可能稍后改变。", "Copying the image is taking longer than expected. The clipboard may still change.").into(),
        (ShotItem::Pin, Failure::TooLate) => tr!("没有贴图：已超时或已重新呼出。", "The image wasn’t pinned because it took too long, or the launcher was opened again.").into(),
        (_, Failure::TooLate) => tr!("没有复制图片：已超时或已重新呼出。", "The image wasn’t copied because it took too long, or the launcher was opened again.").into(),
        (ShotItem::Pin, _) => tr!("没有贴图：这张图片现在无法读取。", "The image wasn’t pinned because it can’t be read right now.").into(),
        _ => tr!("没有复制图片：这张图片现在无法读取。", "The image wasn’t copied because it can’t be read right now.").into(),
    }
}

// ------------------------------------------------------------------------------------------------- use

/// 开启 or 不用了 (15's REQ-1518), saved, shown and followed as a change made on the page.
pub(super) fn read_pictures(on: bool) {
    let Some(mut s) = with(|a| a.settings_link.take().unwrap_or_else(|| a.session.settings().clone())) else { return };
    s.shots.read = if on { ReadPictures::On } else { ReadPictures::Off };
    apply_settings(s);
}

/// What the extension is to pin once it is known where that is: the work on the action thread puts it in.
type Found = Arc<OnceLock<(Source, Option<Own>)>>;

thread_local! {
    /// By the ticket of that work, with the window in front at the summon.
    static TO_PIN: RefCell<Vec<(u64, Found, u64)>> = const { RefCell::new(Vec::new()) };
}

/// Does what [`Effect::UseShot`] asks for.
pub(super) fn use_it(ticket: u64, place: Place, item: ShotItem) {
    match (place, item) {
        (Place::File(path), ShotItem::Open) => work(ticket, move |_| opened(path, FileUse::Open)),
        (Place::File(path), ShotItem::OpenLocation) => work(ticket, move |_| opened(path, FileUse::OpenLocation)),
        (Place::File(path), ShotItem::CopyPath) => {
            // The session does not offer it for a path that is no text.
            let Ok(path) = String::from_utf16(&path) else { return action_finished(ticket, Outcome::Failed(Failure::Refused)) };
            let copy = CopyPath::of(path);
            work(ticket, move |run| run_action(&Action::Content(ContentAction::CopyPath(copy)), run, || true));
        }
        (Place::File(path), ShotItem::CopyFile) => work(ticket, move |run| {
            if let Err(why) = is_there(&path) {
                return Outcome::Failed(why);
            }
            // As with the path.
            String::from_utf16(&path).map_or(Outcome::Failed(Failure::Refused), |path| run.copy_file(path))
        }),
        (Place::File(path), ShotItem::CopyPicture) => {
            let whole = shots::whole(&path);
            work(ticket, move |run| {
                let picture = whole.get(run.deadline).and_then(|w| ImageBody::new(w.width, w.height, w.pixels, Alpha::Declared));
                picture.map_or_else(|| unread(&path), |p| run.copy_picture(p))
            });
        }
        (place, ShotItem::Pin) => {
            let window = with(|a| a.hidden_origin).flatten().map_or(0, |w| w.0 as u64);
            let found = Found::default();
            TO_PIN.with(|t| t.borrow_mut().push((ticket, found.clone(), window)));
            let origin = shots::origin(place);
            work(ticket, move |run| {
                let Some((source, own)) = origin.get(run.deadline) else { return Outcome::Failed(Failure::Refused) };
                let (Source::File { path } | Source::Pixels { path }) = &source;
                if let Err(why) = is_there(path) {
                    return Outcome::Failed(why);
                }
                let _ = found.set((source, own));
                Outcome::Done
            });
        }
        (Place::Clip(id), ShotItem::CopyPicture) => work(ticket, move |run| run.take(ItemId(id))),
        // The session offers none of these.
        (Place::Clip(_), ShotItem::Open | ShotItem::CopyFile | ShotItem::OpenLocation | ShotItem::CopyPath) => action_finished(ticket, Outcome::Failed(Failure::Refused)),
    }
}

fn work(ticket: u64, act: impl FnOnce(&ThisRun<'_>) -> Outcome + Send + 'static) {
    keep_summoner(ticket);
    on_action_thread(ticket, act);
}

/// The outcome of the work with this ticket; where something is to be pinned after it, that is asked of the extension, which
/// tells itself what comes of it.
pub(super) fn then_pin(ticket: u64, outcome: Outcome) -> Outcome {
    let next = TO_PIN.with(|t| {
        let mut t = t.borrow_mut();
        t.iter().position(|p| p.0 == ticket).map(|k| t.swap_remove(k))
    });
    let Some((_, found, window)) = next.filter(|_| outcome == Outcome::Done) else { return outcome };
    match found.get() {
        Some((source, own)) if shot::pin(source.clone(), own.as_ref(), window) => outcome,
        _ => Outcome::Failed(Failure::Refused),
    }
}

fn opened(path: Vec<u16>, how: FileUse) -> Outcome {
    match launch(&LaunchRequest::File { path: FilePath(path), how }) {
        LaunchOutcome::Started => Outcome::Done,
        LaunchOutcome::Cancelled => Outcome::Cancelled,
        LaunchOutcome::Failed => Outcome::Failed(Failure::Refused),
        LaunchOutcome::Gone => Outcome::Failed(Failure::Missing),
    }
}

/// Whether there is such a file. One that Windows cannot tell of now may be there, but is of no use.
fn is_there(path: &[u16]) -> Result<(), Failure> {
    use std::os::windows::ffi::OsStringExt;
    match PathBuf::from(std::ffi::OsString::from_wide(path)).metadata() {
        Ok(m) if m.is_file() => Ok(()),
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(Failure::Refused),
        _ => Err(Failure::Missing),
    }
}

fn unread(path: &[u16]) -> Outcome {
    Outcome::Failed(is_there(path).err().unwrap_or(Failure::Refused))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ft_common::lang::{with as speaking, Lang};
    use ft_shots_core::index::Snippet;

    fn hit(name: &str) -> Hit {
        Hit { place: Place::Clip(1), class: Class::Shot, name: name.into(), name_marks: vec![1], at: 0, program: None, length_ms: None, size: None, snippet: None }
    }

    /// 15's REQ-1520.
    #[test]
    fn the_name_and_the_second_line() {
        assert_eq!(name(&hit("a.png")), Marked { text: "a.png".into(), marks: vec![1] });
        let clip = |class, size| name(&Hit { class, size, ..hit("") }).text;
        assert_eq!(clip(Class::Shot, Some((1200, 800))), "截图 1200 × 800");
        assert_eq!(clip(Class::LongShot, Some((10, 20))), "长截图 10 × 20");
        assert_eq!(clip(Class::Picture, None), "图片");
        speaking(Lang::En, || assert_eq!(clip(Class::Picture, Some((3, 4))), "Image 3 × 4"));

        let now = 5 * 60_000;
        let text = |h: Hit| second(&h, now).text;
        assert_eq!(text(hit("a")), "5 分钟前", "what is not known is left out");
        assert_eq!(text(Hit { program: Some("Chrome".into()), ..hit("a") }), "5 分钟前  ·  Chrome");
        assert_eq!(text(Hit { program: Some("Chrome".into()), length_ms: Some(10_400), class: Class::Film, ..hit("a") }), "5 分钟前  ·  Chrome  ·  0:10");
        let found = second(&Hit { program: Some("Chrome".into()), snippet: Some(Snippet { text: "共计发票金额".into(), marks: vec![2, 3] }), ..hit("a") }, now);
        assert_eq!(found.text, "5 分钟前  ·  共计发票金额");
        let marked: String = found.marks.iter().filter_map(|m| found.text.chars().nth(*m as usize)).collect();
        assert_eq!(marked, "发票");
    }

    #[test]
    fn only_a_file_that_is_not_there_is_gone() {
        let wide = |p: &std::path::Path| p.to_str().unwrap().encode_utf16().collect::<Vec<u16>>();
        let here = std::env::current_exe().unwrap();
        assert_eq!(is_there(&wide(&here)), Ok(()));
        // A folder may have taken its place.
        for gone in [here.with_extension("gone"), here.with_extension("gone").join("a.png"), here.parent().unwrap().into()] {
            assert_eq!(is_there(&wide(&gone)), Err(Failure::Missing));
        }
        // Windows does not take this name, so it cannot tell.
        assert_eq!(is_there(&wide(&here.with_file_name("a|b?.png"))), Err(Failure::Refused));
    }

    #[test]
    fn lengths() {
        for (ms, text) in [(0, "0:00"), (9_600, "0:10"), (59_499, "0:59"), (600_000, "10:00"), (3_723_000, "1:02:03")] {
            assert_eq!(length(ms), text);
        }
    }

    /// Whatever fails is told, and no notice is that of something else.
    #[test]
    fn every_failure_of_the_menu_has_its_text() {
        for lang in [Lang::Zh, Lang::En] {
            speaking(lang, || {
                for failure in [Failure::ClipboardBusy, Failure::ClipboardEmptied, Failure::ClipboardLate, Failure::TooLate, Failure::Refused, Failure::Missing] {
                    let [copy, file, pin] = [ShotItem::CopyPicture, ShotItem::CopyFile, ShotItem::Pin].map(|i| failed_text(i, failure));
                    assert!(!copy.is_empty() && !pin.is_empty());
                    assert!(!file.contains("图片") && !file.contains("image") && !file.contains("路径") && !file.contains("path"), "{file}");
                    assert!(!copy.contains("路径") && !copy.contains("path"), "{copy}");
                }
            });
        }
    }
}
