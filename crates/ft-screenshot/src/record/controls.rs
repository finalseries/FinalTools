//! The one bar of a recording (SC-REQ-1102 to 1104, 1120, 1137 to 1146, 1154): what
//! is on it, where that is, and how it looks. The tools for marks are on its
//! left and unfold to that side, so that what is on the right stays where it
//! is. The panel, the notes and the name of a button are plates of their own
//! beside it, in the same window.
use crate::{
    annotate_win::gdi_text,
    overlay::toolbar::{self, icon_of, Brush, Texts, DANGER, PALETTE, TRACK},
    scroll::bar::{self, filled, px, rounded, sized},
};
use ft_common::{tr, trf};
use ft_screenshot::glass::{icon, Canvas, Hsv, Icon, Rect, Rgb, ACCENT, WHITE};
use ft_shot_core::{
    annotate::{Color, Thickness, Tool},
    notice::Notice,
    record::{
        clock_text, making_text, Choices, Format, GifRate, GifSize, Shown, Source, Volume, LEVELS,
    },
    region::{DesktopRect, Layout, Monitor, Point},
};

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Start,
    Cancel,
    Pause,
    Resume,
    Finish,
    Abandon,
    /// 重新錄製, while it records and after it.
    Again,
    Play,
    /// 複製影片 or 複製 GIF: the file itself.
    Copy,
    Folder,
    Close,
    /// The switch of a source, on the bar and in the panel.
    Sound(Source),
    /// Those of what is shown of the keys and the mouse.
    Keys,
    Pointer,
    /// Opens and closes the keys panel.
    KeysPanel,
    /// Which keys are shown.
    Shown(Shown),
    /// Opens and closes the sound panel.
    Sounds,
    Volume(Source),
    /// One of the microphones there are. None is the default of Windows.
    Microphone(Option<usize>),
    /// The rest of the list.
    Next,
    Mp4,
    /// A GIF and no film. Pressed again it opens and closes the GIF panel, as it
    /// does on the notice at the end.
    Gif,
    GifSize(GifSize),
    GifRate(GifRate),
    /// 開始製作.
    Make,
    /// 標注: unfolds the tools and folds them again.
    Annotate,
    /// Opens and closes the style panel.
    Style,
    Mark(toolbar::Button),
}

impl Button {
    /// Follows the pointer from the press on, instead of acting on release.
    pub fn slides(self) -> bool {
        match self {
            Self::Volume(_) => true,
            Self::Mark(button) => button.slides(),
            _ => false,
        }
    }
}

const RED: Rgb = [232, 62, 58];
const AMBER: Rgb = [255, 196, 92];
const GREEN: Rgb = [74, 214, 120];
/// What lies behind the plates, as BGRA.
const BEHIND: [u8; 4] = [38, 27, 22, 255];

// Logical pixels.
const HEIGHT: i32 = 52;
const KEY: i32 = 38;
/// An icon with its level beside it.
const SOURCE: i32 = 48;
const CHEVRON: i32 = 24;
/// One of the two formats.
const TAB: i32 = 42;
const DOT: i32 = 10;
const FONT: i32 = 14;
/// Between the plates.
const GAP: i32 = 8;
const LINE: i32 = 22;
const TIP: i32 = 28;
const PANEL: i32 = 360;
const ROW: i32 = 30;
/// The keys panel, and a choice with its explanation below it.
const KEYS: i32 = 330;
const TALL: i32 = 50;
/// The GIF panel, and one of the things to choose from in it.
const GIF: i32 = 322;
const OPTION: i32 = 68;
/// How many microphones the panel shows at once.
pub const LISTED: usize = 6;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Switch {
    pub on: bool,
    /// It was on when the film began, or that has not begun.
    pub enabled: bool,
}

/// The switches of the keys and the mouse.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Drawn {
    pub keys: bool,
    pub shown: Shown,
    pub pointer: bool,
}

/// What the tools show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Marks {
    /// None takes hold of what is there.
    pub tool: Option<Tool>,
    pub color: Color,
    /// There is something the style panel is for.
    pub styled: bool,
    pub undo: bool,
    pub redo: bool,
    pub clear: bool,
}

/// 標注 on the bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tools {
    /// Windows can not keep them out of the film (SC-EDGE-1113).
    Never,
    Closed,
    Open(Marks),
}

/// What is on the bar before and while it records.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Common {
    pub system: Switch,
    pub microphone: Switch,
    pub drawn: Drawn,
    pub tools: Tools,
    pub format: Format,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shape {
    Icon(Icon),
    /// With the level of this one, while it is on.
    Source(Icon, Source),
    Chevron,
    Color(Color),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Key {
    button: Button,
    name: &'static str,
    shape: Shape,
    enabled: bool,
    /// The tool that is selected, or what it opens is there.
    lit: bool,
    /// A switch that is off.
    off: bool,
    danger: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Piece {
    Space(i32),
    Rule,
    Grip,
    Key(Key),
    /// `formats`: they are beside it. If not, it takes what they need more than
    /// the keys in their place.
    Text {
        dot: Option<Rgb>,
        text: String,
        formats: bool,
    },
    /// One of the formats.
    Tab {
        button: Button,
        text: &'static str,
        /// What a click does.
        name: &'static str,
        chosen: bool,
        enabled: bool,
    },
    /// As wide as the longer one, which is only for that.
    Told(String, String),
    /// A button with its name on it, as wide as each of the two needs.
    Pill {
        button: Button,
        name: &'static str,
        or: &'static str,
        strong: bool,
        enabled: bool,
    },
}

fn key(button: Button, name: &'static str, icon: Icon) -> Key {
    Key {
        button,
        name,
        shape: Shape::Icon(icon),
        enabled: true,
        lit: false,
        off: false,
        danger: false,
    }
}

fn tools(marks: Marks) -> Vec<Piece> {
    use toolbar::Button as Of;
    let mark = |button: Of, enabled, lit| {
        let icon = icon_of(button).unwrap_or(Icon::Move);
        Piece::Key(Key {
            enabled,
            lit,
            danger: button == Of::Clear,
            ..key(Button::Mark(button), button.live_name(false), icon)
        })
    };
    let all = [
        Tool::Arrow,
        Tool::Rect,
        Tool::Ellipse,
        Tool::Line,
        Tool::Freehand,
        Tool::Text,
        Tool::Number,
        Tool::Mosaic,
        Tool::Blur,
    ];
    let mut pieces = all
        .map(|tool| mark(Of::Tool(tool), true, marks.tool == Some(tool)))
        .to_vec();
    let name = tr!("样式：粗细、颜色与图层", "Style");
    pieces.extend([
        mark(Of::Pointer, true, marks.tool.is_none()),
        Piece::Key(Key {
            shape: Shape::Color(marks.color),
            enabled: marks.styled,
            ..key(Button::Style, name, Icon::Chevron)
        }),
        Piece::Rule,
        mark(Of::Undo, marks.undo, false),
        mark(Of::Redo, marks.redo, false),
        mark(Of::Clear, marks.clear, false),
        Piece::Rule,
    ]);
    pieces
}

/// The switches, from 標注 to the mouse.
fn switches(common: &Common) -> Vec<Piece> {
    let open = matches!(common.tools, Tools::Open(_));
    let name = match common.tools {
        Tools::Never => super::bar::unmarked(),
        Tools::Closed => tr!("标注", "Annotate"),
        Tools::Open(_) => tr!("收起标注，画好的会留着", "Finish and Keep Annotations"),
    };
    let annotate = Key {
        enabled: common.tools != Tools::Never,
        lit: open,
        ..key(Button::Annotate, name, Icon::Annotate)
    };
    let source = |of: Source, switch: Switch, name, icon| {
        let late = match common.format {
            Format::Mp4 => tr!("开始时没有打开，这次录不到", "Off when recording started"),
            Format::Gif => super::bar::soundless(),
        };
        Piece::Key(Key {
            shape: Shape::Source(icon, of),
            enabled: switch.enabled,
            off: !switch.on,
            ..key(
                Button::Sound(of),
                if switch.enabled { name } else { late },
                icon,
            )
        })
    };
    let (system, microphone) = (computer(), tr!("麦克风", "Microphone"));
    let (keys, pointer) = (
        show_keys(),
        tr!("显示鼠标点击与轨迹", "Show Mouse Clicks and Trail"),
    );
    vec![
        Piece::Key(annotate),
        Piece::Rule,
        source(Source::System, common.system, system, Icon::Speaker),
        source(
            Source::Microphone,
            common.microphone,
            microphone,
            Icon::Microphone,
        ),
        Piece::Key(Key {
            shape: Shape::Chevron,
            enabled: common.format == Format::Mp4,
            ..key(
                Button::Sounds,
                tr!("选麦克风、调音量", "Sound Options"),
                Icon::Chevron,
            )
        }),
        Piece::Key(Key {
            off: !common.drawn.keys,
            ..key(Button::Keys, keys, Icon::Keyboard)
        }),
        Piece::Key(Key {
            shape: Shape::Chevron,
            ..key(
                Button::KeysPanel,
                tr!("选择显示哪些按键", "Keys to Show"),
                Icon::Chevron,
            )
        }),
        Piece::Key(Key {
            off: !common.drawn.pointer,
            ..key(Button::Pointer, pointer, Icon::Mouse)
        }),
        Piece::Rule,
    ]
}

fn computer() -> &'static str {
    tr!("电脑声音", "Computer Audio")
}

fn show_keys() -> &'static str {
    tr!("显示按键", "Show Keys")
}

/// Before it records: what comes of it (SC-REQ-1145).
fn formats(chosen: Format, enabled: bool) -> [Piece; 2] {
    let options = match chosen {
        Format::Mp4 => tr!("录成 GIF", "Record as GIF"),
        Format::Gif => tr!("选 GIF 的大小与帧数", "GIF Options"),
    };
    let tab = |button, text, name, of| Piece::Tab {
        button,
        text,
        name,
        chosen: chosen == of,
        enabled,
    };
    [
        tab(
            Button::Mp4,
            "MP4",
            tr!("录成视频", "Record as Video"),
            Format::Mp4,
        ),
        tab(Button::Gif, "GIF", options, Format::Gif),
    ]
}

fn cancel(escape: bool) -> Piece {
    let name = if escape {
        tr!("取消 Esc", "Cancel (Esc)")
    } else {
        tr!("取消", "Cancel")
    };
    Piece::Key(key(Button::Cancel, name, Icon::Cross))
}

/// 開始, or 完成 in its place.
fn go(button: Button, enabled: bool) -> Piece {
    let (start, finish) = (tr!("开始", "Start"), tr!("完成", "Done"));
    let (name, or) = match button {
        Button::Start => (start, finish),
        _ => (finish, start),
    };
    Piece::Pill {
        button,
        name,
        or,
        strong: true,
        enabled,
    }
}

/// How loud a source gets into the film, and its switch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Loud {
    pub switch: Switch,
    pub volume: Volume,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    /// None can not be chosen now.
    pub button: Option<Button>,
    pub name: String,
    /// What it stands for, or what is wrong with it.
    pub detail: String,
    pub chosen: bool,
}

/// 聲音面板 (SC-REQ-1137).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SoundPanel {
    pub system: Loud,
    pub microphone: Loud,
    /// At most [`LISTED`].
    pub list: Vec<Choice>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layer {
    /// Which one it is, of how many.
    pub at: usize,
    pub of: usize,
    pub up: bool,
    pub down: bool,
}

/// 樣式面板 (SC-REQ-1120).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StylePanel {
    pub mask: bool,
    pub size: Thickness,
    pub color: Option<(Color, Hsv)>,
    pub layer: Option<Layer>,
}

/// GIF 面板 (SC-REQ-1146).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GifPanel {
    pub choices: Choices,
    /// The sides of the film.
    pub film: (u32, u32),
    /// There is a film to make one from.
    pub make: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Panel {
    Sounds(SoundPanel),
    /// 按鍵面板 (SC-REQ-1154).
    Keys(Drawn),
    Style(StylePanel),
    Gif(GifPanel),
}

impl Panel {
    fn opener(&self) -> Button {
        match self {
            Self::Sounds(_) => Button::Sounds,
            Self::Keys(_) => Button::KeysPanel,
            Self::Style(_) => Button::Style,
            Self::Gif(_) => Button::Gif,
        }
    }
}

/// What can be done once a recording is over.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct After {
    /// The file is a GIF.
    pub gif: bool,
    /// The film is there to make one from.
    pub film: bool,
    pub again: bool,
    /// It was copied just now.
    pub copied: bool,
}

/// All that is there to be seen, but for the levels.
#[derive(Clone, Debug, PartialEq)]
pub struct Face {
    head: Vec<Piece>,
    tools: Vec<Piece>,
    rest: Vec<Piece>,
    /// The tools can unfold, so it is as small as it has to be for that.
    unfolds: bool,
    pub panel: Option<Panel>,
    /// Each is a line of its own.
    pub notes: Vec<&'static str>,
}

impl Face {
    fn of(common: &Common, last: impl IntoIterator<Item = Piece>) -> Self {
        let mut rest = switches(common);
        rest.extend(last);
        rest.push(Piece::Space(8));
        Self {
            head: vec![Piece::Space(8), Piece::Grip, Piece::Space(8)],
            tools: match common.tools {
                Tools::Open(marks) => tools(marks),
                _ => Vec::new(),
            },
            rest,
            unfolds: common.tools != Tools::Never,
            panel: None,
            notes: Vec::new(),
        }
    }

    /// `start` is whether it can.
    pub fn ready((width, height): (i32, i32), common: &Common, start: bool, escape: bool) -> Self {
        Self::before(format!("{width} × {height}"), common, start, escape, false)
    }

    pub fn counting(seconds: u64, common: &Common, escape: bool) -> Self {
        Self::before(count(seconds), common, false, escape, true)
    }

    fn before(text: String, common: &Common, start: bool, escape: bool, counting: bool) -> Self {
        let text = Piece::Text {
            dot: None,
            text,
            formats: true,
        };
        let last = [cancel(escape), Piece::Space(6), go(Button::Start, start)];
        let formats = formats(common.format, !counting);
        Self::of(common, [text].into_iter().chain(formats).chain(last))
    }

    pub fn running(film: u64, common: &Common, paused: bool) -> Self {
        let change = if paused {
            key(Button::Resume, tr!("继续", "Resume"), Icon::Play)
        } else {
            key(Button::Pause, tr!("暂停", "Pause"), Icon::Pause)
        };
        let again = key(Button::Again, again(), Icon::Again);
        let abandon = Key {
            danger: true,
            ..key(Button::Abandon, tr!("放弃", "Discard"), Icon::Cross)
        };
        let last = [
            Piece::Text {
                dot: Some(if paused { AMBER } else { RED }),
                text: clock_text(film),
                formats: false,
            },
            Piece::Key(change),
            Piece::Key(again),
            Piece::Key(abandon),
            Piece::Space(6),
            go(Button::Finish, true),
        ];
        Self::of(common, last)
    }

    fn plain(rest: Vec<Piece>) -> Self {
        Self {
            head: Vec::new(),
            tools: Vec::new(),
            rest,
            unfolds: false,
            panel: None,
            notes: Vec::new(),
        }
    }

    pub fn saving() -> Self {
        Self::plain(vec![told(tr!("正在保存…", "Saving…").to_owned())])
    }

    /// 製作 GIF 中 (SC-REQ-1151).
    pub fn making(percent: u32, bytes: u64) -> Self {
        // It does not change its width with each step.
        let widest = making_text(100, 888 << 20);
        let name = tr!("取消", "Cancel");
        Self::plain(vec![
            Piece::Told(making_text(percent, bytes), widest),
            Piece::Pill {
                button: Button::Cancel,
                name,
                or: name,
                strong: false,
                enabled: true,
            },
            Piece::Space(8),
        ])
    }

    /// 完成提示.
    pub fn told(text: String, after: After) -> Self {
        let pill = |button, name, strong| Piece::Pill {
            button,
            name,
            or: name,
            strong,
            enabled: true,
        };
        let open = match after.gif {
            false => tr!("打开视频", "Open Video"),
            true => tr!("打开 GIF", "Open GIF"),
        };
        let copy = match (after.copied, after.gif) {
            (true, _) => (tr!("已复制", "Copied"), Icon::Check),
            (false, false) => (tr!("复制视频", "Copy Video"), Icon::Copy),
            (false, true) => (tr!("复制 GIF", "Copy GIF"), Icon::Copy),
        };
        let folder = tr!("在文件夹中显示", "Show in Folder");
        let mut all = vec![
            told(text),
            pill(Button::Play, open, true),
            Piece::Space(8),
            pill(Button::Folder, folder, false),
        ];
        if after.film {
            let make = pill(Button::Gif, tr!("制作 GIF", "Make GIF"), false);
            all.extend([Piece::Space(8), make]);
        }
        // What has an icon only is together, and apart from what closes it.
        all.extend([
            Piece::Space(6),
            Piece::Key(key(Button::Copy, copy.0, copy.1)),
        ]);
        if after.again {
            all.push(Piece::Key(key(Button::Again, again(), Icon::Again)));
        }
        let close = key(Button::Close, tr!("关闭", "Close"), Icon::Cross);
        all.extend([Piece::Rule, Piece::Key(close), Piece::Space(8)]);
        Self::plain(all)
    }

    fn all(&self) -> impl Iterator<Item = &Piece> {
        self.head.iter().chain(&self.tools).chain(&self.rest)
    }
}

fn told(text: String) -> Piece {
    Piece::Told(text, String::new())
}

fn again() -> &'static str {
    tr!("重新录制", "Record Again")
}

fn count(seconds: u64) -> String {
    trf!("{seconds} 秒后开始", "Starts in {seconds} sec")
}

fn at(dpi: u32, n: i32) -> i32 {
    px(dpi, n)
}

fn wide(text: &str, size: i32, dpi: u32) -> i32 {
    gdi_text::extent(text, at(dpi, size).max(1) as u32).0 as i32
}

/// The size, the time and the countdown are in the same place, which is as wide
/// as each of them needs.
fn slot(dpi: u32) -> i32 {
    let wide = |text: &str| wide(text, FONT, dpi);
    let time = at(dpi, DOT + GAP) + wide("00:00:00");
    let size = wide("8888 × 8888").max(wide(&count(3)));
    time.max(size) + at(dpi, 16)
}

impl Piece {
    fn width(&self, dpi: u32) -> i32 {
        let at = |n| at(dpi, n);
        match self {
            Self::Space(n) => at(*n),
            Self::Rule => at(13),
            Self::Grip => at(14),
            Self::Key(key) => at(match key.shape {
                Shape::Source(..) => SOURCE,
                Shape::Chevron => CHEVRON,
                Shape::Icon(_) | Shape::Color(_) => KEY,
            }),
            Self::Text { formats: true, .. } => slot(dpi),
            Self::Text { .. } => slot(dpi) + 2 * (at(TAB) - at(KEY)),
            Self::Tab { .. } => at(TAB),
            Self::Told(text, or) => {
                at(16) + wide(text, FONT, dpi).max(wide(or, FONT, dpi)) + at(16)
            }
            Self::Pill { name, or, .. } => {
                // The longer the name, the more room it has around it.
                let name = wide(name, FONT, dpi).max(wide(or, FONT, dpi));
                (name * 11 / 10 + at(36)).max(at(72))
            }
        }
    }
}

fn width<'a>(pieces: impl IntoIterator<Item = &'a Piece>, dpi: u32) -> i32 {
    pieces.into_iter().map(|piece| piece.width(dpi)).sum()
}

/// As many dots per inch as there is room for: the whole bar is on the screen,
/// also with its tools (SC-REQ-1142).
fn fitting(face: &Face, monitor: Monitor) -> u32 {
    let unfolded = tools(Marks {
        tool: None,
        color: Color::RED,
        styled: true,
        undo: true,
        redo: true,
        clear: true,
    });
    let tools = if face.unfolds { &unfolded } else { &face.tools };
    let room = monitor.rect.width();
    let mut dpi = monitor.dpi;
    loop {
        let whole = width(face.head.iter().chain(tools).chain(&face.rest), dpi);
        if whole <= room || dpi <= 24 {
            return dpi;
        }
        let less = i64::from(dpi) * i64::from(room) / i64::from(whole);
        dpi = (less as u32).min(dpi - 1).max(24);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slot {
    pub button: Button,
    pub r: DesktopRect,
    pub enabled: bool,
    pub name: &'static str,
}

/// Something in a panel.
#[derive(Clone, Debug, PartialEq)]
enum Part {
    Icon(Icon, Switch),
    Text(String, f32),
    /// In the GIF panel. The bold letters of Windows run together in 帧.
    Plain(String),
    /// The track of a switch.
    Switch(Switch),
    Volume(Source, Loud),
    Percent(Loud),
    /// How loud it is now.
    Level(Source),
    Rule,
    Choice(Choice),
    /// With its detail below the name.
    Explained(Choice),
    Size(StylePanel),
    Colors(Color, Hsv),
    Mark(toolbar::Button),
    /// One of several, and whether it is chosen.
    Option(Button, String, bool),
    Make(&'static str),
}

/// Where the parts of a panel are if it begins at 0, and how large it is.
struct Laid {
    parts: Vec<(Part, DesktopRect)>,
    slots: Vec<Slot>,
    size: (i32, i32),
}

impl Laid {
    fn of(panel: &Panel, dpi: u32) -> Self {
        let mut this = Self {
            parts: Vec::new(),
            slots: Vec::new(),
            size: (0, 0),
        };
        let (w, h) = match panel {
            Panel::Sounds(panel) => this.sounds(panel, dpi),
            Panel::Keys(drawn) => this.keys(*drawn, dpi),
            Panel::Style(panel) => this.style(panel, dpi),
            Panel::Gif(panel) => this.gif(panel, dpi),
        };
        this.size = (at(dpi, w), at(dpi, h));
        this
    }

    fn slot(&mut self, button: Button, enabled: bool, r: DesktopRect) {
        self.slots.push(Slot {
            button,
            r,
            enabled,
            name: "",
        });
    }

    fn sounds(&mut self, panel: &SoundPanel, dpi: u32) -> (i32, i32) {
        let part = |x, y, w, h| sized(at(dpi, x), at(dpi, y), (at(dpi, w), at(dpi, h)));
        let mut y = 14;
        let sources = [
            (Source::System, panel.system, Icon::Speaker, computer()),
            (
                Source::Microphone,
                panel.microphone,
                Icon::Microphone,
                tr!("麦克风", "Microphone"),
            ),
        ];
        for (source, loud, icon, name) in sources {
            let switch = loud.switch;
            if source == Source::Microphone {
                self.parts.push((Part::Rule, part(16, y, PANEL - 32, 1)));
                y += 13;
            }
            // The whole line is the switch.
            let line = part(8, y - 5, PANEL - 16, 30);
            self.slot(Button::Sound(source), switch.enabled, line);
            self.parts.extend([
                (Part::Icon(icon, switch), part(16, y, 20, 20)),
                (
                    Part::Text(name.to_owned(), if switch.enabled { 1. } else { 0.45 }),
                    part(46, y, 200, 20),
                ),
                (Part::Switch(switch), part(PANEL - 48, y + 2, 30, 17)),
            ]);
            y += 30;
            let volume = Button::Volume(source);
            self.slot(volume, switch.enabled, part(36, y - 2, 262, 22));
            self.parts.extend([
                (Part::Volume(source, loud), part(46, y, 242, 18)),
                (Part::Percent(loud), part(300, y, 46, 18)),
            ]);
            y += 22;
            if switch.on {
                self.parts.push((Part::Level(source), part(46, y, 242, 5)));
            }
            y += 17;
        }
        y -= 4;
        for choice in &panel.list {
            let r = part(38, y, PANEL - 50, ROW);
            if let Some(button) = choice.button {
                self.slot(button, true, r);
            }
            self.parts.push((Part::Choice(choice.clone()), r));
            y += ROW;
        }
        (PANEL, y + 10)
    }

    fn keys(&mut self, drawn: Drawn, dpi: u32) -> (i32, i32) {
        let part = |x, y, w, h| sized(at(dpi, x), at(dpi, y), (at(dpi, w), at(dpi, h)));
        let switch = Switch {
            on: drawn.keys,
            enabled: true,
        };
        let mut y = 14;
        // The whole line is the switch.
        self.slot(Button::Keys, true, part(8, y - 5, KEYS - 16, 30));
        self.parts.extend([
            (Part::Icon(Icon::Keyboard, switch), part(16, y, 20, 20)),
            (Part::Text(show_keys().to_owned(), 1.), part(46, y, 200, 20)),
            (Part::Switch(switch), part(KEYS - 48, y + 2, 30, 17)),
        ]);
        y += 32;
        for shown in Shown::ALL {
            let detail = match shown {
                Shown::Shortcuts => tr!("一般打字不显示", "Ordinary typing isn’t shown"),
                Shown::All => super::bar::typing(),
            };
            let button = Button::Shown(shown);
            let r = part(12, y, KEYS - 24, TALL);
            self.slot(button, true, r);
            let choice = Choice {
                button: Some(button),
                name: shown.label().to_owned(),
                detail: detail.to_owned(),
                chosen: shown == drawn.shown,
            };
            self.parts.push((Part::Explained(choice), r));
            y += TALL + 2;
        }
        (KEYS, y + 10)
    }

    fn gif(&mut self, panel: &GifPanel, dpi: u32) -> (i32, i32) {
        let part = |x, y, w, h| sized(at(dpi, x), at(dpi, y), (at(dpi, w), at(dpi, h)));
        let Choices { size, rate, .. } = panel.choices;
        let sizes = GifSize::ALL.map(|of| (Button::GifSize(of), of.label().to_owned(), of == size));
        let rates = GifRate::ALL.map(|of| {
            let text = of.per_second().to_string();
            (Button::GifRate(of), text, of == rate)
        });
        let mut y = 12;
        for (name, options) in [
            (tr!("大小", "Size"), sizes),
            (tr!("每秒帧数", "Frame Rate"), rates),
        ] {
            let text = Part::Plain(name.to_owned());
            self.parts.push((text, part(16, y, 84, 32)));
            for (n, (button, text, chosen)) in (0..).zip(options) {
                let r = part(GIF - 12 - OPTION * (3 - n), y, OPTION - 4, 32);
                self.slot(button, true, r);
                self.parts.push((Part::Option(button, text, chosen), r));
            }
            y += 38;
        }
        self.parts.push((Part::Rule, part(16, y + 4, GIF - 32, 1)));
        y += 12;
        let (width, height) = size.of(panel.film);
        let text = trf!("GIF：{width} × {height}", "GIF: {width} × {height}");
        self.parts.push((Part::Plain(text), part(16, y, 180, 36)));
        if panel.make {
            let r = part(GIF - 16 - 108, y, 108, 36);
            self.slot(Button::Make, true, r);
            let name = tr!("开始制作", "Make GIF");
            self.parts.push((Part::Make(name), r));
        }
        (GIF, y + 46)
    }

    fn style(&mut self, panel: &StylePanel, dpi: u32) -> (i32, i32) {
        use toolbar::Button as Of;
        let part = |x, y, w, h| sized(at(dpi, x), at(dpi, y), (at(dpi, w), at(dpi, h)));
        let mark = |this: &mut Self, button, enabled, r| {
            this.slots.push(Slot {
                button: Button::Mark(button),
                r,
                enabled,
                name: button.live_name(panel.mask),
            });
        };
        let size = part(10, 6, 206, 40);
        mark(self, Of::Size, true, size);
        self.parts.push((Part::Size(*panel), size));
        let mut y = 48;
        if let Some((color, hsv)) = panel.color {
            // It begins with a margin of its own.
            y -= 8;
            let all = part(0, y, PALETTE.0, PALETTE.1);
            for (button, r) in toolbar::color_slots((all.left, all.top), dpi) {
                mark(self, button, true, r);
            }
            self.parts.push((Part::Colors(color, hsv), all));
            y += PALETTE.1;
        }
        if let Some(layer) = panel.layer {
            self.parts
                .push((Part::Rule, part(12, y, PALETTE.0 - 24, 1)));
            y += 5;
            let Layer { at, of, up, down } = layer;
            let text = trf!("图层 {at}/{of}", "Layer {at}/{of}");
            self.parts
                .push((Part::Text(text, 0.85), part(16, y, 90, 36)));
            let buttons = [
                (Of::LayerUp, up),
                (Of::LayerDown, down),
                (Of::LayerDelete, true),
            ];
            for (n, (button, enabled)) in (0..).zip(buttons) {
                let r = part(PALETTE.0 - 116 + 36 * n, y, 36, 36);
                mark(self, button, enabled, r);
                self.parts.push((Part::Mark(button), r));
            }
            y += 40;
        }
        (PALETTE.0, y + 2)
    }

    fn moved(mut self, by: Point) -> Self {
        let moved = |r: DesktopRect| sized(r.left + by.x, r.top + by.y, (r.width(), r.height()));
        for (_, r) in &mut self.parts {
            *r = moved(*r);
        }
        for slot in &mut self.slots {
            slot.r = moved(slot.r);
        }
        self
    }
}

/// A place beside the bar.
#[derive(Clone, Copy)]
struct Room {
    screen: DesktopRect,
    /// Nothing may be over this.
    apart: Option<DesktopRect>,
    /// Below it first, or above it.
    under: bool,
    gap: i32,
}

impl Room {
    /// Next to the first one that is taken, or behind the others.
    fn find(&self, taken: &[DesktopRect], left: i32, (w, h): (i32, i32)) -> Option<DesktopRect> {
        let screen = self.screen;
        let left = left.min(screen.right - w).max(screen.left);
        let mut places = taken.iter().flat_map(|of| {
            let (under, over) = (of.bottom + self.gap, of.top - self.gap - h);
            if self.under {
                [under, over]
            } else {
                [over, under]
            }
        });
        let free = |r: &DesktopRect| {
            let mut not = taken.iter().copied().chain(self.apart);
            r.intersection(screen) == Some(*r) && not.all(|not| r.intersection(not).is_none())
        };
        places.find_map(|top| Some(sized(left, top, (w, h))).filter(free))
    }
}

/// Where everything of a [`Face`] is, on the desktop.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    dpi: u32,
    pub bar: DesktopRect,
    pieces: Vec<(Piece, DesktopRect)>,
    pub panel: Option<DesktopRect>,
    parts: Vec<(Part, DesktopRect)>,
    /// That of the panel, which can be smaller.
    fine: u32,
    pub notes: Option<DesktopRect>,
    lines: Vec<&'static str>,
    tip: Option<(DesktopRect, &'static str)>,
    slots: Vec<Slot>,
    /// Some of it is over the region.
    pub inside: bool,
    /// There is no room for the panel, or for the notes because of it.
    pub cramped: bool,
}

fn union(a: DesktopRect, b: DesktopRect) -> DesktopRect {
    DesktopRect {
        left: a.left.min(b.left),
        top: a.top.min(b.top),
        right: a.right.max(b.right),
        bottom: a.bottom.max(b.bottom),
    }
}

impl Plan {
    /// `anchor` is where the user has put the upper right corner of the bar.
    /// `free`: it is not in the film, so it can be over the region.
    pub fn of(
        face: &Face,
        monitor: Monitor,
        region: DesktopRect,
        anchor: Option<Point>,
        free: bool,
        hover: Option<Button>,
    ) -> Self {
        let dpi = fitting(face, monitor);
        let (screen, gap) = (monitor.rect, at(dpi, GAP));
        let short = width(face.head.iter().chain(&face.rest), dpi);
        let whole = short + width(&face.tools, dpi);
        let height = at(dpi, HEIGHT);
        // Where it is without the tools. These unfold to the left.
        let small = match anchor {
            Some(corner) => sized(corner.x - short, corner.y, (short, height)),
            None => bar::beside(monitor, region, (short, height))
                .map_or(sized(screen.left, screen.top, (short, height)), |(r, _)| r),
        };
        let over = |r: DesktopRect| r.intersection(region).is_some();
        let mut left = small.right - whole;
        let beside = region.right + at(dpi, 10);
        let bar = sized(left, small.top, (whole, height));
        if anchor.is_none() && over(bar) && !over(small) && beside + whole <= screen.right {
            left = beside;
        }
        let top = small.top.min(screen.bottom - height).max(screen.top);
        let left = left.min(screen.right - whole).max(screen.left);
        let bar = sized(left, top, (whole, height));

        let mut slots = Vec::new();
        let mut x = bar.left;
        let mut pieces = Vec::new();
        for piece in face.all() {
            let r = sized(x, bar.top, (piece.width(dpi), height));
            x = r.right;
            match piece {
                Piece::Key(key) => slots.push(Slot {
                    button: key.button,
                    r,
                    enabled: key.enabled,
                    name: key.name,
                }),
                Piece::Pill {
                    button, enabled, ..
                } => slots.push(Slot {
                    button: *button,
                    r,
                    enabled: *enabled,
                    name: "",
                }),
                Piece::Tab {
                    button,
                    name,
                    enabled,
                    ..
                } => slots.push(Slot {
                    button: *button,
                    r,
                    enabled: *enabled,
                    name,
                }),
                _ => (),
            }
            let mut piece = piece.clone();
            if let Piece::Key(key) = &mut piece {
                let opened = face.panel.as_ref().map(Panel::opener);
                key.lit |= opened == Some(key.button);
            }
            pieces.push((piece, r));
        }

        let middle = |r: DesktopRect| r.top.midpoint(r.bottom);
        let mut room = Room {
            screen,
            apart: (!free).then_some(region),
            under: middle(bar) >= middle(region),
            gap,
        };
        let mut taken = vec![bar];
        let mut this = Self {
            dpi,
            bar,
            pieces,
            panel: None,
            parts: Vec::new(),
            fine: dpi,
            notes: None,
            lines: face.notes.clone(),
            tip: None,
            slots,
            inside: over(bar),
            cramped: false,
        };
        if let Some(panel) = &face.panel {
            let mut laid = Laid::of(panel, dpi);
            // On a small screen it is smaller, but beside the bar.
            let most = (bar.top - screen.top).max(screen.bottom - bar.bottom) - gap;
            if free && laid.size.1 > most {
                this.fine = (i64::from(dpi) * i64::from(most) / i64::from(laid.size.1)) as u32;
                this.fine = this.fine.max(24);
                laid = Laid::of(panel, this.fine);
            }
            let opener = panel.opener();
            let of = this.slots.iter().find(|slot| slot.button == opener);
            let of = of.map_or(bar, |slot| slot.r);
            let left = of.left.midpoint(of.right) - laid.size.0 / 2;
            match room.find(&taken, left, laid.size) {
                Some(r) => {
                    let laid = laid.moved(Point {
                        x: r.left,
                        y: r.top,
                    });
                    this.panel = Some(r);
                    this.parts = laid.parts;
                    this.slots.extend(laid.slots);
                    taken.push(r);
                }
                None => this.cramped = true,
            }
        }
        if !this.lines.is_empty() {
            let widest = this.lines.iter().map(|line| wide(line, 13, dpi)).max();
            let size = (
                (widest.unwrap_or(0) + at(dpi, 28)).min(screen.width()),
                at(dpi, LINE * this.lines.len() as i32 + 12),
            );
            let left = bar.right - size.0;
            // Why it can not start has to be said in any case.
            // The panel can have taken the place beside the region.
            let outside = Room {
                apart: Some(region),
                ..room
            };
            let r = outside.find(&taken, left, size);
            let r = r.or_else(|| room.find(&taken, left, size)).or_else(|| {
                // Without the panel it can have room beside the region.
                this.cramped |= !free && this.panel.is_some();
                this.inside = true;
                room.apart = None;
                room.find(&taken, left, size)
            });
            // The panel can be closed, and what is said there not.
            this.cramped |= r.is_none() && this.panel.is_some();
            this.inside |= r.is_some_and(over);
            this.notes = r;
            taken.extend(r);
        }
        let shown = this.slots.iter().find(|slot| Some(slot.button) == hover);
        if let Some(slot) = shown.filter(|slot| !slot.name.is_empty()) {
            let (name, of) = (slot.name, slot.r);
            let size = (wide(name, 13, dpi) + at(dpi, 24), at(dpi, TIP));
            let left = of.left.midpoint(of.right) - size.0 / 2;
            // That of a button in the panel is next to the panel.
            if this.panel.is_some_and(|panel| panel.contains(center(of))) {
                taken.swap(0, 1);
            }
            this.tip = room.find(&taken, left, size).map(|r| (r, name));
        }
        this
    }

    /// All of it together. What is between the plates is clear.
    pub fn area(&self) -> DesktopRect {
        let tip = self.tip.map(|(r, _)| r);
        let plates = [self.panel, self.notes, tip];
        plates.into_iter().flatten().fold(self.bar, union)
    }

    pub fn slot(&self, at: Point) -> Option<&Slot> {
        self.slots.iter().find(|slot| slot.r.contains(at))
    }

    pub fn hit(&self, at: Point) -> Option<Button> {
        let slot = self.slot(at).filter(|slot| slot.enabled);
        slot.map(|slot| slot.button)
    }

    /// Where a slider or a field begins and ends.
    pub fn field(&self, button: Button) -> Option<DesktopRect> {
        let slot = self.slots.iter().find(|slot| slot.button == button)?;
        let at = |n| at(self.fine, n);
        let (from, to) = match button {
            Button::Volume(_) => (at(10), at(252)),
            Button::Mark(toolbar::Button::Size) => (at(TRACK.0), at(TRACK.1)),
            _ => return Some(slot.r),
        };
        Some(DesktopRect {
            left: slot.r.left + from,
            right: slot.r.left + to,
            ..slot.r
        })
    }

    #[cfg(test)]
    pub fn slots(&self) -> &[Slot] {
        &self.slots
    }

    #[cfg(test)]
    pub fn tip(&self) -> Option<DesktopRect> {
        self.tip.map(|(r, _)| r)
    }

    /// Where the levels are on the bar and in the panel, and whether they go up.
    fn levels(&self) -> impl Iterator<Item = (Source, DesktopRect, bool)> + '_ {
        let bar = self.pieces.iter().filter_map(|(piece, r)| match piece {
            Piece::Key(Key {
                shape: Shape::Source(_, source),
                off: false,
                ..
            }) => Some((*source, self.meter(*r), true)),
            _ => None,
        });
        let panel = self.parts.iter().filter_map(|(part, r)| match part {
            Part::Level(source) => Some((*source, *r, false)),
            _ => None,
        });
        bar.chain(panel)
    }

    /// Beside the icon of a source.
    fn meter(&self, slot: DesktopRect) -> DesktopRect {
        let at = |n| at(self.dpi, n);
        let top = slot.top.midpoint(slot.bottom) - at(10);
        sized(slot.left + at(36), top, (at(4).max(2), at(20)))
    }

    /// Everything but the levels, as premultiplied BGRA of [`Self::area`].
    pub fn paint(
        &self,
        texts: &mut Texts,
        hover: Option<Button>,
        pressed: Option<Button>,
    ) -> Result<Vec<u8>, Notice> {
        let area = self.area();
        let mut out = filled([0; 4], area.width() as usize * area.height() as usize)?;
        let mut hot = Hot {
            hover,
            pressed,
            texts,
        };
        let scale = |dpi: u32| dpi as f32 / 96.;
        let round = scale(self.dpi) * HEIGHT as f32 / 2.;
        plate(
            &mut out,
            area,
            self.bar,
            round,
            self.dpi,
            &mut hot,
            |b, hot| {
                for (piece, r) in &self.pieces {
                    paint_piece(b, piece, *r, hot)?;
                }
                for (_, r, _) in self.levels().filter(|(.., up)| *up) {
                    let r = b.rect(r);
                    b.canvas.fill(r, 99., WHITE, 0.2);
                }
                Ok(())
            },
        )?;
        if let Some(panel) = self.panel {
            let round = 18. * scale(self.fine);
            plate(
                &mut out,
                area,
                panel,
                round,
                self.fine,
                &mut hot,
                |b, hot| {
                    for (part, r) in &self.parts {
                        self.paint_part(b, part, *r, hot)?;
                    }
                    Ok(())
                },
            )?;
        }
        if let Some(notes) = self.notes {
            let (dpi, s) = (self.dpi, scale(self.dpi));
            plate(&mut out, area, notes, 14. * s, dpi, &mut hot, |b, _| {
                for (n, line) in (0..).zip(&self.lines) {
                    let top = notes.top + at(dpi, 6 + LINE * n);
                    let left = notes.left + at(dpi, 14);
                    let r = b.rect(sized(left, top, (notes.width(), at(dpi, LINE))));
                    b.text_from(r, line, 13., false, (AMBER, 1.))?;
                }
                Ok(())
            })?;
        }
        if let Some((tip, name)) = self.tip {
            let (dpi, s) = (self.dpi, scale(self.dpi));
            plate(&mut out, area, tip, 9. * s, dpi, &mut hot, |b, _| {
                let r = b.rect(tip);
                b.text(r, name, 13., false, 1.)
            })?;
        }
        Ok(out)
    }

    /// The levels over what [`Self::paint`] made.
    pub fn light(&self, pixels: &mut [u8], [system, microphone]: [u8; 2]) -> Result<(), Notice> {
        let area = self.area();
        let size = (area.width() as usize, area.height() as usize);
        let mut canvas = Canvas::new(size.0, size.1, pixels).ok_or(Notice::CaptureFailed)?;
        for (source, r, up) in self.levels() {
            let level = match source {
                Source::System => system,
                Source::Microphone => microphone,
            };
            let part = f32::from(level) / f32::from(LEVELS);
            let (x, y) = ((r.left - area.left) as f32, (r.top - area.top) as f32);
            let (w, h) = (r.width() as f32, r.height() as f32);
            let lit = match up {
                true => Rect::new(x, y + h * (1. - part), w, h * part),
                false => Rect::new(x, y, w * part, h),
            };
            if level > 0 {
                canvas.fill(lit, 99., GREEN, 1.);
            }
        }
        Ok(())
    }

    fn paint_part(
        &self,
        b: &mut Brush,
        part: &Part,
        place: DesktopRect,
        hot: &Hot,
    ) -> Result<(), Notice> {
        let s = b.scale;
        let r = b.rect(place);
        let strength = |switch: Switch| match (switch.enabled, switch.on) {
            (true, true) => 1.,
            _ => 0.45,
        };
        match part {
            Part::Icon(which, switch) => {
                paint_icon(b, *which, r, strength(*switch), !switch.on);
            }
            Part::Text(text, alpha) => b.text_from(r, text, 14., true, (WHITE, *alpha))?,
            Part::Plain(text) => b.text_from(r, text, 14., false, (WHITE, 0.85))?,
            Part::Switch(switch) => {
                let (color, alpha) = if switch.on {
                    (ACCENT, 1.)
                } else {
                    (WHITE, 0.25)
                };
                let dim = if switch.enabled { 1. } else { 0.45 };
                b.canvas.fill(r, 99., color, alpha * dim);
                let side = r.h - 4. * s;
                let left = if switch.on {
                    r.w - side - 2. * s
                } else {
                    2. * s
                };
                let knob = Rect::new(r.x + left, r.y + 2. * s, side, side);
                b.canvas.fill(knob, 99., WHITE, dim);
            }
            Part::Volume(source, loud) => {
                let (from, to) = (r.x, r.x + r.w);
                let knob = from + r.w * loud.volume.part();
                let hover = hot.over(Button::Volume(*source));
                b.track((from, to), r.center().1, knob, hover);
                // As loud as it is: in the middle.
                let mark = Rect::new(r.center().0 - s / 2., r.y + 15. * s, s.max(1.), 4. * s);
                b.canvas.fill(mark, 0., WHITE, 0.5);
                if !loud.switch.enabled {
                    b.canvas.fill(r.inset(-9. * s), 0., behind(), 0.55);
                }
            }
            Part::Percent(loud) => {
                let text = format!("{}%", loud.volume.percent());
                b.text(r, &text, 13., false, strength(loud.switch))?;
            }
            Part::Level(_) => b.canvas.fill(r, 99., WHITE, 0.18),
            Part::Rule => b.canvas.fill(r, 0., WHITE, 0.14),
            Part::Choice(choice) | Part::Explained(choice) => {
                let below = matches!(part, Part::Explained(_));
                let alpha = if choice.button.is_some() { 1. } else { 0.45 };
                if choice.button.is_some_and(|button| hot.over(button)) {
                    b.canvas.fill(r, 8. * s, WHITE, 0.14);
                } else if choice.chosen {
                    b.canvas.fill(r, 8. * s, WHITE, 0.09);
                }
                // The first of two lines, or the only one.
                let line = match below {
                    true => Rect::new(r.x, r.y + 5. * s, r.w, 20. * s),
                    false => r,
                };
                let (x, y) = (r.x + 15. * s, line.center().1);
                let ring = |of: f32| Rect::new(x - of, y - of, 2. * of, 2. * of);
                if choice.button != Some(Button::Next) {
                    b.canvas
                        .outline(ring(6. * s), 99., 1.4 * s, WHITE, 0.75 * alpha);
                    if choice.chosen {
                        b.canvas.fill(ring(3.2 * s), 99., WHITE, alpha);
                    }
                }
                let (left, right) = (place.left + at(self.fine, 30), place.right);
                let room = right - left - at(self.fine, 10);
                let name = short(&choice.name, 13, self.fine, room);
                let used = match below {
                    true => 0,
                    false => wide(&name, 13, self.fine) + at(self.fine, 10),
                };
                let x = |left: i32| (left - b.origin.x) as f32;
                let first = Rect::new(x(left), line.y, 0., line.h);
                let second = match below {
                    true => Rect::new(x(left), r.y + 25. * s, 0., 18. * s),
                    false => Rect::new(x(left + used), line.y, 0., line.h),
                };
                b.text_from(first, &name, 13., false, (WHITE, alpha))?;
                if !choice.detail.is_empty() && room > used + at(self.fine, 24) {
                    let detail = short(&choice.detail, 12, self.fine, room - used);
                    b.text_from(second, &detail, 12., false, (WHITE, alpha.min(0.65)))?;
                }
            }
            Part::Size(style) => {
                let button = Button::Mark(toolbar::Button::Size);
                if let Some(track) = self.field(button) {
                    let ends = (track.left, track.right);
                    let knob = toolbar::knob(style.mask, ends, style.size);
                    let number = toolbar::number(style.mask, style.size);
                    b.size(place, knob, number, hot.over(button))?;
                }
            }
            Part::Colors(color, hsv) => {
                let slots = toolbar::color_slots((place.left, place.top), self.fine);
                let over = match hot.hover {
                    Some(Button::Mark(button)) => Some(button),
                    _ => None,
                };
                b.colors(&slots, (r.x, r.y), *color, *hsv, over)?;
            }
            Part::Mark(button) => {
                let of = Button::Mark(*button);
                let enabled = self.slots.iter().any(|s| s.button == of && s.enabled);
                let key = Key {
                    enabled,
                    danger: *button == toolbar::Button::LayerDelete,
                    ..key(of, "", icon_of(*button).unwrap_or(Icon::Move))
                };
                paint_key(b, key, place, hot)?;
            }
            Part::Option(button, text, chosen) => {
                paint_option(b, r, text, 13., *chosen, hot.over(*button), 1.)?;
            }
            Part::Make(name) => paint_pill(b, r, name, (true, true), (Button::Make, hot))?,
        }
        Ok(())
    }
}

/// Whether the bar has room beside the region, with the most it has to say at
/// once. It is asked where it would be in the film.
pub fn fits_beside(layout: &Layout, region: DesktopRect, shown: Shown) -> bool {
    use super::bar::{cramped, instead, passwords, rough, unheard, unmarked, unseen};
    let Some(monitor) = bar::monitor(layout, region) else {
        return false;
    };
    let on = Switch {
        on: true,
        enabled: true,
    };
    let common = Common {
        system: on,
        microphone: on,
        drawn: Drawn {
            keys: true,
            shown,
            pointer: true,
        },
        tools: Tools::Never,
        format: Format::Mp4,
    };
    let longest = [
        rough(),
        unheard(),
        unmarked(),
        unseen(),
        instead(),
        cramped(),
    ];
    longest.into_iter().all(|note| {
        let mut face = Face::running(0, &common, false);
        face.notes = vec![note];
        face.notes.extend((shown == Shown::All).then(passwords));
        !Plan::of(&face, monitor, region, None, false, None).inside
    })
}

fn center(r: DesktopRect) -> Point {
    Point {
        x: r.left.midpoint(r.right),
        y: r.top.midpoint(r.bottom),
    }
}

fn behind() -> Rgb {
    let [b, g, r, _] = BEHIND;
    [r, g, b]
}

/// As much of a text as there is room for.
fn short(text: &str, size: i32, dpi: u32, room: i32) -> String {
    if wide(text, size, dpi) <= room {
        return text.to_owned();
    }
    let mut kept: Vec<_> = text.chars().collect();
    loop {
        kept.pop();
        let cut: String = kept.iter().chain(&['…']).collect();
        if kept.is_empty() || wide(&cut, size, dpi) <= room {
            return cut;
        }
    }
}

/// What the pointer is on.
struct Hot<'a> {
    hover: Option<Button>,
    pressed: Option<Button>,
    texts: &'a mut Texts,
}

impl Hot<'_> {
    fn over(&self, button: Button) -> bool {
        match self.pressed {
            Some(pressed) => pressed == button,
            None => self.hover == Some(button),
        }
    }
}

/// One dark plate with round corners, and what `paint` puts on it.
fn plate(
    out: &mut [u8],
    area: DesktopRect,
    r: DesktopRect,
    radius: f32,
    dpi: u32,
    hot: &mut Hot,
    paint: impl FnOnce(&mut Brush, &Hot) -> Result<(), Notice>,
) -> Result<(), Notice> {
    let (w, h) = (r.width() as usize, r.height() as usize);
    let scale = dpi as f32 / 96.;
    let mut pixels = filled(BEHIND, w * h)?;
    let mut canvas = Canvas::new(w, h, &mut pixels).ok_or(Notice::CaptureFailed)?;
    let whole = Rect::new(0., 0., w as f32, h as f32);
    canvas.outline(whole, radius, 1.2 * scale, WHITE, 0.3);
    let mut texts = std::mem::take(hot.texts);
    let mut brush = Brush {
        canvas,
        texts: &mut texts,
        origin: Point {
            x: r.left,
            y: r.top,
        },
        scale,
    };
    let painted = paint(&mut brush, hot);
    *hot.texts = texts;
    painted?;
    rounded(&mut pixels, (w, h), radius)?;
    let row = (area.width() * 4) as usize;
    let from = (r.top - area.top) as usize * row + (r.left - area.left) as usize * 4;
    for (out, line) in out[from..].chunks_mut(row).zip(pixels.chunks(w * 4)) {
        out[..w * 4].copy_from_slice(line);
    }
    Ok(())
}

fn paint_icon(b: &mut Brush, which: Icon, at: Rect, alpha: f32, off: bool) {
    icon(&mut b.canvas, which, at, WHITE, alpha);
    if off {
        icon(&mut b.canvas, Icon::Slash, at, WHITE, (alpha * 2.).min(0.9));
    }
}

fn paint_key(b: &mut Brush, key: Key, place: DesktopRect, hot: &Hot) -> Result<(), Notice> {
    let s = b.scale;
    let slot = b.rect(place);
    let middle = slot.center().1;
    let side = match key.shape {
        Shape::Source(..) | Shape::Chevron => slot.w - 2. * s,
        Shape::Icon(_) | Shape::Color(_) => 34. * s,
    };
    let left = slot.center().0 - side / 2.;
    let back = Rect::new(left, middle - 17. * s, side, 34. * s);
    let radius = 10. * s;
    match key.shape {
        // These open something, and do not say what is selected.
        Shape::Chevron | Shape::Color(_) if key.lit => b.canvas.fill(back, radius, WHITE, 0.22),
        _ if key.lit => b.canvas.button(back, radius, ACCENT, s),
        _ => (),
    }
    if key.enabled && hot.over(key.button) {
        let down = hot.pressed.is_some();
        let (color, alpha) = match (key.danger, down) {
            (true, false) => (DANGER, 0.95),
            (true, true) => (DANGER, 0.7),
            (_, false) => (WHITE, 0.16),
            (_, true) => (WHITE, 0.28),
        };
        b.canvas.fill(back, radius, color, alpha);
    }
    let alpha = match (key.enabled, key.off) {
        (false, _) => 0.35,
        (_, true) => 0.5,
        _ => 1.,
    };
    match key.shape {
        Shape::Icon(which) => {
            let at = b.square(place, 20.);
            paint_icon(b, which, at, alpha, key.off);
        }
        Shape::Source(which, _) => {
            let at = Rect::new(slot.x + 11. * s, middle - 10. * s, 20. * s, 20. * s);
            paint_icon(b, which, at, alpha, key.off);
        }
        Shape::Chevron => {
            let at = b.square(place, 15.);
            paint_icon(b, Icon::Chevron, at, 0.9, false);
        }
        Shape::Color(Color { r, g, b: blue }) => {
            b.canvas
                .knob((slot.center().0, middle), 9.5 * s, Some([r, g, blue]), s);
            if !key.enabled {
                b.canvas.fill(back, radius, behind(), 0.6);
            }
        }
    }
    Ok(())
}

fn paint_piece(b: &mut Brush, piece: &Piece, place: DesktopRect, hot: &Hot) -> Result<(), Notice> {
    let s = b.scale;
    let r = b.rect(place);
    match piece {
        Piece::Space(_) => (),
        Piece::Rule => b.rule(place),
        Piece::Grip => b.grip(place),
        Piece::Key(key) => paint_key(b, *key, place, hot)?,
        Piece::Text { dot, text, .. } => {
            let mut left = r.x + 8. * s;
            if let Some(color) = dot {
                let side = DOT as f32 * s;
                let at = Rect::new(left, r.center().1 - side / 2., side, side);
                b.canvas.fill(at, 99., *color, 1.);
                left += (DOT + GAP) as f32 * s;
            }
            let at = Rect::new(left, r.y, 0., r.h);
            b.text_from(at, text, FONT as f32, false, (WHITE, 1.))?;
        }
        Piece::Told(text, _) => {
            let at = Rect::new(r.x + 16. * s, r.y, 0., r.h);
            b.text_from(at, text, FONT as f32, false, (WHITE, 1.))?;
        }
        Piece::Tab {
            button,
            text,
            chosen,
            enabled,
            ..
        } => {
            let at = Rect::new(r.x + s, r.center().1 - 15. * s, r.w - 2. * s, 30. * s);
            let alpha = if *enabled { 1. } else { 0.4 };
            let over = *enabled && hot.over(*button);
            paint_option(b, at, text, 13., *chosen, over, alpha)?;
        }
        Piece::Pill {
            button,
            name,
            strong,
            enabled,
            ..
        } => {
            let pill = Rect::new(r.x, r.center().1 - 18. * s, r.w, 36. * s);
            paint_pill(b, pill, name, (*strong, *enabled), (*button, hot))?;
        }
    }
    Ok(())
}

/// One of several: the one that is chosen lies on a plate and is bold.
fn paint_option(
    b: &mut Brush,
    r: Rect,
    text: &str,
    size: f32,
    chosen: bool,
    over: bool,
    alpha: f32,
) -> Result<(), Notice> {
    let s = b.scale;
    let radius = 9. * s;
    let back = match (chosen, over) {
        (true, _) => 0.26,
        (_, true) => 0.14,
        _ => 0.,
    };
    if back > 0. {
        b.canvas.fill(r, radius, WHITE, back * alpha);
    }
    if chosen {
        b.canvas.outline(r, radius, 1.2 * s, WHITE, 0.5 * alpha);
    }
    let strength = if chosen { 1. } else { 0.75 };
    b.text(r, text, size, chosen, strength * alpha)
}

fn paint_pill(
    b: &mut Brush,
    pill: Rect,
    name: &str,
    (strong, enabled): (bool, bool),
    (button, hot): (Button, &Hot),
) -> Result<(), Notice> {
    let s = b.scale;
    let radius = pill.h / 2.;
    match (strong, enabled) {
        (true, true) => b.canvas.button(pill, radius, ACCENT, s),
        (_, true) => b.canvas.fill(pill, radius, WHITE, 0.14),
        (_, false) => b.canvas.fill(pill, radius, WHITE, 0.06),
    }
    if enabled && hot.over(button) {
        match hot.pressed {
            Some(_) => b.canvas.fill(pill, radius, [0; 3], 0.2),
            None => b.canvas.outline(pill, radius, 1.6 * s, WHITE, 0.75),
        }
    }
    let alpha = if enabled { 1. } else { 0.4 };
    // The bold letters of Windows run together at this size.
    b.text(pill, name, FONT as f32, false, alpha)
}
