//! The 搜索截图与录屏 page (REQ-454, 15-shots): whether screenshots and recordings are found, whether and in which language
//! the text in images is recognized, which folders are searched besides, and how far the recognition is. What is
//! searched and what becomes of the text is said without a press, also while the search is off.
//!
//! What it shows comes from the app through [`ShotsHooks`], and each edit goes back through them.

use std::cell::RefCell;

use ft_files_core::rules::same;
use ft_launcher_core::settings::{ReadPictures, ShotSearch};
use ft_prefs_core::groups::{is_folder, SHOT_FOLDERS};

use super::kit::{self, Event, Id, Item, Row, Says as _, Set};
use crate::shots::{ShotsNow, State, Why};

pub const ID_ON: Id = 1440;
pub const ID_READ: Id = 1441;
pub const ID_AGAIN: Id = 1442;
pub const ID_LANGUAGE: Id = 1443;
pub const ID_LIST: Id = 1444;
pub const ID_ADD: Id = 1445;
pub const ID_REMOVE: Id = 1446;
const ID_STATE: Id = 1447;
/// The first of the places that are searched, which cannot be changed here.
const ID_PLACE: Id = 1450;

#[derive(Clone, PartialEq, Eq)]
pub enum ShotsEdit {
    On(bool),
    Read(bool),
    /// The tag of a language, `None` for 自动.
    Language(Option<String>),
    Add(String),
    Remove(String),
}

/// Without the path (15's SAFE-1505).
impl std::fmt::Debug for ShotsEdit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ShotsEdit::On(on) => write!(f, "On({on})"),
            ShotsEdit::Read(on) => write!(f, "Read({on})"),
            ShotsEdit::Language(tag) => write!(f, "Language({tag:?})"),
            ShotsEdit::Add(_) => f.write_str("Add"),
            ShotsEdit::Remove(_) => f.write_str("Remove"),
        }
    }
}

impl ShotsEdit {
    /// Whether it is about the list of folders.
    pub fn on_list(&self) -> bool {
        matches!(self, ShotsEdit::Add(_) | ShotsEdit::Remove(_))
    }

    /// Whether it can be made after `now`: while the search is off only that can be changed (REQ-454).
    pub fn fits(&self, now: &ShotSearch) -> bool {
        now.on || matches!(self, ShotsEdit::On(_))
    }
}

#[derive(Clone, Copy)]
pub struct ShotsHooks {
    /// The values the page shows now; `None` if the app state is in use.
    pub current: fn() -> Option<ShotsNow>,
    /// Applies an edit over the choice in force. What it says is why it was not saved.
    pub apply: fn(ShotsEdit) -> Result<(), &'static str>,
    /// 重新识别
    pub read_again: fn(),
    /// The page opened: the installed languages are asked for where they are not known yet, also while nothing is read.
    pub look: fn(),
}

/// The choice after `edit`. `None` when it changes nothing or does not fit.
pub fn edited(now: &ShotSearch, edit: &ShotsEdit) -> Option<ShotSearch> {
    if !edit.fits(now) {
        return None;
    }
    let mut next = now.clone();
    match edit {
        ShotsEdit::On(on) => next.on = *on,
        // Switched off is an answer too: the person is not asked again (15's REQ-1518).
        ShotsEdit::Read(on) => next.read = if *on { ReadPictures::On } else { ReadPictures::Off },
        ShotsEdit::Language(tag) => next.language.clone_from(tag),
        ShotsEdit::Add(path) if has(now, path) => return None,
        ShotsEdit::Add(path) => next.added.push(path.clone()),
        ShotsEdit::Remove(path) => drop(next.added.remove(now.added.iter().position(|p| p == path)?)),
    }
    (next != *now).then_some(next)
}

fn has(now: &ShotSearch, path: &str) -> bool {
    now.added.iter().any(|p| same(p, path))
}

/// A folder picked for the list, as it is kept.
pub fn picked(path: String, now: &ShotSearch) -> Result<String, &'static str> {
    if !is_folder(&path) {
        return Err(text::BAD_FOLDER.s());
    }
    if now.added.len() >= SHOT_FOLDERS && !has(now, &path) {
        return Err(text::TOO_MANY.s());
    }
    Ok(path)
}

pub mod text {
    use ft_common::lang::{count, Text};
    use ft_common::{tr, trf};
    use ft_shots_core::index::Counts;

    use super::Why;

    pub const TITLE: Text = Text::new("搜索截图与录屏", "Screenshot Search");
    pub const ABOUT: Text = Text::new("在输入窗直接打字，就能找到以前的截图和录屏：输入「截图」或「录屏」，后面可以加上时间、当时使用的程序或文件名。", "Type in the launcher to find earlier screenshots and recordings: enter “screenshot” or “recording”, then a date, the app that was in use, or a file name if you like.");
    pub const ON: Text = Text::new("搜索截图与录屏", "Search screenshots and recordings");
    pub const OFF: Text = Text::new("现在不搜索截图与录屏，也不读取任何文件夹，下面的设置不能修改。用 FinalTools 新做的截图和录屏仍会在这台电脑上留下记录，重新开启后找得到。", "Screenshots and recordings aren’t searched now, no folder is read, and the settings below can’t be changed. New screenshots and recordings made with FinalTools are still noted on this PC, so they are found once you turn this on again.");
    pub const PLACES: Text = Text::new("会搜索的位置", "Where it searches");
    pub const READ_TITLE: Text = Text::new("图里的文字", "Text in images");
    pub const READ: Text = Text::new("识别图里的文字", "Recognize text in images");
    pub const READ_NOTE: Text = Text::new("开启后，可以用图里的文字查找截图和图片。不识别录屏。", "When this is on, you can find screenshots and images by the text in them. Recordings aren’t recognized.");
    pub const LOCAL: Text = Text::new("识别在这台电脑上进行，图片不会上传。", "Recognition happens on this PC. Images aren’t uploaded.");
    pub const KEPT: Text = Text::new("认出的文字可能包括图里的密码或聊天内容。它们加密保存在这台电脑上，关闭识别或关闭搜索后删除。", "The recognized text may include passwords or chats shown in your images. It is stored encrypted on this PC and is deleted when you turn off recognition or the search.");
    pub const AGAIN: Text = Text::new("重新识别", "Recognize Again");
    pub const AGAIN_NOTE: Text = Text::new("认出的文字不对时使用：把所有图片重新识别一遍。", "For when the recognized text is wrong: all images are recognized again.");
    pub const LANGUAGE: Text = Text::new("识别语言", "Recognition language");
    pub const AUTO: Text = Text::new("自动", "Automatic");
    pub const LANGUAGE_NOTE: Text = Text::new("「自动」优先用简体中文，其次是繁体中文。改变语言后会重新识别，期间原有的文字照常可以查找。和截图扩展的「文字识别语言」互不影响。", "“Automatic” uses Simplified Chinese first, then Traditional Chinese. After a change, images are recognized again; until then you can search the text there is. The screenshot extension’s “Text recognition language” is separate.");
    pub const LOOKING: Text = Text::new("正在读取已安装的语言…", "Loading installed languages…");
    pub const NO_LANGUAGE: Text = Text::new("没有安装可以识别的语言，图里的文字都认不出来。要识别中文，请打开 Windows 的「设置 › 时间和语言 › 语言和区域」（Windows 10 里叫「语言」），添加中文。", "No language for recognition is installed, so no text in images is recognized. To recognize Chinese, open Windows Settings › Time & language › Language & region (“Language” in Windows 10) and add Chinese.");
    pub const NO_CHINESE: Text = Text::new("没有安装中文，图里的中文认不出来。要识别中文，请打开 Windows 的「设置 › 时间和语言 › 语言和区域」（Windows 10 里叫「语言」），添加中文。", "Chinese isn’t installed, so Chinese text in images isn’t recognized. To recognize it, open Windows Settings › Time & language › Language & region (“Language” in Windows 10) and add Chinese.");
    pub const NOT_CHINESE: Text = Text::new("正在使用的语言认不出图里的中文。", "The language in use doesn’t recognize Chinese text.");
    pub const GONE: Text = Text::new("所选的语言现在没有安装。", "The selected language isn’t installed now.");
    pub const ADDED: Text = Text::new("另外搜索的文件夹", "Folders to search as well");
    pub const ADDED_NOTE: Text = Text::new("这些文件夹和子文件夹里的图片也会搜索。不能确定是截图的，归为图片；不能确定是录屏的影片不显示。", "Images in these folders and their subfolders are searched too. What isn’t known to be a screenshot counts as an image, and videos that aren’t known to be recordings don’t show.");
    pub const SUBFOLDERS: Text = Text::new("除了另外添加的，都不包含子文件夹。", "Subfolders are included only for the folders you add.");
    pub const PROGRESS: Text = Text::new("识别进度", "Progress");
    pub const BAD_FOLDER: Text = Text::new("不能搜索这个文件夹。请选择磁盘或共享位置里的文件夹。", "This folder can’t be searched. Choose a folder on a drive or in a shared location.");
    pub const TOO_MANY: Text = Text::new("最多添加 100 个文件夹。请先移除不需要的。", "You can add up to 100 folders. Remove one you don’t need first.");

    /// Where it searches (15's REQ-1503), each with what it is.
    pub fn places() -> [(&'static str, &'static str); 4] {
        [
            (tr!("用 FinalTools 截的图和录的影片", "Made with FinalTools"), tr!("不论存在哪里都找得到。", "Screenshots and recordings, wherever they are saved.")),
            (tr!("Windows 截图和录屏的文件夹", "The folders of Windows"), tr!("「屏幕截图」文件夹、「视频」里 Windows 截图工具存放录屏的文件夹，以及游戏栏的「Captures」文件夹。", "The Screenshots folder, the folder in Videos where Snipping Tool saves recordings, and the Captures folder of Game Bar.")),
            (tr!("截图扩展的「保存文件夹」和「录屏文件夹」", "“Save to” and “Save recordings to” of the screenshot extension"), tr!("只有名称符合 FinalTools 命名格式的文件。", "Only files named the way FinalTools names them.")),
            (tr!("剪贴板历史里的图片", "Images in the clipboard history"), tr!("在剪贴板历史里删除后就找不到了。", "One you delete there is no longer found.")),
        ]
    }

    pub fn found(c: Counts) -> String {
        trf!(
            zh: ("现在找得到：截图 {} 张，录屏 {} 部，其他图片 {} 张。", c.shots, c.films, c.pictures),
            en: ("Found now: {}, {}, and {}.", count(c.shots, "screenshot", "screenshots"), count(c.films, "recording", "recordings"), count(c.pictures, "other image", "other images"))
        )
    }

    pub fn waits(why: Why) -> &'static str {
        match why {
            Why::Capture => tr!("正在截图", "a screenshot is being taken"),
            Why::Recording => tr!("正在录屏", "the screen is being recorded"),
            Why::FullScreen => tr!("前台是全屏程序", "a full-screen app is in use"),
            Why::EnergySaver => tr!("Windows 开着节电模式", "Windows energy saver is on"),
            Why::Battery => tr!("正在用电池，以前的图等接上电源再识别", "on battery power, earlier images wait until the PC is plugged in"),
            Why::NoLanguage => tr!("没有可以使用的语言", "no language can be used"),
            Why::Stopped => tr!("识别程序无法运行，稍后会再试", "the recognition program can’t run; it is tried again later"),
        }
    }

    pub fn in_use(name: &str) -> String {
        trf!("正在使用：{name}。", "In use: {name}.")
    }
}

/// What the search at the top finds the page by.
pub fn words() -> Vec<&'static str> {
    [text::ON, text::READ, text::LANGUAGE, text::AGAIN, text::ADDED, text::PLACES].map(|t| t.s()).to_vec()
}

#[derive(Default)]
struct Page {
    /// The folder selected in the list.
    selected: Option<String>,
    /// Why the last edit was not made: under the first switch, or under the list.
    said: [String; 2],
}

thread_local! {
    static PAGE: RefCell<Page> = RefCell::new(Page::default());
}

pub fn enter() {
    PAGE.with(|p| *p.borrow_mut() = Page::default());
}

/// What was said is in the language from before: it goes.
pub fn language_changed() {
    PAGE.with(|p| p.borrow_mut().said = Default::default());
}

pub fn say(on_list: bool, text: &str) {
    PAGE.with(|p| {
        let mut p = p.borrow_mut();
        p.said = Default::default();
        p.said[usize::from(on_list)] = text.to_string();
    });
}

/// The edit is made, and this is the choice now. What was added is selected, which brings it into view.
pub fn done(edit: &ShotsEdit, now: &ShotSearch) {
    if let ShotsEdit::Add(path) = edit {
        // It may have been there already, written in another way.
        PAGE.with(|p| p.borrow_mut().selected = now.added.iter().find(|a| same(a, path)).cloned());
    }
}

/// What the person did on the page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ShotsSaid {
    Nothing,
    Edit(ShotsEdit),
    /// 添加文件夹…
    Pick,
    ReadAgain,
}

pub fn said(event: &Event, now: &ShotsNow) -> ShotsSaid {
    let c = &now.choice;
    let edit = match event {
        Event::Click(ID_ON) => ShotsEdit::On(!c.on),
        Event::Select(ID_LIST, row) => {
            PAGE.with(|p| p.borrow_mut().selected = c.added.get(*row).cloned());
            return ShotsSaid::Nothing;
        }
        _ if !c.on => return ShotsSaid::Nothing,
        Event::Click(ID_READ) => ShotsEdit::Read(!reads(c)),
        Event::Click(ID_AGAIN) if reads(c) => return ShotsSaid::ReadAgain,
        Event::Choose(ID_LANGUAGE, i) => match chosen(*i, now) {
            Some(tag) => ShotsEdit::Language(tag),
            None => return ShotsSaid::Nothing,
        },
        Event::Click(ID_ADD) => return ShotsSaid::Pick,
        Event::Click(ID_REMOVE) => match PAGE.with(|p| p.borrow().selected.clone()) {
            Some(path) => ShotsEdit::Remove(path),
            None => return ShotsSaid::Nothing,
        },
        _ => return ShotsSaid::Nothing,
    };
    ShotsSaid::Edit(edit)
}

fn reads(c: &ShotSearch) -> bool {
    c.read == ReadPictures::On
}

/// What option `i` of 识别语言 stands for; nothing for the chosen one that is not installed.
fn chosen(i: usize, now: &ShotsNow) -> Option<Option<String>> {
    match i.checked_sub(1) {
        None => Some(None),
        Some(i) => Some(Some(now.languages.as_ref()?.get(i)?.tag.clone())),
    }
}

/// The options of 识别语言, and the one that is chosen.
fn languages(now: &ShotsNow) -> (Vec<&str>, usize) {
    let list = now.languages.as_deref().unwrap_or_default();
    let mut options = vec![text::AUTO.s()];
    options.extend(list.iter().map(|l| l.name.as_str()));
    let selected = match &now.choice.language {
        None => 0,
        Some(tag) => list.iter().position(|l| l.tag.eq_ignore_ascii_case(tag)).map_or_else(
            || {
                options.push(tag);
                options.len() - 1
            },
            |i| i + 1,
        ),
    };
    (options, selected)
}

fn is_chinese(tag: &str) -> bool {
    tag.split('-').next().is_some_and(|l| l.eq_ignore_ascii_case("zh"))
}

/// What is to be known of the language, the one in use, and what it does not recognize (15's REQ-1526).
fn about_language(now: &ShotsNow) -> (String, String) {
    let Some(list) = &now.languages else { return (text::LOOKING.s().into(), String::new()) };
    let general = text::LANGUAGE_NOTE.s();
    if list.is_empty() {
        return (general.into(), text::NO_LANGUAGE.s().into());
    }
    let is_there = |tag: &str| list.iter().any(|l| l.tag.eq_ignore_ascii_case(tag));
    let in_use = now.language_in_use.as_ref();
    let mut warns = Vec::new();
    if now.choice.language.as_deref().is_some_and(|t| !is_there(t)) {
        warns.push(text::GONE.s());
    }
    if !list.iter().any(|l| is_chinese(&l.tag)) {
        warns.push(text::NO_CHINESE.s());
    } else if in_use.is_some_and(|l| !is_chinese(&l.tag)) {
        warns.push(text::NOT_CHINESE.s());
    }
    (in_use.map_or_else(|| general.into(), |l| format!("{}\n{general}", text::in_use(&l.name))), warns.join("\n"))
}

/// How the recognition is, in a line.
pub fn state(now: &ShotsNow) -> String {
    use ft_common::{tr, trf};
    if !now.choice.on || !reads(&now.choice) {
        return tr!("没有开启识别，图的内容不会被读取。", "Recognition is off. What is in your images isn’t read.").to_string();
    }
    let (read, left) = (now.read, now.left);
    match now.state {
        State::Reading => trf!("正在识别：已识别 {read} 张，还剩 {left} 张。", "Recognizing: {read} done, {left} left."),
        State::Waiting(why) => {
            let why = text::waits(why);
            trf!("等待中（{why}）：已识别 {read} 张，还剩 {left} 张。", "Waiting ({why}): {read} done, {left} left.")
        }
        State::Done => trf!("已完成：已识别 {read} 张。", "Finished: {read} recognized."),
        // Switched on, and not begun yet.
        State::Off => trf!("还没有开始：还剩 {left} 张。", "Not started yet: {left} left."),
    }
}

pub fn items(now: &ShotsNow, out: &mut Vec<Item>) {
    let c = &now.choice;
    PAGE.with(|p| {
        let p = p.borrow();
        let found = if c.on { text::found(now.counts) } else { text::OFF.s().to_string() };
        let search = kit::row(ID_ON, text::ON.s(), Set::Switch(c.on)).detail(&found).warns(&p.said[0]);
        out.push(Item::Group(kit::noted(kit::group("", [search]), text::ABOUT.s())));

        let (options, selected) = languages(now);
        let (about, warns) = about_language(now);
        let reading = [
            kit::row(ID_READ, text::READ.s(), Set::Switch(reads(c))).detail(text::READ_NOTE.s()).enabled(c.on),
            kit::row(ID_STATE, text::PROGRESS.s(), kit::info("")).detail(&state(now)),
            kit::row(ID_LANGUAGE, text::LANGUAGE.s(), Set::Popup(options.into_iter().map(Into::into).collect(), Some(selected))).detail(&about).warns(&warns).enabled(c.on && now.languages.is_some()),
            kit::row(ID_AGAIN, text::AGAIN.s(), kit::act(text::AGAIN.s())).detail(text::AGAIN_NOTE.s()).enabled(c.on && reads(c)),
        ];
        out.push(Item::Group(kit::noted(kit::group(text::READ_TITLE.s(), reading), &format!("{}\n{}", text::LOCAL.s(), text::KEPT.s()))));

        let row = p.selected.as_ref().and_then(|s| c.added.iter().position(|a| a == s));
        let shown = c.added.len().clamp(1, 6) as u8;
        let list = Box::new(kit::list(ID_LIST, c.added.iter().map(Row::plain).collect(), row, shown, super::files::text::EMPTY.s()));
        let buttons = vec![kit::button_if(ID_ADD, super::files::text::ADD.s(), c.on), kit::button_if(ID_REMOVE, super::files::text::REMOVE.s(), c.on && row.is_some())];
        let places = text::places().into_iter().zip(ID_PLACE..).map(|((place, what), id)| kit::row(id, place, kit::info("")).detail(what));
        let added = kit::row(ID_LIST, text::ADDED.s(), Set::List { list, buttons }).detail(text::ADDED_NOTE.s()).warns(&p.said[1]).enabled(c.on);
        out.push(Item::Group(kit::noted(kit::group(text::PLACES.s(), places.chain([added])), text::SUBFOLDERS.s())));
    });
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use ft_shots_core::index::Counts;
    use ft_shots_core::wire::Language;
    use ft_common::lang::{self, Lang};
    use ft_ui::centre::Tone;

    fn language(tag: &str, name: &str) -> Language {
        Language { tag: tag.into(), name: name.into() }
    }

    /// As it is at first, with Chinese and English installed.
    pub fn now() -> ShotsNow {
        ShotsNow {
            choice: ShotSearch::default(),
            counts: Counts { shots: 182, films: 1, pictures: 27 },
            read: 0,
            left: 209,
            state: State::Off,
            languages: Some(vec![language("zh-Hans-CN", "中文(简体，中国)"), language("en-US", "English (United States)")]),
            language_in_use: Some(language("zh-Hans-CN", "中文(简体，中国)")),
        }
    }

    fn reading() -> ShotsNow {
        ShotsNow { choice: ShotSearch { read: ReadPictures::On, ..ShotSearch::default() }, state: State::Reading, read: 41, left: 168, ..now() }
    }

    fn page(now: &ShotsNow) -> Vec<Item> {
        let mut out = Vec::new();
        items(now, &mut out);
        kit::plain(out)
    }

    fn says(items: &[Item], what: &str) -> bool {
        items.iter().any(|i| matches!(i, Item::Text { text, .. } if text.lines().any(|l| l == what)))
    }

    fn warnings(items: &[Item]) -> Vec<&str> {
        let warning = |i| if let &Item::Text { ref text, tone: Tone::Warning } = i { Some(text.as_str()) } else { None };
        items.iter().filter_map(warning).flat_map(str::lines).collect()
    }

    /// Whether each thing that can be changed can be now, by its id.
    fn enabled(items: &[Item]) -> Vec<(Id, bool)> {
        let of = |i: &Item| match i {
            Item::Switch { id, enabled, .. } | Item::Choice { id, enabled, .. } => vec![(*id, *enabled)],
            Item::Buttons(all) => all.iter().map(|b| (b.id, b.enabled)).collect(),
            _ => vec![],
        };
        items.iter().flat_map(of).collect()
    }

    /// REQ-454: what is searched and what becomes of the text is said without a press, whatever is on.
    #[test]
    fn everything_is_explained_whatever_is_on() {
        for lang in [Lang::Zh, Lang::En] {
            lang::with(lang, || {
                let off = ShotsNow { choice: ShotSearch { on: false, ..ShotSearch::default() }, ..now() };
                for n in [now(), reading(), off] {
                    let p = page(&n);
                    let texts = [text::ABOUT, text::READ_NOTE, text::LOCAL, text::KEPT, text::AGAIN_NOTE, text::LANGUAGE_NOTE, text::ADDED_NOTE].map(|t| t.s());
                    for t in texts.into_iter().chain(text::places().into_iter().flat_map(|p| [p.0, p.1])) {
                        assert!(says(&p, t), "{t}");
                    }
                    assert_eq!(warnings(&p), [""; 0]);
                }
            });
        }
        assert!(text::TOO_MANY.both().iter().all(|t| t.contains(&format!(" {SHOT_FOLDERS} "))));
    }

    /// With the search off nothing but that can be changed; what is chosen is still shown.
    #[test]
    fn only_the_search_can_be_switched_while_it_is_off() {
        let mut n = reading();
        n.choice.added = vec![r"D:\素材".into()];
        said(&Event::Select(ID_LIST, 0), &n);
        assert!(enabled(&page(&n)).iter().all(|(_, on)| *on));
        n.choice.on = false;
        let p = page(&n);
        assert_eq!(enabled(&p), [(ID_ON, true), (ID_READ, false), (ID_LANGUAGE, false), (ID_AGAIN, false), (ID_ADD, false), (ID_REMOVE, false)]);
        assert!(says(&p, text::OFF.s()) && !format!("{p:?}").contains("182"));
        assert!(p.iter().any(|i| matches!(i, Item::Switch { id: ID_READ, on: true, .. })) && format!("{p:?}").contains("素材"));
        for event in [Event::Click(ID_READ), Event::Click(ID_AGAIN), Event::Choose(ID_LANGUAGE, 1), Event::Click(ID_ADD), Event::Click(ID_REMOVE)] {
            assert_eq!(said(&event, &n), ShotsSaid::Nothing, "{event:?}");
        }
        // Nor when it was switched off while a folder was picked.
        for edit in [ShotsEdit::Read(false), ShotsEdit::Language(Some("en-US".into())), ShotsEdit::Add(r"C:\a".into()), ShotsEdit::Remove(r"D:\素材".into())] {
            assert_eq!(edited(&n.choice, &edit), None, "{edit:?}");
        }
        assert_eq!(said(&Event::Click(ID_ON), &n), ShotsSaid::Edit(ShotsEdit::On(true)));
        assert!(edited(&n.choice, &ShotsEdit::On(true)).unwrap().on);
        enter();
    }

    #[test]
    fn recognition_is_switched_and_begun_again() {
        let n = now();
        assert_eq!(said(&Event::Click(ID_READ), &n), ShotsSaid::Edit(ShotsEdit::Read(true)));
        assert_eq!(said(&Event::Click(ID_AGAIN), &n), ShotsSaid::Nothing, "there is nothing to read again");
        let on = edited(&n.choice, &ShotsEdit::Read(true)).unwrap();
        assert_eq!(on.read, ReadPictures::On);
        assert_eq!(edited(&on, &ShotsEdit::Read(true)), None);
        assert_eq!(edited(&on, &ShotsEdit::Read(false)).unwrap().read, ReadPictures::Off);
        assert_eq!(edited(&n.choice, &ShotsEdit::Read(false)).unwrap().read, ReadPictures::Off, "不用了");
        assert_eq!(said(&Event::Click(ID_AGAIN), &reading()), ShotsSaid::ReadAgain);
    }

    /// 15's REQ-1531.
    #[test]
    fn says_how_far_the_recognition_is() {
        let at = |s: State| state(&ShotsNow { state: s, ..reading() });
        assert_eq!(at(State::Reading), "正在识别：已识别 41 张，还剩 168 张。");
        assert_eq!(at(State::Waiting(Why::FullScreen)), "等待中（前台是全屏程序）：已识别 41 张，还剩 168 张。");
        assert_eq!(at(State::Done), "已完成：已识别 41 张。");
        assert_eq!(at(State::Off), "还没有开始：还剩 168 张。");
        assert!(state(&now()).starts_with("没有开启识别"));
        assert_eq!(lang::with(Lang::En, || at(State::Waiting(Why::EnergySaver))), "Waiting (Windows energy saver is on): 41 done, 168 left.");
        assert!(says(&page(&now()), "现在找得到：截图 182 张，录屏 1 部，其他图片 27 张。"));
        assert_eq!(lang::with(Lang::En, || text::found(now().counts)), "Found now: 182 screenshots, 1 recording, and 27 other images.");
    }

    /// 15's REQ-1526: the language in use, and that Chinese is not recognized where it is not installed or not in use.
    #[test]
    fn says_which_language_is_used_and_what_it_misses() {
        let choice = |n: &ShotsNow| {
            let find = |i| if let Item::Choice { options, selected, enabled, .. } = i { Some((options.into_iter().map(|o| o.label).collect::<Vec<_>>(), selected.unwrap(), enabled)) } else { None };
            page(n).into_iter().find_map(find).unwrap()
        };
        let mut n = now();
        assert_eq!(choice(&n), (vec!["自动".into(), "中文(简体，中国)".into(), "English (United States)".into()], 0, true));
        assert!(says(&page(&n), "正在使用：中文(简体，中国)。"));
        assert_eq!(said(&Event::Choose(ID_LANGUAGE, 2), &n), ShotsSaid::Edit(ShotsEdit::Language(Some("en-US".into()))));
        assert_eq!((edited(&n.choice, &ShotsEdit::Language(None)), said(&Event::Choose(ID_LANGUAGE, 3), &n)), (None, ShotsSaid::Nothing));

        n.choice = edited(&n.choice, &ShotsEdit::Language(Some("en-us".into()))).unwrap();
        n.language_in_use = Some(language("en-US", "English (United States)"));
        assert_eq!((choice(&n).1, warnings(&page(&n))), (2, vec![text::NOT_CHINESE.s()]));
        assert_eq!(said(&Event::Choose(ID_LANGUAGE, 0), &n), ShotsSaid::Edit(ShotsEdit::Language(None)));

        n.languages = Some(vec![language("en-US", "English (United States)")]);
        assert_eq!(warnings(&page(&n)), [text::NO_CHINESE.s()]);
        // One that was removed from Windows is still the one chosen.
        n.choice.language = Some("ja-JP".into());
        assert_eq!(choice(&n), (vec!["自动".into(), "English (United States)".into(), "ja-JP".into()], 2, true));
        assert_eq!(warnings(&page(&n)), [text::GONE.s(), text::NO_CHINESE.s()]);
        assert_eq!(said(&Event::Choose(ID_LANGUAGE, 2), &n), ShotsSaid::Nothing);

        n.languages = Some(vec![]);
        assert_eq!(warnings(&page(&n)), [text::NO_LANGUAGE.s()]);
        n.languages = None;
        assert!(!choice(&n).2 && says(&page(&n), text::LOOKING.s()) && warnings(&page(&n)).is_empty());
    }

    #[test]
    fn folders_are_added_and_removed() {
        let mut n = now();
        assert_eq!(said(&Event::Click(ID_ADD), &n), ShotsSaid::Pick);
        assert_eq!(said(&Event::Click(ID_REMOVE), &n), ShotsSaid::Nothing);
        let add = ShotsEdit::Add(r"D:\École".into());
        n.choice = edited(&n.choice, &add).unwrap();
        assert_eq!(edited(&n.choice, &ShotsEdit::Add(r"d:\école\".into())), None, "there already");
        // Selected, however it was written.
        done(&ShotsEdit::Add(r"d:\école\".into()), &n.choice);
        assert_eq!(said(&Event::Click(ID_REMOVE), &n), ShotsSaid::Edit(ShotsEdit::Remove(r"D:\École".into())));
        assert_eq!(edited(&n.choice, &ShotsEdit::Remove(r"D:\École".into())).unwrap().added, [""; 0]);
        assert_eq!(edited(&n.choice, &ShotsEdit::Remove("x".into())), None);
        say(true, text::BAD_FOLDER.s());
        assert_eq!(warnings(&page(&n)), [text::BAD_FOLDER.s()]);
        assert!(!format!("{:?} {add:?}", n.choice).contains("cole"), "no path");

        assert!(picked("a".into(), &n.choice).is_err() && picked(r"\\?\Volume{1}\a".into(), &n.choice).is_err());
        assert!(picked(r"D:\".into(), &n.choice).is_ok() && picked(r"\\server\share\a".into(), &n.choice).is_ok());
        n.choice.added = (0..SHOT_FOLDERS).map(|i| format!(r"D:\{i}")).collect();
        assert_eq!(picked(r"D:\a".into(), &n.choice), Err(text::TOO_MANY.s()));
        assert!(picked(r"D:\7".into(), &n.choice).is_ok(), "there already");
        enter();
    }

    /// What the page makes can be saved, and a full list with one more cannot.
    #[test]
    fn what_the_page_makes_is_what_the_file_may_hold() {
        use ft_launcher_core::settings::Settings;
        let saved = |shots: ShotSearch| ft_prefs_core::fields::boundary(&Settings { shots, ..Settings::default() }).is_ok();
        let mut c = ShotSearch::default();
        for edit in [ShotsEdit::Read(true), ShotsEdit::Language(Some("zh-Hans-CN".into())), ShotsEdit::Add(r"D:\".into()), ShotsEdit::On(false)] {
            c = edited(&c, &edit).unwrap();
            assert!(saved(c.clone()), "{edit:?}");
        }
        c.added = (0..=SHOT_FOLDERS).map(|i| format!(r"D:\{i}")).collect();
        assert!(!saved(c));
    }

    /// All of it in both languages.
    #[test]
    fn everything_is_said_in_both_languages() {
        let english = vec![language("en-US", "English (United States)")];
        let waits = [Why::Capture, Why::Recording, Why::FullScreen, Why::EnergySaver, Why::Battery, Why::NoLanguage, Why::Stopped].map(State::Waiting);
        for state in [State::Reading, State::Done, State::Off].into_iter().chain(waits) {
            for languages in [None, Some(vec![]), Some(english.clone())] {
                for (on, read) in [(true, ReadPictures::On), (true, ReadPictures::Unasked), (false, ReadPictures::Off)] {
                    let n = ShotsNow { choice: ShotSearch { on, read, language: Some("ja-JP".into()), ..ShotSearch::default() }, state, languages: languages.clone(), language_in_use: Some(language("en-US", "English (United States)")), ..now() };
                    let texts = |l: Lang| lang::with(l, || format!("{:?}", page(&n)));
                    let (zh, en) = (texts(Lang::Zh), texts(Lang::En));
                    assert!(zh.contains("另外搜索的文件夹") && !zh.contains("插件"));
                    assert!(!en.chars().any(|c| ('\u{3000}'..'\u{9fff}').contains(&c)), "{en}");
                }
            }
        }
    }
}
