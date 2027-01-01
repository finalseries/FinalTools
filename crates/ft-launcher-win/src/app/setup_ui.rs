//! `finaltools.exe --setup-ui <file>`: the installer as a person sees it, in the program's own glass
//! (`ft_ui::setup_window`). Setup unpacks this program into its temporary folder and starts it with the file, one fact
//! per line, a tab between its parts:
//!
//! ```text
//! setup    <path>    the installer the person started
//! data     <folder>  where FinalTools keeps its data
//! app      <folder>  where it is installed, or will be
//! dir      <folder>  /DIR= as Setup was given it
//! version  <x.y.z>
//! asked              an earlier install asked about the plug-ins: what is not there now is not wanted
//! plugins  <ids>     /PLUGINS= as Setup was given it: these are checked at first, and no others
//! nostart            /NOSTART=1 as Setup was given it: FinalTools is not started
//! test               the test variant: FinalTools is not started
//! preparing <handle> Setup's own small window, hidden as this one comes up
//! ```
//!
//! The files themselves are put in place by that same installer, run silently as an update runs it; it tells how far
//! it is in a file of its own ([`Told`]), in the language the person has here. Then a first install asks what of the files
//! is to be searched (14's REQ-1408), with what suits this computer chosen, and the combinations are looked at, which FinalTools, closed by then, no
//! longer holds, and what was chosen is written for its next start ([`super::setup`]).
//!
//! Exit code 0: the person is done here, whatever they chose. Any other: the window could not be shown, and Setup shows
//! its own pages.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::rc::Rc;
use std::sync::mpsc::{channel, Receiver};
use std::time::Duration;

use ft_common::lang::{self, Lang};
use ft_common::summon::Hotkey;
use ft_files_core::tier::Tier;
use ft_files_core::wire::Computer;
use ft_launcher_core::settings::FileRange;
use ft_prefs_core::groups::{Group, Value};
use ft_prefs_core::palette::{Look, Palette, Shade};
use ft_prefs_core::prefs::{Prefs, UiLanguage};
use ft_prefs_core::table::{HotkeyId, Registrar};
use ft_ui::picture::Picture;
use ft_ui::setup_window::{self as ui, Card, Control, Event, Scene, SetupHandle, SetupHost, Tone};
use windows::core::HSTRING;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTOPRIMARY};
use windows::Win32::UI::HiDpi::{GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows::Win32::UI::WindowsAndMessaging::{PostQuitMessage, SetForegroundWindow, SetWindowPos, SetWindowTextW, ShowWindow, ShowWindowAsync, SWP_NOZORDER, SWP_SHOWWINDOW, SW_HIDE};

use super::setup::{self, Choices, Keys};
use super::setup_texts as said;
use crate::base64::{decode, decoded_len};
use crate::centre::files::{self, RANGES};
use crate::centre::general;
use crate::centre::guide::{CHOSEN, PLUGINS};
use crate::snip::{self, Standing};

/// The app icon at the window's 104 units on a screen of 200 %.
const LOGO_TEXT: &[u8] = include_bytes!("../../../../assets/brand/setup-logo-208.png.b64");
static LOGO: [u8; decoded_len(LOGO_TEXT)] = decode(LOGO_TEXT);

/// The app icon so large, which the store shows too.
pub(crate) fn large_logo() -> Option<Picture> {
    Picture::from_encoded(&LOGO)
}

const TICK: Duration = Duration::from_millis(100);
/// Setup's exit code for: the files are in place, the choices of its command line are not. This window writes them.
const NOT_CHOSEN: i32 = 10;
/// Every so many ticks the combinations, Windows' choice and the system's colours are looked at again.
const LOOK_TICKS: u32 = 10;
/// The window could not be shown.
const NO_WINDOW: i32 = 3;
const BAD_REQUEST: i32 = 5;

mod text {
    use ft_common::lang::{Lang, Text};
    use ft_common::trf;

    pub const TITLE: Text = Text::new("安装 FinalTools", "Install FinalTools");
    pub const STEPS: [Text; 4] = [Text::new("欢迎", "Welcome"), Text::new("安装", "Install"), Text::new("快捷键与截图", "Shortcuts & Screenshots"), Text::new("完成", "Done")];
    pub const UPDATE: Text = Text::new("更新", "Update");
    pub const WELCOME: Text = Text::new("欢迎使用 FinalTools", "Welcome to FinalTools");
    pub const WELCOME_TEXT: Text = Text::new("一个快捷键，打开应用、查剪贴板、截图和识别文字。选择要一起安装的扩展：", "Open apps, find what you copied, take screenshots, and recognize text, all with one shortcut. Choose the extensions you want to install:");
    pub const UPDATING: Text = Text::new("更新 FinalTools", "Update FinalTools");
    pub const UPDATING_TEXT: Text = Text::new("设置、笔记、剪贴板历史和扩展都会保留。FinalTools 如果正在运行，会先正常退出，更新后再打开。", "Your settings, notes, clipboard history, and extensions are kept. If FinalTools is open, it quits first and reopens after the update.");
    const LANGUAGE_AFTER: Text = Text::new("装好后的界面语言：", "Interface language after setup: ");
    const CHINESE: Text = Text::new("简体中文", "Simplified Chinese");
    const ENGLISH: Text = Text::same("English");
    const AS_WINDOWS: Text = Text::new("（跟随 Windows 的显示语言）", " (same as Windows)");

    /// Which language FinalTools will have, in Chinese and in English: whoever reads only one of them learns it too.
    pub fn language_after(language: Lang, follows: bool) -> [String; 2] {
        let name = match language {
            Lang::Zh => CHINESE,
            Lang::En => ENGLISH,
        };
        [0, 1].map(|i| format!("{}{}{}", LANGUAGE_AFTER.both()[i], name.both()[i], if follows { AS_WINDOWS.both()[i] } else { "" }))
    }

    pub const PLUGINS_NOTE: Text = Text::new("只为当前用户安装，不需要管理员权限。扩展在 FinalTools 启动后从 GitHub 下载并校验签名。", "Installs for the current user only, with no administrator rights needed. After FinalTools opens, extensions are downloaded from GitHub and their signatures are verified.");
    pub const HERE: Text = Text::new("已安装", "Installed");
    pub const CANCEL: Text = Text::new("取消", "Cancel");
    pub const INSTALL: Text = Text::new("安装", "Install");
    pub const INSTALLING: Text = Text::new("正在安装", "Installing");
    pub const PREPARING: Text = Text::new("正在准备…", "Preparing…");
    pub const COPYING: Text = Text::new("正在写入文件…", "Writing files…");
    pub const FINISHING: Text = Text::new("正在完成…", "Finishing…");
    pub const FAILED: Text = Text::new("安装没有完成", "The installation couldn’t be completed");
    pub const NOT_STARTED: Text = Text::new("安装程序无法启动。", "The installer couldn’t start.");
    pub const RETRY: Text = Text::new("重试", "Try Again");
    pub const CLOSE: Text = Text::new("关闭", "Close");
    pub const KEYS: Text = Text::new("快捷键与默认截图程序", "Shortcuts & Default Screenshot App");
    pub const KEYS_TEXT: Text = Text::new("看看这几项是否可用，状态会自动更新。都可以跳过。", "Check whether these are ready to use. Their status updates automatically, and you can skip any of them.");
    pub const KEYS_NOTE: Text = Text::new("以后可以在「设置 › 快速设置」里再改。", "You can change these later in Settings › Quick Setup.");
    pub const SUMMON: Text = Text::new("呼出快捷键", "Launcher shortcut");
    pub const SUMMON_TEXT: Text = Text::new("打开 FinalTools 的输入窗", "Opens the FinalTools launcher");
    pub const CAPTURE: Text = Text::new("截图快捷键", "Screenshot shortcut");
    pub const CAPTURE_TEXT: Text = Text::new("框选屏幕并截图", "Captures a selected part of the screen");
    pub const NO_KEY: Text = Text::new("不设置", "None");
    pub const FREE: Text = Text::new("已设好，可以使用", "Ready to use");
    pub const TAKEN: Text = Text::new("已被其他程序占用，请换一个", "Another app is using this shortcut. Choose another one");
    pub const SAME: Text = Text::new("与另一个快捷键相同，请换一个", "Both shortcuts are the same. Choose another one");
    pub const OWN: Text = Text::new("FinalTools 的其他功能也在用，请换一个", "Another FinalTools feature is using this shortcut. Choose another one");
    pub const TAKEN_BACK: Text = Text::new("已被其他程序占用，将由 FinalTools 抢回使用", "Another app is using this shortcut. FinalTools will take priority");
    pub const NOT_SET: Text = Text::new("未设置", "Not set");
    pub const TAKE_BACK: Text = Text::new("抢回：让 FinalTools 先收到这个快捷键", "Give FinalTools priority for this shortcut");
    pub const SNIP: Text = Text::new("Windows 默认截图程序", "Default screenshot app in Windows");
    pub const SNIP_TEXT: Text = Text::new("Windows 只允许由你本人更改：在打开的页面里找到 MS-SCREENCLIP，改为 FinalTools。", "Windows requires you to make this change yourself. On the page that opens, find MS-SCREENCLIP and change it to FinalTools.");
    pub const SNIP_OPEN: Text = Text::new("打开 Windows 设置", "Open Windows Settings");
    pub const SNIP_YES: Text = Text::new("已设好：FinalTools", "FinalTools is the default");
    pub const SNIP_NO: Text = Text::new("未设置：现在由其他程序截图", "Another app is the default");
    pub const SNIP_FAILED: Text = Text::new("无法打开 Windows 设置。请手动打开「设置 → 应用 → 默认应用」。", "Windows Settings couldn’t be opened. Go to Settings › Apps › Default apps.");
    pub const NEXT: Text = Text::new("下一步", "Next");
    pub const SKIP: Text = Text::new("跳过", "Skip");
    pub const DONE: Text = Text::new("FinalTools 已安装好", "FinalTools Is Installed");
    pub const DONE_TEXT: Text = Text::new("随时按下这个快捷键，打开 FinalTools：", "To open FinalTools at any time, press this shortcut:");
    pub const DONE_PLUGINS: Text = Text::new("选择的扩展会在启动后自动下载并装好。", "The extensions you chose will be downloaded and installed after FinalTools opens.");
    pub const OPEN: Text = Text::new("打开 FinalTools", "Open FinalTools");
    pub fn not_saved(why: &str) -> String {
        trf!("选择没有保存：{why} 可以重试，或跳过，以后在设置里再改。", "Your choices couldn’t be saved: {why} Try again, or skip this and change them later in Settings.")
    }
    pub fn not_opened(why: &str) -> String {
        trf!("FinalTools 没有打开：{why} 可以重试，或关闭后从开始菜单打开。", "FinalTools couldn’t be opened: {why} Try again, or close this window and open FinalTools from the Start menu.")
    }
    pub fn version(v: &str) -> String {
        trf!("版本 {v}", "Version {v}")
    }
    pub fn stopped(code: Option<i32>, log: &std::path::Path) -> String {
        let code = code.map(|c| trf!("（代码 {c}）", " (code {c})")).unwrap_or_default();
        trf!("安装程序中途停止{code}。详细记录：{}", "The installer stopped before it finished{code}. Details: {}", log.display())
    }
}

/// What Setup said when it started this window.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Request {
    setup: PathBuf,
    data: PathBuf,
    app: PathBuf,
    dir: Option<String>,
    version: String,
    asked: bool,
    plugins: Option<Vec<String>>,
    no_start: bool,
    test: bool,
    preparing: Option<isize>,
}

impl Request {
    fn parse(text: &str) -> Option<Request> {
        let mut r = Request::default();
        for line in text.trim_start_matches('\u{feff}').lines() {
            match line.split_once('\t').unwrap_or((line, "")) {
                ("setup", v) => r.setup = v.into(),
                ("data", v) => r.data = v.into(),
                ("app", v) => r.app = v.into(),
                ("dir", v) => r.dir = (!v.is_empty()).then(|| v.to_string()),
                ("version", v) => r.version = v.into(),
                ("asked", _) => r.asked = true,
                ("plugins", v) => r.plugins = Some(v.split(',').map(|id| id.trim().to_ascii_lowercase()).collect()),
                ("nostart", _) => r.no_start = true,
                ("test", _) => r.test = true,
                ("preparing", v) => r.preparing = v.parse().ok(),
                _ => {}
            }
        }
        [&r.setup, &r.data, &r.app].iter().all(|p| p.is_absolute()).then_some(r)
    }
}

/// What the silent installer has said so far, a line each: `percent <n>`, `closed` (a running FinalTools was closed),
/// `app <folder>` (the files are in place there), `failed <text>`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Told {
    percent: Option<u32>,
    closed: bool,
    app: Option<PathBuf>,
    failed: Option<String>,
}

impl Told {
    fn parse(text: &str) -> Told {
        let mut told = Told::default();
        // A line still being written has no end yet.
        for line in text.split_inclusive('\n').filter(|l| l.ends_with('\n')).map(|l| l.trim_end_matches(['\r', '\n'])) {
            match line.split_once('\t').unwrap_or((line, "")) {
                ("percent", n) => told.percent = n.parse().ok().or(told.percent),
                ("closed", _) => told.closed = true,
                ("app", v) => told.app = Some(v.into()),
                ("failed", v) => told.failed = Some(v.into()),
                _ => {}
            }
        }
        told
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Plugin {
    here: bool,
    on: bool,
}

/// One combination: what can be chosen, the one in force first, and whether the chosen one is free now.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Row {
    options: Vec<Option<Hotkey>>,
    chosen: usize,
    /// The combination the person chose; `None` while they leave the row to what is in force. The two can be the same
    /// for a time, as what is in force changes.
    wanted: Option<Hotkey>,
    free: bool,
}

impl Row {
    /// The one in force and the others to choose from, each once; `wanted` is chosen.
    fn new(own: Option<Hotkey>, more: impl IntoIterator<Item = Hotkey>, wanted: Option<Hotkey>) -> Row {
        let mut options = vec![own];
        for hk in more.into_iter().map(Some) {
            if !options.contains(&hk) {
                options.push(hk);
            }
        }
        let chosen = wanted.and_then(|hk| options.iter().position(|o| *o == Some(hk))).unwrap_or(0);
        Row { options, chosen, wanted, free: true }
    }

    fn choose(&mut self, option: usize) {
        if option < self.options.len() {
            self.chosen = option;
            self.wanted = self.changed();
        }
    }

    fn now(&self) -> Option<Hotkey> {
        self.options.get(self.chosen).copied().flatten()
    }

    /// The combination to change to, when one other than that in force is chosen.
    fn changed(&self) -> Option<Hotkey> {
        self.now().filter(|_| self.chosen > 0)
    }

    fn names(&self) -> Vec<String> {
        self.options.iter().map(|hk| hk.map_or_else(|| text::NO_KEY.to_string(), crate::hotkeys::text)).collect()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Step {
    Welcome,
    Installing,
    Failed(String),
    Files,
    Keys,
    Done,
}

/// What the window is to do besides drawing itself, by its host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Do {
    Nothing,
    /// The window goes over to the language chosen now.
    Speak(Lang),
    Install,
    /// The combinations or Windows' choice are to be looked at now.
    Look,
    OpenSettings,
    /// What was chosen is written, and the last step comes.
    Save,
    /// The same, and the window goes as with `End`.
    SaveAndEnd(bool),
    /// The window goes; FinalTools is started first when `true`.
    End(bool),
}

/// The languages, by their own names as on the settings' page.
const LANGUAGES: [(Lang, &str); 2] = [(Lang::Zh, general::text::CHINESE), (Lang::En, general::text::ENGLISH)];

/// 搜索文件, asked at a first install.
struct AskFiles {
    range: FileRange,
    /// The one the person chose; the recommended one while they leave it.
    tier: Option<Tier>,
    /// 文件预览 (14's REQ-1443), as the person has it while something is searched.
    preview: bool,
    /// Nothing until it was looked at, which takes a moment.
    computer: Option<Computer>,
    /// The person went on from there. Whoever closes the window instead has chosen nothing, and FinalTools asks.
    taken: bool,
}

impl AskFiles {
    fn tier(&self) -> Tier {
        self.tier.unwrap_or_else(|| self.computer.as_ref().map_or_else(|| files::unknown().recommended(), Computer::recommended))
    }

    fn preview(&self) -> bool {
        self.preview && self.range != FileRange::Off
    }

    fn cards(&self) -> Vec<Card> {
        let nothing = files::unknown();
        let computer = self.computer.as_ref().unwrap_or(&nothing);
        let range = Card {
            title: files::text::RANGE.s().into(),
            text: said::range_note(self.range).into(),
            options: RANGES.map(said::range).to_vec(),
            chosen: RANGES.iter().position(|r| *r == self.range).unwrap_or(0),
            ..Card::default()
        };
        let preview = Card {
            title: said::PREVIEW.s().into(),
            text: said::PREVIEW_TEXT.s().into(),
            control: Control::Switch { on: self.preview(), can: self.range != FileRange::Off },
            ..Card::default()
        };
        if self.range == FileRange::Off {
            return vec![range, preview];
        }
        let best = self.computer.as_ref().map(Computer::recommended);
        let tier = Card {
            title: files::text::TIER.s().into(),
            text: said::tier_note(self.tier(), self.range, computer),
            options: Tier::ALL.map(|t| said::tier(t, best == Some(t))).to_vec(),
            chosen: Tier::ALL.iter().position(|t| *t == self.tier()).unwrap_or(0),
            ..Card::default()
        };
        vec![range, tier, preview]
    }

    fn note(&self) -> String {
        match &self.computer {
            _ if self.range == FileRange::Off => said::LATER.s().into(),
            None => files::text::LOOKING.s().into(),
            Some(c) => said::why(c),
        }
    }
}

struct State {
    request: Request,
    /// The language in use, and the one the window came up in.
    language: Lang,
    language_was: Lang,
    /// Left alone, the language is the one of Windows.
    follows: bool,
    updating: bool,
    step: Step,
    plugins: [Plugin; PLUGINS.len()],
    told: Told,
    /// `None` where it is not asked.
    files: Option<AskFiles>,
    keys: Keys,
    summon: Row,
    capture: Row,
    take_back: bool,
    standing: Standing,
    settings_failed: bool,
    /// Why what was chosen could not be written.
    not_saved: Option<String>,
    /// Why FinalTools could not be started at the end.
    not_opened: Option<String>,
}

const fn combination(ctrl: bool, alt: bool, shift: bool, virtual_key: u16) -> Hotkey {
    Hotkey { ctrl, alt, shift, win: false, virtual_key }
}

const SPACE: u16 = 0x20;
const SUMMONS: [Hotkey; 4] = [combination(false, true, false, SPACE), combination(true, true, false, SPACE), combination(false, true, true, SPACE), combination(true, false, true, SPACE)];
const CAPTURES: [Hotkey; 4] = [snip::KEY, combination(false, true, true, b'A' as u16), combination(true, true, false, b'S' as u16), combination(true, false, true, b'1' as u16)];

/// The keys of a combination's name; the key `+` is one too.
fn caps(name: &str) -> Vec<String> {
    let (front, plus) = name.strip_suffix("++").map_or((name, false), |front| (front, true));
    front.split('+').map(str::to_string).chain(plus.then(|| "+".to_string())).collect()
}

impl State {
    /// `set`: the language as FinalTools will have it, left alone.
    fn new(request: Request, set: UiLanguage) -> State {
        let language = set.lang(crate::language::system());
        let waits = setup::plugins(&request.data);
        // A broken one can be chosen, and is installed anew.
        let whole = super::plugins::whole(&request.data);
        let plugins = std::array::from_fn(|i| {
            let id = PLUGINS[i].0;
            let here = whole.iter().any(|w| w == id);
            // The first ones are offered checked, once: what the person left out or removed since is not offered so again.
            let on = match &request.plugins {
                Some(given) => given.iter().any(|g| g == id),
                None => waits.iter().any(|w| w == id) || (i < CHOSEN && !request.asked),
            };
            Plugin { here, on: here || on }
        });
        let updating = request.app.join("finaltools.exe").is_file();
        // Whoever updates is asked by FinalTools itself (14's REQ-1409).
        let asks = !updating && setup::asks_files(&request.data);
        State {
            updating,
            files: asks.then_some(AskFiles { range: FileRange::All, tier: None, preview: true, computer: None, taken: false }),
            request,
            language,
            language_was: language,
            follows: set == UiLanguage::System,
            step: Step::Welcome,
            plugins,
            told: Told::default(),
            keys: Keys::default(),
            summon: Row::default(),
            capture: Row::default(),
            take_back: false,
            standing: Standing::default(),
            settings_failed: false,
            not_saved: None,
            not_opened: None,
        }
    }

    /// Whether the window goes, after FinalTools was started or was not. A failure is said on the last step; where
    /// nothing was installed there is none to come to, and that has been said.
    fn started(&mut self, result: Result<(), String>) -> bool {
        self.not_opened = result.err();
        if self.not_opened.is_some() && !matches!(self.step, Step::Failed(_)) {
            self.step = Step::Done;
            return false;
        }
        true
    }

    /// Nothing of FinalTools was here before.
    fn first(&self) -> bool {
        !self.updating && !self.request.asked
    }

    fn wanted(&self) -> Vec<String> {
        PLUGINS.iter().zip(self.plugins).filter(|(_, p)| p.on && !p.here).map(|((id, ..), _)| id.to_string()).collect()
    }

    /// The summon and the capture have one combination: only one of them would get it.
    fn clash(&self) -> bool {
        self.summon.now().is_some() && self.summon.now() == self.capture.now()
    }

    /// What is written. Of two that are the same neither is: what is in force stays.
    fn choices(&self) -> Choices {
        let changed = |row: &Row| row.changed().filter(|_| !self.clash());
        // Whoever left the language alone, or came back to it, changes no setting.
        let language = if self.language == self.language_was { self.keys.waits.language } else { Some(UiLanguage::always(self.language)) };
        let asked = self.files.as_ref().filter(|f| f.taken);
        let files = asked.map(|f| (f.range, f.tier())).or(self.keys.waits.files);
        let (preview, no_preview) = asked.map_or((self.keys.waits.has_preview(), self.keys.waits.no_preview), |f| (f.preview(), !f.preview()));
        let plugins = self.wanted().into_iter().chain(preview.then(|| setup::PREVIEW.to_string())).collect();
        Choices { language, summon: changed(&self.summon), capture: changed(&self.capture), take_back: self.take_back, files, pins: self.keys.waits.pins || self.first(), plugins, no_preview, starts: 0 }
    }

    /// The two rows as they stand: `wanted` chosen, and nothing offered that something else of FinalTools has.
    fn offer(&mut self, summon: Option<Hotkey>, capture: Option<Hotkey>) {
        let k = &self.keys;
        let own = if self.standing.chosen { k.capture_default } else { k.capture };
        let more = |list: &[Hotkey], waits: Option<Hotkey>| list.iter().copied().chain(waits).filter(|hk| !k.others.contains(hk)).collect::<Vec<_>>();
        self.summon = Row { free: self.summon.free, ..Row::new(k.summon, more(&SUMMONS, k.waits.summon), summon) };
        self.capture = Row { free: self.capture.free, ..Row::new(own, more(&CAPTURES, k.waits.capture), capture) };
    }

    /// As nothing was chosen here: what an earlier install left to be taken over is still to come.
    fn start_over(&mut self) {
        self.take_back = self.keys.waits.take_back;
        self.offer(self.keys.waits.summon, self.keys.waits.capture);
    }

    /// What was chosen was written, or why not.
    fn saved(&mut self, result: Result<(), String>) {
        match result {
            Ok(()) => (self.step, self.not_saved) = (Step::Done, None),
            // It is said there.
            Err(why) => (self.step, self.not_saved) = (Step::Keys, Some(why)),
        }
    }

    /// The silent installer ended.
    fn ended(&mut self, code: Option<i32>, log: &Path, keys: impl FnOnce(&Path) -> Keys) {
        if !matches!(code, Some(0 | NOT_CHOSEN)) || self.told.app.is_none() {
            let why = self.told.failed.take().unwrap_or_else(|| text::stopped(code, log));
            self.step = Step::Failed(why);
            return;
        }
        self.keys = keys(&self.request.data);
        self.start_over();
        let there = self.told.app.as_ref().is_some_and(|app| app.join(crate::files::PROGRAM).is_file());
        self.files = self.files.take().filter(|_| there);
        self.step = if self.files.is_some() { Step::Files } else { Step::Keys };
    }

    fn look(&mut self, standing: Standing, free: impl Fn(Hotkey) -> bool) {
        self.standing = standing;
        // The capture's own combination follows Windows' choice while the person set none.
        self.offer(self.summon.wanted, self.capture.wanted);
        for row in [&mut self.summon, &mut self.capture] {
            row.free = row.now().is_none_or(&free);
        }
    }

    fn event(&mut self, event: Event) -> Do {
        match (self.step.clone(), event) {
            (Step::Welcome, Event::Control(i)) => {
                if let Some(p) = self.plugins.get_mut(i).filter(|p| !p.here) {
                    p.on = !p.on;
                }
                Do::Nothing
            }
            (Step::Welcome, Event::Language(i)) => match LANGUAGES.get(i) {
                Some(&(to, _)) if to != self.language => {
                    self.language = to;
                    Do::Speak(to)
                }
                _ => Do::Nothing,
            },
            (Step::Welcome, Event::Button(1)) | (Step::Failed(_), Event::Button(1)) => {
                self.step = Step::Installing;
                // Kept over a second try: FinalTools was closed by the first.
                self.told = Told { closed: self.told.closed, ..Told::default() };
                Do::Install
            }
            (Step::Welcome, Event::Button(_) | Event::Close) => Do::End(false),
            (Step::Installing, _) => Do::Nothing,
            (Step::Failed(_), Event::Button(_) | Event::Close) => Do::End(self.told.closed),
            (Step::Files, Event::Choose(card, option)) => {
                if let Some(f) = &mut self.files {
                    match card {
                        0 => f.range = RANGES.get(option).copied().unwrap_or(f.range),
                        _ => f.tier = Tier::ALL.get(option).copied().or(f.tier),
                    }
                }
                Do::Nothing
            }
            (Step::Files, Event::Control(_)) => {
                self.files.iter_mut().filter(|f| f.range != FileRange::Off).for_each(|f| f.preview = !f.preview);
                Do::Nothing
            }
            (Step::Files, Event::Button(_)) => {
                // What was shown is what was agreed to, whatever a slow drive answers later.
                self.files.iter_mut().for_each(|f| (f.tier, f.taken) = (Some(f.tier()), true));
                self.step = Step::Keys;
                Do::Look
            }
            (Step::Files, Event::Close) => Do::SaveAndEnd(self.told.closed),
            (Step::Keys, Event::Choose(card, option)) => {
                if card == 0 { &mut self.summon } else { &mut self.capture }.choose(option);
                Do::Look
            }
            (Step::Keys, Event::Extra(0)) => {
                self.take_back = !self.take_back;
                Do::Look
            }
            (Step::Keys, Event::Control(2)) => Do::OpenSettings,
            (Step::Keys, Event::Button(0)) if self.not_saved.take().is_some() => {
                self.start_over();
                self.files.iter_mut().for_each(|f| f.taken = false);
                // Only what an earlier write left is still to come.
                for (p, (id, ..)) in self.plugins.iter_mut().zip(PLUGINS) {
                    p.on = p.here || self.keys.waits.plugins.iter().any(|w| w == id);
                }
                self.step = Step::Done;
                Do::Nothing
            }
            // Closed, the window does as 下一步 does, once: what cannot be written is said before it goes.
            (Step::Keys, Event::Button(_)) => Do::Save,
            (Step::Keys, Event::Close) if self.not_saved.is_none() => Do::SaveAndEnd(self.told.closed),
            (Step::Done, Event::Button(1)) => Do::End(true),
            (Step::Done, Event::Button(_) | Event::Close) if self.not_opened.is_some() => Do::End(false),
            // A FinalTools that ran before the update runs after it.
            (Step::Keys | Step::Done, Event::Button(_) | Event::Close) => Do::End(self.told.closed),
            _ => Do::Nothing,
        }
    }

    fn status(&self, row: &Row, taken_back: bool) -> (Tone, String) {
        let (tone, said) = match (row.now(), row.free) {
            (Some(_), _) if self.clash() => (Tone::Bad, text::SAME),
            (Some(hk), _) if self.keys.others.contains(&hk) => (Tone::Bad, text::OWN),
            (Some(hk), false) if snip::frees(hk, self.standing) => (Tone::Bad, snip::KEY_HELD),
            (None, _) => (Tone::Open, text::NOT_SET),
            (_, true) => (Tone::Good, text::FREE),
            (_, false) if taken_back => (Tone::Good, text::TAKEN_BACK),
            _ => (Tone::Bad, text::TAKEN),
        };
        (tone, said.to_string())
    }

    fn scene(&self) -> Scene {
        let mut steps = text::STEPS.map(String::from).to_vec();
        if self.updating {
            steps[1] = text::UPDATE.to_string();
        }
        let more = usize::from(self.files.is_some());
        if self.files.is_some() {
            steps.insert(2, files::text::TITLE.to_string());
        }
        let base = Scene { version: text::version(&self.request.version), steps, closes: self.step != Step::Installing, ..Scene::default() };
        let words = |list: &[&str]| list.iter().map(|w| w.to_string()).collect::<Vec<_>>();
        match &self.step {
            Step::Welcome => {
                let cards = PLUGINS.iter().zip(self.plugins).map(|((_, name, what), p)| Card {
                    title: name.to_string(),
                    text: if p.here { format!("{} · {what}", text::HERE) } else { what.to_string() },
                    control: Control::Switch { on: p.on, can: !p.here },
                    ..Card::default()
                });
                let (heading, says, go) = if self.updating { (text::UPDATING, text::UPDATING_TEXT, text::UPDATE) } else { (text::WELCOME, text::WELCOME_TEXT, text::INSTALL) };
                Scene {
                    heading: heading.into(),
                    languages: words(&LANGUAGES.map(|(_, name)| name)),
                    language_after: text::language_after(self.language, self.follows && self.language == self.language_was).to_vec(),
                    language: LANGUAGES.iter().position(|(l, _)| *l == self.language).unwrap_or(0),
                    text: says.into(),
                    cards: cards.collect(),
                    note: text::PLUGINS_NOTE.into(),
                    buttons: words(&[text::CANCEL.s(), go.s()]),
                    ..base
                }
            }
            Step::Installing => {
                let percent = self.told.percent.unwrap_or(0);
                let says = match self.told.percent {
                    None => text::PREPARING,
                    Some(p) if p < 100 => text::COPYING,
                    Some(_) => text::FINISHING,
                };
                Scene { at: 1, heading: if self.updating { text::UPDATING } else { text::INSTALLING }.into(), progress: Some((percent, says.into())), ..base }
            }
            Step::Failed(why) => Scene { at: 1, heading: text::FAILED.into(), text: why.clone(), buttons: words(&[text::CLOSE.s(), text::RETRY.s()]), ..base },
            Step::Files => {
                let Some(f) = &self.files else { return base };
                Scene { at: 2, heading: files::text::TITLE.into(), text: said::ABOUT.into(), cards: f.cards(), note: f.note(), buttons: words(&[text::NEXT.s()]), ..base }
            }
            Step::Keys => {
                let taking = self.take_back || self.keys.take_back;
                // Offered while it helps, and for as long as it is on.
                let offered = !self.keys.take_back && (self.take_back || (self.summon.now().is_some() && !self.summon.free));
                let row = |title: &str, says: &str, row: &Row, back: bool| Card {
                    title: title.into(),
                    text: says.into(),
                    options: row.names(),
                    chosen: row.chosen,
                    status: Some(self.status(row, back)),
                    ..Card::default()
                };
                let snip = Card {
                    title: text::SNIP.s().into(),
                    text: if self.settings_failed { text::SNIP_FAILED.s() } else { text::SNIP_TEXT.s() }.into(),
                    control: Control::Button(text::SNIP_OPEN.s().into()),
                    status: Some(if self.standing.chosen { (Tone::Good, text::SNIP_YES.s().into()) } else { (Tone::Open, text::SNIP_NO.s().into()) }),
                    ..Card::default()
                };
                let summon = Card { extra: offered.then(|| (text::TAKE_BACK.s().to_string(), self.take_back)), ..row(text::SUMMON.s(), text::SUMMON_TEXT.s(), &self.summon, taking) };
                let cards = vec![summon, row(text::CAPTURE.s(), text::CAPTURE_TEXT.s(), &self.capture, false), snip];
                let (note, buttons) = match &self.not_saved {
                    None => (text::KEYS_NOTE.s().into(), words(&[text::NEXT.s()])),
                    Some(why) => (text::not_saved(why), words(&[text::SKIP.s(), text::RETRY.s()])),
                };
                Scene { at: 2 + more, heading: text::KEYS.into(), text: text::KEYS_TEXT.into(), cards, note, buttons, ..base }
            }
            Step::Done => {
                // The one FinalTools will have: of two that are the same nothing was written.
                let summon = if self.clash() { self.keys.summon } else { self.summon.now() };
                let keys = summon.map(|hk| caps(&crate::hotkeys::text(hk))).unwrap_or_default();
                let plugins = if self.choices().plugins.is_empty() { "" } else { text::DONE_PLUGINS.s() };
                let (note, open) = match &self.not_opened {
                    None => (ft_common::lang::sentences([plugins, text::KEYS_NOTE.s()]), text::OPEN),
                    Some(why) => (text::not_opened(why), text::RETRY),
                };
                let buttons = if self.request.no_start { words(&[text::CLOSE.s()]) } else { words(&[text::CLOSE.s(), open.s()]) };
                Scene { at: 3 + more, heading: text::DONE.into(), text: text::DONE_TEXT.into(), keys, note, buttons, ..base }
            }
        }
    }
}

/// Whether no program holds the combination now: it is taken for a moment and given back.
fn is_free(hk: Hotkey) -> bool {
    let (mut system, Some(id)) = (crate::hotkeys::System { hwnd: HWND::default() }, HotkeyId::from_message(1)) else { return true };
    let free = system.register(id, hk).is_ok();
    if free {
        let _ = system.unregister(id);
    }
    free
}

struct Host {
    state: RefCell<State>,
    child: RefCell<Option<Child>>,
    /// Where what the computer has comes from, while that is awaited.
    looking: RefCell<Option<Receiver<Computer>>>,
    window: RefCell<Option<SetupHandle>>,
    /// Beside this program's own copy, in Setup's temporary folder.
    told: PathBuf,
    log: PathBuf,
    palette: Cell<Option<Palette>>,
    over: Cell<bool>,
}

impl SetupHost for Host {
    fn scene(&self) -> Scene {
        self.state.borrow().scene()
    }

    fn event(&self, event: Event) {
        let then = self.state.borrow_mut().event(event);
        match then {
            Do::Nothing => {}
            Do::Speak(language) => {
                lang::set(language);
                if let Some(window) = &*self.window.borrow() {
                    // SAFETY: this process's own window, on its thread.
                    let _ = unsafe { SetWindowTextW(HWND(window.hwnd() as *mut _), &HSTRING::from(text::TITLE.s())) };
                }
            }
            Do::Install => self.install(),
            Do::Look => self.look(),
            Do::OpenSettings => {
                let registered = self.state.borrow().standing.registered;
                let opened = snip::open_settings(registered);
                self.state.borrow_mut().settings_failed = !opened;
            }
            Do::Save => self.save(),
            Do::SaveAndEnd(start) => {
                self.save();
                if self.state.borrow().not_saved.is_none() {
                    self.end(start);
                }
            }
            Do::End(start) => self.end(start),
        }
    }

    fn logo(&self) -> Option<Picture> {
        large_logo()
    }
}

impl Host {
    /// Starts the installer once more, silently: the person's answers are its parameters.
    fn install(&self) {
        let _ = std::fs::remove_file(&self.told);
        let mut state = self.state.borrow_mut();
        let mut setup = Command::new(&state.request.setup);
        setup.args(["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/NOSTART=1"]);
        // By its name in the script's [Languages].
        setup.arg(format!("/LANG={}", match state.language { Lang::Zh => "zh_cn", Lang::En => "en" }));
        setup.arg(format!("/PLUGINS={}", state.wanted().join(",")));
        setup.arg(format!("/TOLD={}", self.told.display())).arg(format!("/LOG={}", self.log.display()));
        if let Some(dir) = &state.request.dir {
            setup.arg(format!("/DIR={dir}"));
        }
        match setup.spawn() {
            Ok(child) => *self.child.borrow_mut() = Some(child),
            Err(e) => state.step = Step::Failed(ft_common::lang::sentences([text::NOT_STARTED.s(), &e.to_string()])),
        }
    }

    /// How far the silent installer is.
    fn watch(&self) {
        let ended = {
            let mut child = self.child.borrow_mut();
            let Some(running) = child.as_mut() else { return };
            match running.try_wait() {
                Ok(None) => None,
                Ok(Some(status)) => Some(status.code()),
                Err(_) => Some(None),
            }
        };
        let mut state = self.state.borrow_mut();
        // Read after the question, so that nothing said before the end is missed.
        if let Ok(bytes) = std::fs::read(&self.told) {
            let told = Told::parse(&String::from_utf8_lossy(&bytes));
            state.told = Told { closed: told.closed || state.told.closed, ..told };
        }
        if let Some(code) = ended {
            *self.child.borrow_mut() = None;
            state.ended(code, &self.log, setup::keys);
            let app = state.told.app.clone().filter(|_| state.step == Step::Files);
            drop(state);
            if let Some(app) = app {
                self.look_at_computer(app);
            }
            self.look();
        }
    }

    /// On a thread of its own: a drive that sleeps holds nothing up.
    fn look_at_computer(&self, app: PathBuf) {
        let (told, looking) = channel();
        let instead = told.clone();
        let looks = std::thread::Builder::new().name("files-look".into()).spawn(move || told.send(setup::look(&app)));
        if looks.is_err() {
            let _ = instead.send(files::unknown());
        }
        *self.looking.borrow_mut() = Some(looking);
    }

    fn hear_of_computer(&self) {
        let Some(computer) = self.looking.borrow().as_ref().and_then(|l| l.try_recv().ok()) else { return };
        *self.looking.borrow_mut() = None;
        self.state.borrow_mut().files.iter_mut().for_each(|f| f.computer = Some(computer.clone()));
    }

    fn look(&self) {
        let (data, last) = {
            let state = self.state.borrow();
            if state.step != Step::Keys {
                return;
            }
            (state.request.data.clone(), state.standing)
        };
        let standing = snip::standing(&data, last);
        self.state.borrow_mut().look(standing, is_free);
    }

    fn save(&self) {
        let mut state = self.state.borrow_mut();
        let result = setup::save(&state.request.data, &state.choices()).map_err(|e| e.to_string());
        state.saved(result);
    }

    fn end(&self, start: bool) {
        let result = if start { self.start() } else { Ok(()) };
        if self.state.borrow_mut().started(result) {
            self.over.set(true);
        }
    }

    fn start(&self) -> Result<(), String> {
        let state = self.state.borrow();
        let app = state.told.app.as_ref().unwrap_or(&state.request.app);
        if state.request.test || state.request.no_start {
            return Ok(());
        }
        // Its own folder, not Setup's temporary one, which goes.
        Command::new(app.join("finaltools.exe")).current_dir(app).spawn().map(drop).map_err(|e| e.to_string())
    }

    /// The person's theme and accent on the system's colours, as FinalTools' own windows have them.
    fn colours(&self, cx: &mut ft_ui::gpui::App) {
        let prefs = match setup::group(&self.state.borrow().request.data, Group::Preferences) {
            Value::Preferences(p) => p,
            _ => Prefs::default(),
        };
        let palette = crate::theme::current(prefs.theme, prefs.accent, crate::theme::system());
        if self.palette.replace(Some(palette)) != Some(palette) {
            ft_ui::theme::set(cx, palette);
            self.frame();
        }
    }

    fn hide(&self) {
        if let Some(window) = &*self.window.borrow() {
            // SAFETY: this process's own window, on its thread.
            let _ = unsafe { ShowWindow(HWND(window.hwnd() as *mut _), SW_HIDE) };
        }
    }

    /// What the system draws of the window: round corners, and the frame's shade.
    fn frame(&self) {
        let window = self.window.borrow();
        let (Some(window), Some(palette)) = (window.as_ref(), self.palette.get()) else { return };
        let (round, dark) = (DWMWCP_ROUND, i32::from(palette.look == Look::Shaded(Shade::Dark)));
        // SAFETY: documented attributes of this process's own window, from local values of their size.
        let rounded = unsafe {
            let hwnd = HWND(window.hwnd() as *mut _);
            let _ = DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, std::ptr::from_ref(&dark).cast(), 4);
            DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, std::ptr::from_ref(&round).cast(), 4)
        };
        window.set_rounded(rounded.is_ok());
    }
}

/// Shows the window in the middle of its screen at its own size: shown as GPUI made it, it would come up at the size
/// the system picks. On a screen too small for it, it is as large as fits and its cards scroll.
fn place(hwnd: HWND) {
    let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    // SAFETY: queries into a local of the size given, and placing this process's own window, on its thread.
    unsafe {
        let _ = GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTOPRIMARY), &mut info);
        let scale = GetDpiForWindow(hwnd).max(96) as f32 / 96.0;
        let (left, top, right, bottom) = (info.rcWork.left, info.rcWork.top, info.rcWork.right, info.rcWork.bottom);
        let fit = |want: f32, room: i32| ((want * scale).round() as i32).min(room.max(1));
        let (w, h) = (fit(ui::SIZE.0, right - left), fit(ui::SIZE.1, bottom - top));
        let _ = SetWindowPos(hwnd, None, left + (right - left - w) / 2, top + (bottom - top - h) / 2, w, h, SWP_NOZORDER | SWP_SHOWWINDOW);
    }
}

/// Shows the installer's window until the person is done with it. Returns the process exit code.
pub fn setup_ui(request: &Path) -> i32 {
    let Some(parsed) = std::fs::read(request).ok().and_then(|b| Request::parse(&String::from_utf8_lossy(&b))) else { return BAD_REQUEST };
    // SAFETY: set once, before any window exists.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let _apartment = super::Apartment::enter();
    // It comes up in the language FinalTools has, or will have at its next start.
    let set = setup::language_to_come(&parsed.data);
    let state = State::new(parsed, set);
    lang::set(state.language);
    let host = Rc::new(Host {
        state: RefCell::new(state),
        child: RefCell::default(),
        looking: RefCell::default(),
        window: RefCell::default(),
        told: request.with_file_name("told.txt"),
        log: std::env::temp_dir().join("FinalTools-Setup.log"),
        palette: Cell::default(),
        over: Cell::default(),
    });
    let shown = Rc::new(Cell::new(false));
    let (for_run, for_shown) = (host.clone(), shown.clone());
    let ran = ft_ui::run(move |cx| {
        for_run.colours(cx);
        let made = for_run.clone();
        ui::open(cx, for_run.clone(), text::TITLE.s(), move |opened| match opened {
            Ok(window) => {
                let hwnd = HWND(window.hwnd() as *mut _);
                *made.window.borrow_mut() = Some(window);
                made.frame();
                for_shown.set(true);
                place(hwnd);
                let preparing = made.state.borrow().request.preparing;
                // SAFETY: this process's own window, on its thread; the other is asked for without waiting for its
                // process, and a handle that is no window is refused.
                unsafe {
                    let _ = SetForegroundWindow(hwnd);
                    if let Some(other) = preparing {
                        let _ = ShowWindowAsync(HWND(other as *mut _), SW_HIDE);
                    }
                }
            }
            // SAFETY: ends this thread's message loop.
            Err(_) => unsafe { PostQuitMessage(0) },
        });
        cx.spawn(async move |cx| {
            let mut tick = 0u32;
            loop {
                tick = tick.wrapping_add(1);
                cx.background_executor().timer(TICK).await;
                if for_run.over.get() {
                    // Asked for until the message loop ends: a quit message can be lost in GPUI, which takes messages
                    // off the queue itself while it is behind with its tasks (seen in 2 of 36 runs, 2026-12-23).
                    for_run.hide();
                    cx.update(|cx| cx.quit());
                    continue;
                }
                for_run.watch();
                for_run.hear_of_computer();
                if tick.is_multiple_of(LOOK_TICKS) {
                    for_run.look();
                    cx.update(|cx| for_run.colours(cx));
                }
                if let Some(window) = &*for_run.window.borrow() {
                    window.refresh();
                }
            }
        })
        .detach();
    });
    if ran && shown.get() { 0 } else { NO_WINDOW }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOG: &str = r"C:\t\setup.log";
    const FIRST: [&str; 4] = ["volume", "display", "localsend", "tinyimg"];

    fn state(asked: bool) -> State {
        let nowhere = std::env::temp_dir().join("ft-setup-ui-nowhere");
        State::new(Request { setup: r"C:\t\setup.exe".into(), data: nowhere.join("data"), app: nowhere.join("app"), version: "1.2.3".into(), asked, ..Request::default() }, UiLanguage::Chinese)
    }

    fn installed(s: State) -> State {
        installed_with(s, Vec::new(), Choices::default())
    }

    fn installed_with(mut s: State, others: Vec<Hotkey>, waits: Choices) -> State {
        assert_eq!(s.event(Event::Button(1)), Do::Install);
        s.told.app = Some(r"C:\t\app".into());
        let keys = Keys {
            summon: Some(SUMMONS[0]),
            capture: Some(combination(true, false, false, b'1' as u16)),
            capture_default: Some(combination(false, true, true, b'S' as u16)),
            take_back: false,
            others,
            waits,
        };
        s.ended(Some(0), Path::new(LOG), |_| keys);
        assert_eq!(s.step, Step::Keys);
        s
    }

    /// A first install of a copy with the program that searches: the folder to remove, and the window at that step.
    fn asking(name: &str) -> (PathBuf, State) {
        let app = std::env::temp_dir().join(format!("ft-setup-files-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&app).unwrap();
        std::fs::write(app.join(crate::files::PROGRAM), "").unwrap();
        let mut s = state(false);
        s.event(Event::Button(1));
        s.told.app = Some(app.clone());
        s.ended(Some(0), Path::new(LOG), |_| Keys { summon: Some(SUMMONS[0]), ..Keys::default() });
        (app, s)
    }

    #[test]
    fn a_first_install_asks_what_of_the_files_is_searched() {
        let (app, mut s) = asking("asked");
        assert_eq!((s.step.clone(), s.scene().at, s.scene().steps.len()), (Step::Files, 2, 5));
        assert!(s.scene().note == files::text::LOOKING && s.scene().cards[1].options == Tier::ALL.map(files::text::tier), "none is recommended yet");
        assert_eq!(s.choices().files, None, "nothing is chosen before the person goes on");
        let computer = Computer { memory: 32 << 30, names: Some(1_000_000), hard_disk: false, searched: Vec::new(), left_out: Vec::new() };
        s.files.as_mut().unwrap().computer = Some(computer.clone());
        let shown = s.scene();
        assert_eq!((shown.cards[0].chosen, shown.cards[1].chosen), (0, 0));
        assert_eq!((shown.cards[1].options[0].as_str(), shown.note), ("极速（推荐）", said::why(&computer)));

        // Left alone, it is what is recommended.
        assert_eq!(s.event(Event::Button(0)), Do::Look);
        assert_eq!((s.step.clone(), s.scene().at), (Step::Keys, 3));
        assert_eq!(s.choices().files, Some((FileRange::All, Tier::Plain)));
        // What could not be written and is given up is not chosen.
        s.saved(Err("磁盘已满。".into()));
        s.event(Event::Button(0));
        assert_eq!((s.step.clone(), s.scene().at, s.choices().files), (Step::Done, 4, None));

        let (_, mut s) = asking("asked");
        s.event(Event::Choose(0, 2));
        s.event(Event::Choose(1, 2));
        s.files.as_mut().unwrap().computer = Some(computer);
        assert_eq!(s.scene().cards[1].chosen, 2, "their own stays as the computer is known");
        s.event(Event::Button(0));
        assert_eq!(s.choices().files, Some((FileRange::Personal, Tier::Drive)));

        // Gone on before the computer was known: the one shown then, not the one recommended a moment later.
        let (_, mut s) = asking("asked");
        let shown = Tier::ALL[s.scene().cards[1].chosen];
        s.event(Event::Button(0));
        s.files.as_mut().unwrap().computer = Some(Computer { memory: 32 << 30, names: Some(1_000_000), hard_disk: false, searched: Vec::new(), left_out: Vec::new() });
        assert_eq!((shown, s.choices().files), (Tier::Packed, Some((FileRange::All, Tier::Packed))));

        let (_, mut s) = asking("asked");
        s.event(Event::Choose(0, 3));
        assert_eq!((s.scene().cards.len(), s.scene().note), (2, said::LATER.to_string()));
        s.event(Event::Button(0));
        assert_eq!(s.choices().files.map(|f| f.0), Some(FileRange::Off));
        let _ = std::fs::remove_dir_all(app);
    }

    #[test]
    fn the_preview_is_chosen_under_the_file_search() {
        let (app, mut s) = asking("preview");
        let switch = |s: &State| s.scene().cards.last().map(|c| (c.title.clone(), c.control.clone())).unwrap();
        let shown = |on: bool, can: bool| (said::PREVIEW.to_string(), Control::Switch { on, can });
        let written = |s: &State| (s.choices().has_preview(), s.choices().no_preview);
        assert_eq!((switch(&s), written(&s)), (shown(true, true), (false, false)), "on, and nothing chosen before the person goes on");
        // Without a file search it cannot be had; the way back has what was chosen.
        for on in [true, false] {
            s.event(Event::Choose(0, 3));
            assert_eq!(switch(&s), shown(false, false));
            assert_eq!(s.event(Event::Control(1)), Do::Nothing);
            s.event(Event::Choose(0, 0));
            assert_eq!(switch(&s), shown(on, true));
            s.event(Event::Control(2));
        }
        assert_eq!(switch(&s), shown(true, true));
        s.event(Event::Button(0));
        assert_eq!(written(&s), (true, false));
        assert_eq!(s.wanted(), FIRST, "Setup itself is not told");
        // It alone is still to be downloaded.
        s.plugins.iter_mut().for_each(|p| p.on = false);
        s.saved(Ok(()));
        assert!(s.scene().note.contains(text::DONE_PLUGINS.s()));

        for (range, off) in [(0, true), (3, false)] {
            let (_, mut s) = asking("preview");
            s.event(Event::Choose(0, range));
            if off {
                s.event(Event::Control(2));
            }
            s.event(Event::Button(0));
            assert_eq!(written(&s), (false, true));
        }
        // Closed here, or not asked: what an earlier install left is still to come, and nothing else.
        let (_, mut s) = asking("preview");
        s.event(Event::Close);
        assert_eq!(written(&s), (false, false));
        for waits in [Choices { plugins: vec![setup::PREVIEW.into()], ..Choices::default() }, Choices { no_preview: true, ..Choices::default() }] {
            assert_eq!(written(&installed_with(state(true), Vec::new(), waits.clone())), (waits.has_preview(), waits.no_preview));
        }
        let _ = std::fs::remove_dir_all(app);
    }

    #[test]
    fn the_window_closed_at_the_files_has_chosen_nothing_of_them() {
        let (app, mut s) = asking("closed");
        assert_eq!(s.event(Event::Close), Do::SaveAndEnd(false));
        assert_eq!(s.choices().files, None);
        s.saved(Err("磁盘已满。".into()));
        assert!(s.step == Step::Keys && s.scene().note.contains("磁盘已满。"));

        // An update leaves it to FinalTools, and so does a copy without the program.
        std::fs::write(app.join("finaltools.exe"), "").unwrap();
        let over = State::new(Request { app: app.clone(), ..state(false).request }, UiLanguage::Chinese);
        assert!(over.updating && over.files.is_none() && over.scene().steps.len() == 4);
        assert_eq!(installed(state(false)).step, Step::Keys);
        let _ = std::fs::remove_dir_all(app);
    }

    #[test]
    fn setups_facts_are_read_and_an_incomplete_request_is_refused() {
        let text = "\u{feff}setup\tC:\\a b\\安装.exe\r\ndata\tC:\\d\r\napp\tC:\\p\r\ndir\t\r\nversion\t1.2.3\r\nasked\r\nnostart\r\nplugins\tTinyImg,x\r\npreparing\t4242\r\nwhat\t1\r\n";
        let r = Request::parse(text).unwrap();
        assert_eq!(r, Request { setup: r"C:\a b\安装.exe".into(), data: r"C:\d".into(), app: r"C:\p".into(), dir: None, version: "1.2.3".into(), asked: true, plugins: Some(vec!["tinyimg".into(), "x".into()]), no_start: true, test: false, preparing: Some(4242) });
        assert_eq!(Request::parse("setup\tC:\\s.exe\n"), None);
    }

    #[test]
    fn what_the_silent_installer_says_is_read_line_by_line() {
        let told = Told::parse("closed\r\npercent\t4\r\npercent\t57\r\npercent\t9");
        assert_eq!(told, Told { percent: Some(57), closed: true, ..Told::default() });
        assert_eq!(Told::parse("percent\t100\napp\tC:\\程序\n").app, Some(r"C:\程序".into()));
    }

    #[test]
    fn the_first_install_offers_the_first_ones_and_a_later_one_what_is_missing_unchecked() {
        assert_eq!(state(false).wanted(), FIRST);
        let mut s = state(true);
        assert!(s.wanted().is_empty());
        s.event(Event::Control(4));
        assert_eq!(s.wanted(), ["imagegen"]);
        s.event(Event::Control(4));
        assert!(s.wanted().is_empty());
    }

    #[test]
    fn only_a_language_the_person_changed_to_is_written() {
        assert_eq!(installed(state(false)).choices().language, None);
        let mut s = state(false);
        assert_eq!((s.scene().languages, s.scene().language), (vec!["简体中文".to_string(), "English".to_string()], 0));
        assert_eq!(s.event(Event::Language(0)), Do::Nothing, "in use already");
        assert_eq!(s.event(Event::Language(1)), Do::Speak(Lang::En));
        let shown = lang::with(Lang::En, || s.scene());
        assert_eq!((shown.heading.as_str(), shown.language), ("Welcome to FinalTools", 1));
        let mut s = installed(s);
        assert!(s.scene().languages.is_empty(), "on the first page only");
        assert_eq!(s.choices().language, Some(UiLanguage::English));
        assert_eq!(s.event(Event::Language(0)), Do::Nothing);

        // Back to the one it came up in: nothing was changed, and what an earlier install left is still to come.
        let mut s = state(false);
        s.event(Event::Language(1));
        assert_eq!(s.event(Event::Language(0)), Do::Speak(Lang::Zh));
        let waits = Choices { language: Some(UiLanguage::Chinese), ..Choices::default() };
        assert_eq!(installed_with(s, Vec::new(), waits).choices().language, Some(UiLanguage::Chinese));
    }

    #[test]
    fn the_first_page_says_the_language_in_both() {
        let mut s = state(false);
        (s.language, s.language_was, s.follows) = (Lang::En, Lang::En, true);
        let windows = ["装好后的界面语言：English（跟随 Windows 的显示语言）", "Interface language after setup: English (same as Windows)"];
        assert_eq!(s.scene().language_after, windows);
        s.event(Event::Language(0));
        assert_eq!(s.scene().language_after, ["装好后的界面语言：简体中文", "Interface language after setup: Simplified Chinese"]);
        s.event(Event::Language(1));
        assert_eq!(s.scene().language_after, windows, "left alone after all");
        assert!(installed(s).scene().language_after.is_empty(), "on the first page only");
    }

    #[test]
    fn the_window_comes_up_in_the_language_of_the_settings() {
        let data = std::env::temp_dir().join(format!("ft-setup-ui-language-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        std::fs::create_dir_all(&data).unwrap();
        let come_up = || State::new(Request { data: data.clone(), ..Request::default() }, setup::language_to_come(&data));
        let said = |s: &State| s.scene().language_after;
        let first = come_up();
        assert_eq!((first.language, first.follows), (crate::language::system(), true), "nothing is set");
        assert_eq!(said(&first), text::language_after(crate::language::system(), true));
        std::fs::write(data.join("launcher.log"), "1.0 update: version 0.11.0, an installed copy\n").unwrap();
        let old = come_up();
        assert_eq!((old.language, said(&old)), (Lang::Zh, vec!["装好后的界面语言：简体中文".to_string(), "Interface language after setup: Simplified Chinese".to_string()]));
        for (set, waits, is) in [("en", "", Lang::En), ("zh-CN", "", Lang::Zh), ("en", "language\tzh-CN\n", Lang::Zh)] {
            std::fs::write(data.join(Group::Preferences.file()), format!(r#"{{"v":1,"data":{{"language":"{set}"}}}}"#)).unwrap();
            std::fs::write(data.join(setup::FILE), waits).unwrap();
            assert_eq!((come_up().language, come_up().follows), (is, false), "{set} {waits:?}");
        }
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn a_taken_hotkey_is_said_and_what_was_changed_is_written() {
        let mut s = installed(state(false));
        s.look(Standing::default(), |hk| hk != SUMMONS[0]);
        let card = |s: &State, i: usize| s.scene().cards[i].clone();
        assert_eq!(card(&s, 0).status, Some((Tone::Bad, text::TAKEN.into())));
        assert_eq!(card(&s, 0).extra, Some((text::TAKE_BACK.into(), false)));
        assert_eq!(s.choices(), Choices { pins: true, plugins: FIRST.map(String::from).to_vec(), ..Choices::default() }, "what holds already is not written");

        assert_eq!(s.event(Event::Extra(0)), Do::Look);
        assert_eq!(card(&s, 0).status, Some((Tone::Good, text::TAKEN_BACK.into())));
        assert!(s.choices().take_back);
        s.event(Event::Extra(0));

        assert_eq!(s.event(Event::Choose(0, 1)), Do::Look);
        assert_eq!(s.event(Event::Choose(1, 2)), Do::Look);
        s.look(Standing::default(), |hk| hk != SUMMONS[0]);
        assert_eq!((card(&s, 0).status, card(&s, 0).extra), (Some((Tone::Good, text::FREE.into())), None));
        assert_eq!((s.choices().summon, s.choices().capture), (Some(SUMMONS[1]), Some(CAPTURES[1])));

        assert_eq!(s.event(Event::Button(0)), Do::Save);
        s.saved(Ok(()));
        assert_eq!(s.scene().keys, ["Ctrl", "Alt", "Space"]);
        assert_eq!(s.event(Event::Button(1)), Do::End(true));
    }

    /// FinalTools is closed, so what it has itself looks free to the system.
    #[test]
    fn a_combination_of_finaltools_itself_is_not_offered_and_one_for_both_is_not_written() {
        let mut s = installed_with(state(false), vec![SUMMONS[1], CAPTURES[2]], Choices::default());
        s.look(Standing::default(), |_| true);
        assert!(!s.summon.options.contains(&Some(SUMMONS[1])) && !s.capture.options.contains(&Some(CAPTURES[2])));
        s.keys.others.push(SUMMONS[0]);
        assert_eq!(s.scene().cards[0].status, Some((Tone::Bad, text::OWN.into())));

        // The capture's own, chosen for the summon as well.
        let mut s = installed_with(state(false), Vec::new(), Choices { summon: Some(CAPTURES[2]), ..Choices::default() });
        let at = s.capture.options.iter().position(|o| *o == Some(CAPTURES[2])).unwrap();
        assert_eq!(s.event(Event::Choose(1, at)), Do::Look);
        s.look(Standing::default(), |_| true);
        for card in &s.scene().cards[..2] {
            assert_eq!(card.status, Some((Tone::Bad, text::SAME.into())));
        }
        assert_eq!((s.choices().summon, s.choices().capture), (None, None));
        s.saved(Ok(()));
        assert_eq!(s.scene().keys, ["Alt", "Space"]);
    }

    /// Chosen at an earlier install and FinalTools not started since: still chosen, so it is written again.
    #[test]
    fn what_an_earlier_install_left_is_still_chosen() {
        let waits = Choices { summon: Some(combination(true, true, true, SPACE)), capture: Some(CAPTURES[1]), take_back: true, ..Choices::default() };
        let mut s = installed_with(state(false), Vec::new(), waits.clone());
        s.look(Standing::default(), |_| true);
        assert_eq!(s.choices(), Choices { pins: true, plugins: FIRST.map(String::from).to_vec(), ..waits });
        s.event(Event::Choose(0, 0));
        s.look(Standing::default(), |_| true);
        assert_eq!(s.choices().summon, None);
    }

    #[test]
    fn choices_that_cannot_be_written_are_said_and_can_be_tried_again() {
        let mut s = installed(state(false));
        s.event(Event::Choose(0, 1));
        assert_eq!(s.event(Event::Button(0)), Do::Save);
        assert_eq!(s.step, Step::Keys, "not before it is written");
        s.saved(Err("磁盘已满。".into()));
        assert!(s.scene().note.contains("磁盘已满。") && s.scene().buttons == [text::SKIP, text::RETRY]);
        assert_eq!((s.step.clone(), s.choices().summon), (Step::Keys, Some(SUMMONS[1])));
        assert_eq!(s.event(Event::Button(1)), Do::Save);
        s.saved(Err("磁盘已满。".into()));
        // Skipped: what is in force is what is shown.
        assert_eq!(s.event(Event::Button(0)), Do::Nothing);
        assert_eq!((s.step.clone(), s.scene().keys), (Step::Done, vec!["Alt".to_string(), "Space".to_string()]));
        assert!(!s.scene().note.contains(text::DONE_PLUGINS.s()), "nothing was written that would bring a plug-in");
        let mut s = installed_with(state(false), Vec::new(), Choices { plugins: vec!["imagegen".into()], ..Choices::default() });
        s.saved(Err("磁盘已满。".into()));
        s.event(Event::Button(0));
        assert_eq!(s.wanted(), ["imagegen"]);
        assert!(s.scene().note.contains(text::DONE_PLUGINS.s()));

        // Closed, it says so once.
        let mut s = installed(state(false));
        assert_eq!(s.event(Event::Close), Do::SaveAndEnd(false));
        s.saved(Err("磁盘已满。".into()));
        assert_eq!(s.event(Event::Close), Do::End(false));
    }

    #[test]
    fn setups_own_parameters_hold_in_the_window() {
        let given = |plugins: &str| {
            let r = Request { plugins: Some(plugins.split(',').map(str::to_string).collect()), no_start: true, ..state(false).request };
            State::new(r, UiLanguage::Chinese)
        };
        assert!(given("").wanted().is_empty());
        let mut s = given("imagegen");
        assert_eq!(s.wanted(), ["imagegen"]);
        s.event(Event::Control(4));
        assert!(s.wanted().is_empty(), "the box says what is installed");
        let mut s = installed(s);
        s.saved(Ok(()));
        assert_eq!(s.scene().buttons, [text::CLOSE]);
    }

    #[test]
    fn the_captures_own_key_follows_windows_choice() {
        let mut s = installed(state(false));
        s.look(Standing { registered: true, chosen: false }, |_| true);
        assert_eq!(s.scene().cards[1].options[0], "Ctrl+1");
        s.look(Standing { registered: true, chosen: true }, |_| true);
        assert_eq!(s.scene().cards[1].options[0], "Alt+Shift+S");
        assert_eq!(s.scene().cards[2].status, Some((Tone::Good, text::SNIP_YES.into())));
        assert_eq!(s.choices().capture, None);
    }

    /// Windows' own combination is offered while the system holds it, with what frees it; freed that way it is the one
    /// in force, so nothing is written for it.
    #[test]
    fn the_systems_combination_says_that_the_default_frees_it() {
        let mut s = installed(state(false));
        let system = |hk| hk != snip::KEY;
        s.look(Standing { registered: true, chosen: false }, system);
        assert_eq!(s.scene().cards[1].options[..2], ["Ctrl+1", "Alt+Shift+S"]);
        s.event(Event::Choose(1, 1));
        s.look(Standing { registered: true, chosen: false }, system);
        assert_eq!(s.scene().cards[1].status, Some((Tone::Bad, snip::KEY_HELD.into())));
        assert_eq!(s.choices().capture, Some(snip::KEY));
        s.look(Standing { registered: true, chosen: true }, |_| true);
        assert_eq!((s.scene().cards[1].chosen, s.scene().cards[1].status.clone()), (0, Some((Tone::Good, text::FREE.into()))));
        assert_eq!(s.scene().cards[1].options.iter().filter(|o| *o == "Alt+Shift+S").count(), 1);
        assert_eq!(s.choices().capture, None);
        // Another program again: the person's choice is still theirs.
        s.look(Standing { registered: true, chosen: false }, system);
        assert_eq!(s.choices().capture, Some(snip::KEY));
    }

    /// Nothing ends the window while files are written; a failure says why, and FinalTools runs again if it ran.
    #[test]
    fn a_failed_install_says_why_and_can_be_tried_again() {
        let mut s = state(false);
        assert_eq!(s.event(Event::Close), Do::End(false));
        s.event(Event::Button(1));
        assert_eq!(s.event(Event::Close), Do::Nothing);
        assert!(!s.scene().closes);
        s.told = Told { closed: true, failed: Some("仍在运行".into()), ..Told::default() };
        s.ended(Some(1), Path::new(LOG), |_| unreachable!());
        assert_eq!((s.scene().heading.as_str(), s.scene().text.as_str()), (text::FAILED.s(), "仍在运行"));
        assert_eq!(s.event(Event::Button(1)), Do::Install);
        s.ended(Some(2), Path::new(LOG), |_| unreachable!());
        assert!(s.scene().text.contains("（代码 2）") && s.scene().text.contains(LOG));
        assert_eq!(s.event(Event::Close), Do::End(true));
    }

    #[test]
    fn a_finaltools_that_does_not_open_is_said_and_can_be_tried_again() {
        let mut s = installed(state(false));
        s.saved(Ok(()));
        assert_eq!(s.event(Event::Button(1)), Do::End(true));
        assert!(!s.started(Err("拒绝访问。".into())));
        assert!(s.scene().note.contains("拒绝访问。") && s.scene().buttons == [text::CLOSE, text::RETRY]);
        s.told.closed = true;
        assert_eq!(s.event(Event::Close), Do::End(false), "it goes without another try");
        assert_eq!(s.event(Event::Button(1)), Do::End(true));
        assert!(s.started(Ok(())));
        // Closed before the last step, the window stays to say it.
        let mut s = installed(state(false));
        assert!(!s.started(Err("拒绝访问。".into())) && s.step == Step::Done);
        // Nothing was installed.
        s.step = Step::Failed(String::new());
        assert!(s.started(Err("拒绝访问。".into())));
    }

    /// The files are in place, only what the silent installer was to write is not: this window writes it.
    #[test]
    fn choices_setup_could_not_write_are_left_to_this_window() {
        let mut s = state(false);
        s.told = Told { app: Some(r"C:\程序".into()), failed: Some("选择没有保存".into()), ..Told::default() };
        s.ended(Some(NOT_CHOSEN), Path::new(LOG), |_| Keys::default());
        assert_eq!(s.step, Step::Keys);
    }

    #[test]
    fn a_broken_plugin_can_be_chosen_again() {
        let data = std::env::temp_dir().join(format!("ft-setup-broken-{}", std::process::id()));
        let folder = data.join("plugins").join("tinyimg");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("plugin.json"), "{").unwrap();
        let s = State::new(Request { data: data.clone(), ..state(false).request }, UiLanguage::Chinese);
        assert!(!s.plugins[3].here && s.wanted() == FIRST);
        let manifest = r#"{"api":2,"id":"tinyimg","name":"TinyImg","version":"1.0.0","author":"B","keywords":["tiny"],"entry":"p.exe"}"#;
        std::fs::write(folder.join("plugin.json"), manifest).unwrap();
        assert!(!State::new(s.request.clone(), UiLanguage::Chinese).plugins[3].here, "its program is missing");
        std::fs::write(folder.join("p.exe"), b"").unwrap();
        assert!(State::new(s.request.clone(), UiLanguage::Chinese).plugins[3].here);
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn a_combination_is_shown_key_by_key() {
        assert_eq!(caps("Alt+Space"), ["Alt", "Space"]);
        assert_eq!(caps("Ctrl++"), ["Ctrl", "+"]);
        assert!(Picture::from_encoded(&LOGO).is_some());
    }

    /// Setup writes the request and the progress with the names read here.
    #[test]
    fn the_installer_says_what_is_read_here() {
        let iss = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../installer/FinalTools.iss")).expect("the installer script");
        for word in ["setup", "data", "app", "dir", "version", "asked", "plugins", "nostart", "test", "preparing", "percent", "closed", "failed"] {
            assert!(iss.contains(&format!("'{word}'")), "{word}");
        }
        // And reads what --setup-keys says.
        for word in ["summon", "capture", "capture_default", "take_back", "other", "next_summon", "next_capture", "next_take_back"] {
            assert!(iss.contains(&format!("'{word}'")), "{word}");
        }
        // And what --setup-files says.
        for word in ["range", "tier", "best", "note", "files", setup::PREVIEW, "no_preview"] {
            assert!(iss.contains(&format!("'{word}'")), "{word}");
        }
        assert!(iss.contains("--setup-ui") && iss.contains("{param:TOLD|}") && iss.contains("--setup-files"));
    }
}
