//! The program's windows drawn over a backdrop of this example's own, for looking at the glass (`docs/09-glass`): made-up
//! contents, no hotkey, no tray, no data folder, no clipboard. A picture taken of the rectangle printed shows nothing
//! else of the desktop.
//!
//! `cargo run -p ft-launcher-win --example glass_gallery -- <input|pins|gauges|panel|form|menu|page|rings|history|centre|manage|store|shown>
//! <light|dark> [solid|contrast] [en] [<seconds>]`. It takes no focus and ends by itself after the seconds given (20 at first);
//! `en` is the program in English.
//! `pins` is what the empty input box shows, pinned icons over the entries used last; `plain` or `focus` in another look of
//! theirs than the tray. `gauges` is the empty input row with what plug-ins show at its end; `pictures=<folder>` gives their icons (`<n>.png`, from 0),
//! `halo` puts light around some, `glow` lets three say, each louder than the one before, that something is over soon; `glow=<look>` in another look
//! than stripes: `crumble`, `dust`, `count` or `fuse`.
//! `renewal` is the input window while an update goes in: the offer, how far it is, and what says that it is in, one after
//! the other (`RENEWAL` tells when); `renewal=plugins` is the same for plug-ins alone.
//! `rings` is a large panel with what fills a drive, as rings and as a list, `busy` while it is counted; `open` goes into a folder of it and
//! back again and again, and `many` has as many slices as there may be; `chosen` marks one.
//! `store` is the program's own pages of the plug-ins over a made-up store, to be clicked, 我的扩展 first; `small` gives them
//! the smallest window, `pictures=<folder>` their pictures (`<id>.png`, `<id>-1.png`) and texts (`<id>.json`), and `shop`, `open=<plug-in>`,
//! `choose=<plug-in>`, `press=<row>`, `shot=<n>`, `search=<text>`, `done=<plug-in>`, `failed=<plug-in>` or
//! `busy=<plug-in>` how they start; a plug-in is told by its id or its place in the list, from 0. `settings=<file>` gives the
//! Roon one that page of settings of its own (`ft_plugin_core::settings::Page` as JSON); `click=<n>` and
//! `choice=<n>:<option>` do something on it.
//! `shown <light|dark> tree=<file>` is a plug-in's panel out of a file, over a quiet backdrop: for the pictures in the
//! store. The file has `chip`, `typed`, `tree` as the plug-in sent it, and `pictures`: what the tree calls each, and its file.
//! `icon=<file>` is the plug-in's own, for the foot of the window.

use std::rc::Rc;
use std::time::Duration;

use ft_plugin_core::protocol::{Glow, GlowLook, Level, Ring};
use ft_plugin_core::ui::{Action, Kind, ListRow, Node, Rings, RowButton, Slice, TextStyle, Tile, TileState, Tree, ESC, HUES, MAX_SLICES, WHOLE};
use ft_prefs_core::palette::{Look, Palette, Shade, System, SystemColours};
use ft_prefs_core::prefs::{Accent, PinLook, Preset, ThemeMode};
use ft_ui::gpui::{
    self, div, linear_color_stop, linear_gradient, point, prelude::*, px, rgb, size, App, Bounds,
    Context, Render, Window, WindowBounds, WindowKind, WindowOptions,
};
use ft_ui::footer::{self, Footer};
use ft_ui::gauge::Gauge;
use ft_ui::listing::Extent;
use ft_ui::picture::Picture;
use ft_ui::plugin_panel::{Notice, PanelScene};
use ft_ui::{centre, history_window as history, input_window as input, plugin_panel, theme};
use windows::core::{w, HSTRING};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE,
    DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
};
use windows::Win32::UI::HiDpi::{
    GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, GetClientRect, GetWindowRect, SetWindowPos, HWND_TOPMOST, SWP_NOACTIVATE, SWP_SHOWWINDOW,
};

/// The backdrop's title, by which its native window is found: this process's own, whatever else runs the example.
fn backdrop_title() -> String {
    format!("FinalTools glass gallery backdrop {}", std::process::id())
}
/// Its place and size in logical units.
const PLACE: (f32, f32) = (60.0, 40.0);
const SIZE: (f32, f32) = (1152.0, 732.0);
/// How wide the input window is.
const WIDTH: f32 = ft_common::placement::LAUNCHER_SURFACE.width_dip as f32;
/// The part of it that a store's picture of a panel is: the first of these with room for the panel, or the last.
const SHOWN: [(f32, f32); 2] = [(920.0, 575.0), (1040.0, 650.0)];
/// The part for a large panel, which has its size whatever is on it.
const SHOWN_LARGE: (f32, f32) = (1120.0, 700.0);
/// That size, as the program's (`LARGE_PANEL_SURFACE`).
const LARGE: (f32, f32) = centre::DEFAULT_SIZE;
/// What is left free above and below the panel there.
const FREE: f32 = 28.0;
/// Its outermost strip, left out of the rectangle printed: the system keeps an unseen frame and round corners there.
const EDGE: f32 = 16.0;

/// Strong colours, edges and small text: what a see-through window is hardest to read over.
struct Backdrop {
    /// Nothing but soft colours, dark ones or light ones.
    quiet: Option<bool>,
}

impl Render for Backdrop {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        if let Some(dark) = self.quiet {
            let (a, b) = if dark {
                (0x1E2433, 0x3A3350)
            } else {
                (0xCFE0F5, 0xF3E3DA)
            };
            return div().size_full().bg(linear_gradient(
                135.0,
                linear_color_stop(rgb(a), 0.0),
                linear_color_stop(rgb(b), 1.0),
            ));
        }
        let disc = |x: f32, y: f32, side: f32, a: u32, b: u32| {
            div()
                .absolute()
                .left(px(x))
                .top(px(y))
                .size(px(side))
                .rounded_full()
                .bg(linear_gradient(
                    145.0,
                    linear_color_stop(rgb(a), 0.0),
                    linear_color_stop(rgb(b), 1.0),
                ))
        };
        div()
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(linear_gradient(
                135.0,
                linear_color_stop(rgb(0x1B3A8F), 0.0),
                linear_color_stop(rgb(0xF2B5D4), 1.0),
            ))
            .child(disc(-90.0, -60.0, 420.0, 0x35D0BA, 0x1557C0))
            .child(disc(560.0, 40.0, 380.0, 0xFFB347, 0xE8436E))
            .child(disc(250.0, 380.0, 460.0, 0x7B4DFF, 0x22C1F1))
            .child(
                div()
                    .absolute()
                    .left(px(0.0))
                    .top(px(300.0))
                    .w_full()
                    .h(px(70.0))
                    .bg(gpui::white()),
            )
            .child(
                div()
                    .absolute()
                    .left(px(0.0))
                    .top(px(400.0))
                    .w_full()
                    .h(px(46.0))
                    .bg(gpui::black()),
            )
            .child(
                div()
                    .absolute()
                    .left(px(24.0))
                    .top(px(312.0))
                    .text_size(px(30.0))
                    .text_color(gpui::black())
                    .child("FinalTools 液态玻璃 The quick brown fox jumps over the lazy dog"),
            )
    }
}

/// A plain rounded picture in one colour, where the program shows a program's icon.
fn icon(colour: u32) -> Option<Picture> {
    const SIDE: u32 = 64;
    let inside = |x: u32, y: u32| {
        let far = |v: u32| (v as f32 - 31.5).abs() - 16.0;
        let (dx, dy) = (far(x).max(0.0), far(y).max(0.0));
        dx * dx + dy * dy <= 256.0
    };
    let [_, r, g, b] = colour.to_be_bytes();
    let pixels: Vec<u8> = (0..SIDE * SIDE)
        .flat_map(|i| {
            if inside(i % SIDE, i / SIDE) {
                [b, g, r, 255]
            } else {
                [0; 4]
            }
        })
        .collect();
    Picture::from_premultiplied_bgra(SIDE, SIDE, &pixels)
}

fn marked(text: &str, marks: &[u32]) -> input::Marked {
    input::Marked {
        text: text.into(),
        marks: marks.to_vec(),
    }
}

struct Input {
    panel: Option<PanelScene>,
    chip: String,
    /// The plug-in's, at the foot.
    icon: Option<Picture>,
    /// What is typed may have line breaks.
    lines: bool,
}

/// A panel out of a file, with the name on its chip, and what is typed over it.
fn told(file: &str, icon: Option<&str>) -> (Input, String) {
    let read = |path: &std::path::Path| std::fs::read(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let file = std::path::Path::new(file);
    let mut told: serde_json::Value = serde_json::from_slice(&read(file)).expect("a panel");
    let text = |of: &serde_json::Value| of.as_str().expect("a text").to_string();
    let picture = |told: &serde_json::Value| {
        let bytes = read(&file.with_file_name(text(&told[1])));
        let shown = Picture::from_sent(&bytes).expect("a picture");
        (serde_json::from_value(told[0].clone()).expect("which it is"), shown)
    };
    let pictures = told["pictures"].as_array().expect("pictures").iter().map(picture).collect();
    let tree = serde_json::from_value(told["tree"].take()).expect("a tree");
    let panel = PanelScene {
        tree: Rc::new(tree),
        pictures,
        notice: None,
        wide: WIDTH,
        room: (told["large"] == true).then_some(LARGE.1 - input::INPUT_HEIGHT - footer::HEIGHT),
        least: 0.0,
    };
    let input = Input {
        panel: Some(panel),
        chip: text(&told["chip"]),
        icon: icon.map(|file| Picture::from_sent(&read(std::path::Path::new(file))).expect("an icon")),
        lines: told["lines"] == true,
    };
    (input, text(&told["typed"]))
}

impl input::InputHost for Input {
    fn scene(&self, _: i32, _: i32, _: f32) -> input::Scene {
        if self.panel.is_some() {
            return input::Scene {
                chip: Some(self.chip.clone()),
                chip_close: true,
                panel: self.panel.clone(),
                takes_lines: self.lines,
                footer: Footer { plugin: Some((self.chip.clone(), self.icon.clone().or_else(|| icon(0x8E8EF0)))), back: true, ..Default::default() },
                ..Default::default()
            };
        }
        let row =
            |selected, name, second: Option<&str>, flag: Option<&str>, colour: Option<u32>| {
                input::Line::Row {
                    selected,
                    name,
                    second: second.map(input::Marked::plain),
                    flag: flag.map(Into::into),
                    icon: colour.and_then(icon),
                    pinned: false,
                }
            };
        let lines = vec![
            input::Line::Header("应用".into()),
            row(
                true,
                marked("记事本", &[0, 1]),
                Some("Notepad"),
                None,
                Some(0x3B82F6),
            ),
            row(
                false,
                marked("记录仪", &[0]),
                Some(r"C:\Tools\recorder.exe"),
                None,
                Some(0xEF6C4D),
            ),
            row(
                false,
                marked("日记模板", &[1]),
                None,
                Some("（目标不存在）"),
                None,
            ),
            input::Line::Header("动作".into()),
            input::Line::Action {
                selected: false,
                name: marked("打开记录文件夹", &[2]),
                second: Some(input::Marked::plain("最近使用")),
                glyph: '\u{E8B7}',
                pinned: true,
            },
            input::Line::Action {
                selected: false,
                name: input::Marked::plain("锁屏"),
                second: None,
                glyph: '\u{E72E}',
                pinned: false,
            },
        ];
        // The lines the bar is for: the seven shown of a longer list.
        let extent = Extent {
            top: 2,
            shown: lines.len(),
            total: 14,
        };
        input::Scene {
            lines,
            extent,
            chip: Some("3 个文件".into()),
            hint: Some(("Ctrl+Enter", "问 Gemini".into())),
            footer: opens(),
            ..Default::default()
        }
    }

    fn event(&self, _: input::InputEvent) {}

    fn clipboard_offers_files(&self) -> bool {
        false
    }

    fn logo(&self, side_px: u32) -> Option<Picture> {
        let (pixels, side) = ft_launcher_win::logo::for_side(side_px);
        Picture::from_premultiplied_bgra(side, side, pixels)
    }
}

thread_local! {
    static TICKED: std::cell::RefCell<Option<input::InputHandle>> = const { std::cell::RefCell::new(None) };
}

/// When each part of `renewal` begins, in seconds: the plug-ins, the program's file, the restart, the end, and a failure.
const RENEWAL: [f32; 5] = [2.5, 4.0, 6.0, 7.2, 15.0];

/// The input window while an update goes in: of the program and of plug-ins, or of plug-ins alone.
struct Renewed(Input, std::time::Instant, bool);

impl input::InputHost for Renewed {
    fn scene(&self, a: i32, b: i32, c: f32) -> input::Scene {
        use footer::Renewal::*;
        use ft_update_core::text;
        let at = self.1.elapsed().as_secs_f32();
        let [plugins, file, restart, end, fails] = if self.2 { [RENEWAL[0], RENEWAL[1], RENEWAL[1], RENEWAL[1], RENEWAL[4]] } else { RENEWAL };
        let mut scene = self.0.scene(a, b, c);
        scene.footer.renewal = Some(if at < plugins {
            let (verb, what) = if self.2 { (text::UPDATE, "2 个扩展") } else { (text::UPDATE_RESTARTS, "0.14.0 + 2 个扩展") };
            Offer { verb: verb.to_string(), what: what.into(), restarts: !self.2 }
        } else if at < restart {
            let part = Some((at - plugins) / (restart - plugins));
            Under { says: if at < file { "更新 2 个扩展".into() } else { text::FETCHING.to_string() }, part }
        } else if at < end {
            Under { says: text::RESTARTING.to_string(), part: None }
        } else if at < fails {
            scene.fresh = Some(at - end).filter(|at| *at < footer::TELLS);
            Done { says: if self.2 { "已更新 2 个扩展".into() } else { text::updated_to("0.14.0") }, at: at - end }
        } else {
            Failed { says: text::FAILED.to_string(), verb: Some(text::AGAIN.to_string()), why: "下载失败，请检查网络后重试。".into() }
        });
        scene
    }

    fn event(&self, _: input::InputEvent) {}

    fn clipboard_offers_files(&self) -> bool {
        false
    }

    fn logo(&self, side_px: u32) -> Option<Picture> {
        self.0.logo(side_px)
    }
}

/// The bar's right end over an entry.
fn opens() -> Footer {
    Footer { enter: Some("打开".into()), more: true, ..Default::default() }
}

/// The empty input box with pinned icons, in this look.
struct Pins(PinLook);

impl Pins {
    const COLOURS: [u32; 8] = [0x3B82F6, 0xEF6C4D, 0x35B37E, 0xD97757, 0x8E8EF0, 0x4285F4, 0x9AA0AA, 0xE0A030];

    fn lines(&self) -> Vec<input::Line> {
        let pin = |n: usize, name: &str, selected: bool| input::Pin {
            key: n.to_string(),
            selected,
            name: name.into(),
            detail: None,
            face: input::Face::Icon(icon(Self::COLOURS[n % Self::COLOURS.len()])),
            gone: false,
        };
        let names = ["终端", "记事本", "图片工具", "音量", "计算器", "浏览器", "日历", "邮件"];
        let icons = names.iter().enumerate().map(|(n, name)| pin(n, name, n == 2)).collect();
        let mut lines = vec![input::Line::Pins { from: 0, across: names.len(), icons, first: true, last: true }];
        lines.push(input::Line::Header("最近".into()));
        let recent = ["资源管理器", "画图", "设置", "一个名字特别长长长长长长长长长长长长长长的程序", "命令提示符"];
        if self.0 == PinLook::Plain {
            let cells: Vec<_> = recent.iter().enumerate().map(|(n, name)| pin(n + 8, name, false)).collect();
            lines.extend(cells.chunks(2).map(|c| input::Line::Cells { columns: 2, cells: c.to_vec() }));
        } else {
            lines.extend(recent.iter().enumerate().map(|(n, name)| input::Line::Row {
                selected: false,
                name: input::Marked::plain(*name),
                second: None,
                flag: None,
                icon: icon(Self::COLOURS[n]),
                pinned: false,
            }));
        }
        lines
    }
}

impl input::InputHost for Pins {
    fn scene(&self, _: i32, _: i32, _: f32) -> input::Scene {
        let lines = self.lines();
        let extent = Extent { top: 0, shown: lines.len(), total: lines.len() };
        input::Scene { lines, extent, pin_look: self.0, footer: opens(), ..Default::default() }
    }

    fn event(&self, _: input::InputEvent) {}

    fn clipboard_offers_files(&self) -> bool {
        false
    }

    fn logo(&self, side_px: u32) -> Option<Picture> {
        let (pixels, side) = ft_launcher_win::logo::for_side(side_px);
        Picture::from_premultiplied_bgra(side, side, pixels)
    }
}

/// The empty input row with gauges at its end: these icons, or plain ones.
struct Gauges(Vec<Option<Picture>>, Option<GlowLook>, bool);

impl input::InputHost for Gauges {
    fn scene(&self, _: i32, _: i32, _: f32) -> input::Scene {
        let rings: [&[(u8, Level)]; 6] = [
            &[(76, Level::Info), (12, Level::Error)],
            &[(62, Level::Info), (91, Level::Info)],
            &[(84, Level::Info)],
            &[(81, Level::Info), (93, Level::Info)],
            &[(56, Level::Info), (34, Level::Warning)],
            &[(72, Level::Info), (48, Level::Warning), (90, Level::Info)],
        ];
        // Where they would be if all was used evenly, near the top for some.
        let marks = [Some(98), Some(52), Some(3), Some(100), None, Some(65)];
        let gauges = rings.iter().zip(&self.0).enumerate().map(|(k, (rings, icon))| Gauge {
            plugin: "made-up".into(),
            icon: icon.clone(),
            rings: rings.iter().map(|&(value, level)| Ring { value, level, mark: marks[k] }).collect(),
            text: "本周剩 76%".into(),
            badge: ["Yo", "", "", "Na"].get(k).filter(|_| self.1.is_some() || self.2).map_or(String::new(), |b| (*b).into()),
            halo: [Some(Level::Error), None, None, Some(Level::Info), None, Some(Level::Error)][k].filter(|_| self.2),
            glow: self.1.filter(|_| (2..5).contains(&k)).map(|look| Glow { step: k as u8 - 1, left: [65, 41, 19][k - 2], of: 72, look }),
            ..Default::default()
        });
        let stickers = Some(ft_ui::gauge::Stickers { count: 3, text: "3 张贴图，点击管理".into() });
        input::Scene { gauges: gauges.collect(), stickers, ..Default::default() }
    }

    fn event(&self, _: input::InputEvent) {}

    fn clipboard_offers_files(&self) -> bool {
        false
    }

    fn logo(&self, side_px: u32) -> Option<Picture> {
        let (pixels, side) = ft_launcher_win::logo::for_side(side_px);
        Picture::from_premultiplied_bgra(side, side, pixels)
    }
}

fn panel() -> PanelScene {
    let node = |id: &str, kind| Node {
        id: id.into(),
        kind,
    };
    let button = |id: &str, label: &str, enabled| {
        node(
            id,
            Kind::Button {
                label: label.into(),
                enabled,
                strong: false,
            },
        )
    };
    let row = |id: &str, title: &str, right: &str| ListRow {
        id: id.into(),
        icon: None,
        title: title.into(),
        subtitle: "2400 × 1600".into(),
        right: right.into(),
        buttons: vec![RowButton {
            id: "open".into(),
            label: "打开".into(),
        }],
    };
    let children = vec![
        node(
            "title",
            Kind::Text {
                text: "压缩图片".into(),
                style: TextStyle::Title,
            },
        ),
        node(
            "zone",
            Kind::DropZone {
                label: "把图片拖到这里".into(),
                accept: Vec::new(),
                multiple: true,
                slim: true,
            },
        ),
        node(
            "name",
            Kind::TextField {
                value: String::new(),
                placeholder: "输出文件夹".into(),
                masked: false,
            },
        ),
        node(
            "list",
            Kind::List {
                rows: vec![
                    row("a", "海边.png", "1.8 MB"),
                    row("b", "山顶.png", "2.4 MB"),
                ],
            },
        ),
        node(
            "shape",
            Kind::Choice {
                label: "格式".into(),
                options: ["PNG", "JPG", "WebP"]
                    .map(|name| RowButton {
                        id: name.into(),
                        label: name.into(),
                    })
                    .to_vec(),
                chosen: "JPG".into(),
                enabled: true,
                arrows: false,
            },
        ),
        node(
            "gallery",
            Kind::Gallery {
                tiles: [
                    ("one", "正在压缩", TileState::Busy),
                    ("two", "海边.png", TileState::Ready),
                    ("three", "读不出来", TileState::Failed),
                ]
                .map(|(id, label, state)| Tile {
                    id: id.into(),
                    picture: None,
                    label: label.into(),
                    state,
                })
                .to_vec(),
                columns: 4,
                chosen: "two".into(),
            },
        ),
        node("bar", Kind::Progress { value: Some(0.62) }),
        node(
            "slider",
            Kind::Slider {
                value: 40,
                min: 0,
                max: 100,
                step: 1,
                shown: true,
                unit: "%".into(),
                enabled: true,
                sounds: Some(70),
                muted: false,
            },
        ),
        node(
            "row",
            Kind::Row {
                children: vec![button("go", "开始", true), button("stop", "停止", false)],
            },
        ),
    ];
    PanelScene {
        tree: Rc::new(Tree {
            root: node("root", Kind::Column { children }),
        }),
        pictures: Vec::new(),
        wide: WIDTH,
        room: None,
        least: 0.0,
        notice: Some(Notice {
            text: "一张图片读不出来，已跳过".into(),
            level: ft_plugin_core::protocol::Level::Warning,
        }),
    }
}

/// A folder made up here: its name, how many GB it has by itself, and the folders in it.
struct Folder(&'static str, f64, &'static [Folder]);

impl Folder {
    fn size(&self) -> f64 {
        self.1 + self.2.iter().map(Folder::size).sum::<f64>()
    }

    fn within(&self) -> Vec<&Folder> {
        let mut within: Vec<&Folder> = self.2.iter().collect();
        within.sort_by(|a, b| b.size().total_cmp(&a.size()));
        within
    }
}

/// What of a folder is too small to be named is one slice, and so is what it has beside its folders.
const LEAST_SHARE: f64 = 0.0025;

#[rustfmt::skip]
const DRIVE: Folder = Folder("系统盘 (C:)", 21.0, &[
    Folder("用户", 2.1, &[
        Folder("小林", 6.4, &[
            Folder("Videos", 12.0, &[Folder("2026 旅行", 61.0, &[]), Folder("录屏", 38.0, &[]), Folder("剪辑素材", 27.0, &[]), Folder("Captures", 9.0, &[])]),
            Folder("AppData", 1.0, &[Folder("Local", 14.0, &[Folder("Packages", 13.0, &[]), Folder("Docker", 31.0, &[]), Folder("Temp", 8.0, &[]), Folder("npm-cache", 5.0, &[]), Folder("Google", 6.0, &[])]), Folder("Roaming", 21.0, &[]), Folder("LocalLow", 5.0, &[])]),
            Folder("dev", 3.0, &[Folder("node_modules", 34.0, &[]), Folder("target", 29.0, &[]), Folder("models", 18.0, &[]), Folder("vendor", 4.0, &[])]),
            Folder("Documents", 7.0, &[Folder("微信文件", 22.0, &[]), Folder("论文", 6.0, &[]), Folder("扫描件", 4.0, &[])]),
            Folder("Pictures", 5.0, &[Folder("相机", 19.0, &[]), Folder("壁纸", 3.0, &[]), Folder("截图", 4.0, &[])]),
            Folder("Downloads", 18.0, &[Folder("安装包", 11.0, &[]), Folder("字体", 3.0, &[])]),
            Folder(".cargo", 2.0, &[Folder("registry", 8.0, &[]), Folder("bin", 1.0, &[])]),
            Folder("OneDrive", 9.0, &[]),
        ]),
        Folder("公用", 3.0, &[Folder("公用视频", 5.0, &[])]),
        Folder("工作", 4.0, &[Folder("设计稿", 17.0, &[]), Folder("合同", 5.0, &[])]),
    ]),
    Folder("Games", 1.0, &[
        Folder("Steam", 4.0, &[Folder("steamapps", 3.0, &[Folder("common", 88.0, &[]), Folder("workshop", 14.0, &[]), Folder("shadercache", 7.0, &[])])]),
        Folder("Epic", 6.0, &[Folder("Launcher", 3.0, &[]), Folder("Library", 21.0, &[])]),
        Folder("GOG", 3.0, &[Folder("Witcher 3", 26.0, &[Folder("content", 9.0, &[])]), Folder("Stardew Valley", 2.0, &[])]),
    ]),
    Folder("Windows", 6.0, &[
        Folder("WinSxS", 12.0, &[]),
        Folder("System32", 9.0, &[Folder("DriverStore", 7.0, &[]), Folder("config", 2.4, &[])]),
        Folder("Installer", 8.0, &[]),
        Folder("SoftwareDistribution", 1.0, &[Folder("Download", 5.0, &[])]),
        Folder("assembly", 4.0, &[]),
    ]),
    Folder("Program Files", 2.0, &[
        Folder("Adobe", 3.0, &[Folder("Premiere Pro", 9.0, &[]), Folder("Photoshop", 6.0, &[]), Folder("After Effects", 7.0, &[])]),
        Folder("JetBrains", 8.0, &[]),
        Folder("Blender", 4.0, &[Folder("datafiles", 3.0, &[])]),
        Folder("Microsoft Office", 5.0, &[]),
        Folder("NVIDIA", 4.0, &[]),
        Folder("WindowsApps", 11.0, &[]),
    ]),
    Folder("Program Files (x86)", 5.0, &[Folder("Microsoft Visual Studio", 3.0, &[Folder("2022", 13.0, &[]), Folder("Shared", 4.0, &[])]), Folder("Windows Kits", 9.0, &[]), Folder("Tencent", 4.0, &[])]),
    Folder("ProgramData", 4.0, &[Folder("Package Cache", 9.0, &[]), Folder("Docker", 9.0, &[]), Folder("chocolatey", 4.0, &[]), Folder("Microsoft", 6.0, &[Folder("Windows Defender", 3.0, &[])])]),
    Folder("Recovery", 14.0, &[]),
    Folder("pagefile.sys", 19.0, &[]),
]);

fn gigabytes(size: f64) -> String {
    if size >= 100.0 { format!("{size:.0} GB") } else { format!("{size:.1} GB") }
}

/// The slices of what is in `folder`, whose own slice is at `within`.
fn slices(folder: &Folder, path: &str, within: Option<u32>, (whole, hue, deep): (f64, Option<u8>, usize), out: &mut Vec<Slice>) {
    let share = |size: f64| (size / whole * f64::from(WHOLE)) as u32;
    let mut small = folder.1;
    for (k, f) in folder.within().into_iter().enumerate() {
        if f.size() / whole < LEAST_SHARE {
            small += f.size();
            continue;
        }
        let (id, hue) = (format!("{path}-{k}"), hue.unwrap_or(k as u8 % HUES));
        out.push(Slice { id: id.clone(), within, share: share(f.size()), label: f.0.into(), value: gigabytes(f.size()), hue, rest: false });
        if deep > 1 {
            slices(f, &id, Some(out.len() as u32 - 1), (whole, Some(hue), deep - 1), out);
        }
    }
    if !folder.2.is_empty() && small / whole >= LEAST_SHARE {
        out.push(Slice { id: format!("{path}-rest"), within, share: share(small), label: "其他文件".into(), value: gigabytes(small), hue: 0, rest: true });
    }
}

/// What fills a made-up drive, or the first folder of it.
fn drive(opened: bool, busy: bool, many: bool, chosen: bool) -> PanelScene {
    let first = DRIVE.within()[0];
    let (folder, path) = if opened { (first, "d-0") } else { (&DRIVE, "d") };
    let mut all = Vec::new();
    slices(folder, path, None, (folder.size(), None, 4), &mut all);
    if many {
        // Four rings of as many each.
        let ring = MAX_SLICES / 4;
        let of = |i: usize| Slice { id: format!("m{}", if opened { i / ring * ring + (i + ring / 3) % ring } else { i }), within: i.checked_sub(ring).map(|w| w as u32), share: WHOLE / ring as u32, label: format!("node_modules {i}"), value: "1.2 GB".into(), hue: (i % ring / 19) as u8 % HUES, rest: i % 7 == 6 };
        all = (0..4 * ring).map(of).collect();
    }
    let row = |s: &Slice| ListRow { id: s.id.clone(), icon: None, title: s.label.clone(), subtitle: format!("{:.0}%", f64::from(s.share) / f64::from(WHOLE) * 100.0), right: s.value.clone(), buttons: Vec::new() };
    let rows = all.iter().filter(|s| s.within.is_none()).map(row).collect();
    let second = all.iter().filter(|s| s.within.is_none() && !s.rest).nth(1).map_or(String::new(), |s| s.id.clone());
    let rings = Rings { title: folder.0.into(), value: gigabytes(folder.size()), note: if opened { "118,204 个文件" } else { "共 1.86 TB" }.into(), slices: all, back: opened, busy, list: "folders".into(), chosen: if chosen { second } else { String::new() } };
    let node = |id: &str, kind| Node { id: id.into(), kind };
    let mut beside = vec![node("rings", Kind::Rings(Box::new(rings)))];
    if opened {
        let up = Action { id: "up".into(), label: "上一级".into(), shortcut: ESC.into(), enabled: true, danger: false };
        beside.push(node("actions", Kind::Actions { actions: vec![up] }));
    }
    let children = vec![node("folders", Kind::List { rows }), node("beside", Kind::Column { children: beside })];
    PanelScene {
        tree: Rc::new(Tree { root: node("root", Kind::Row { children }) }),
        pictures: Vec::new(),
        notice: None,
        wide: WIDTH,
        room: Some(LARGE.1 - input::INPUT_HEIGHT - footer::HEIGHT),
        least: 0.0,
    }
}

/// The drive, gone into and back every two seconds.
struct Drive {
    input: Input,
    since: std::time::Instant,
    busy: bool,
    many: bool,
    chosen: bool,
    goes: bool,
}

impl input::InputHost for Drive {
    fn scene(&self, a: i32, b: i32, c: f32) -> input::Scene {
        let opened = self.goes && self.since.elapsed().as_secs() / 2 % 2 == 1;
        let panel = if self.goes { Some(drive(opened, self.busy, self.many, self.chosen)) } else { self.input.panel.clone() };
        input::Scene { panel, ..self.input.scene(a, b, c) }
    }

    fn event(&self, _: input::InputEvent) {}

    fn clipboard_offers_files(&self) -> bool {
        false
    }

    fn logo(&self, side_px: u32) -> Option<Picture> {
        self.input.logo(side_px)
    }
}

/// A form with its actions, or a page of text.
fn parts(page: bool) -> PanelScene {
    let node = |id: &str, kind| Node {
        id: id.into(),
        kind,
    };
    let toggle = |id: &str, label: &str, on, check, enabled| {
        node(
            id,
            Kind::Toggle {
                label: label.into(),
                on,
                check,
                enabled,
            },
        )
    };
    let select = |id: &str, label: &str, chosen: &str| {
        node(
            id,
            Kind::Select {
                label: label.into(),
                options: ["简体中文", "繁體中文", "English", "日本語"]
                    .map(|name| RowButton {
                        id: name.into(),
                        label: name.into(),
                    })
                    .to_vec(),
                chosen: chosen.into(),
                placeholder: "选一种语言".into(),
                enabled: true,
            },
        )
    };
    let action = |id: &str, label: &str, shortcut: &str, enabled, danger| Action {
        id: id.into(),
        label: label.into(),
        shortcut: shortcut.into(),
        enabled,
        danger,
    };
    let form = || {
        vec![
            node(
                "note",
                Kind::TextArea {
                    value: "第一行\n第二行写得长一些，长到这一行放不下，就会自己折到下面一行去，和平常的输入框一样。\n第三行\n第四行".into(),
                    placeholder: "写点什么".into(),
                    lines: 4,
                },
            ),
            node(
                "languages",
                Kind::Row {
                    children: vec![select("from", "从", "简体中文"), select("to", "到", "")],
                },
            ),
            toggle("speak", "翻译后朗读", true, false, true),
            toggle("history", "保存到历史", false, false, true),
            toggle("off", "离线翻译（还没有下载）", true, false, false),
            toggle("agree", "我知道文字会送到翻译服务", true, true, true),
            toggle("later", "以后不再提醒", false, true, true),
        ]
    };
    let text = "# 今天的天气\n**多云**，*傍晚有雨*，出门带伞。详细的在 [天气网站](https://example.com/weather)。\n\n## 注意\n- 气温 `18 °C` 到 `24 °C`\n  - 早晚温差大，多带一件外套，尤其是要在外面待到晚上的时候\n1. 先看地铁有没有停运\n2. 再决定几点走\n\n> 数据每小时更新一次。\n\n```\ncurl https://example.com/weather?city=上海\n```\n---\n### 来源\n由扩展整理。";
    let mut children = if page {
        vec![node("text", Kind::Document { text: text.into() })]
    } else {
        form()
    };
    children.push(node(
        "actions",
        Kind::Actions {
            actions: vec![
                action("run", if page { "复制" } else { "翻译" }, "", true, false),
                action("copy", "复制译文", "ctrl+shift+c", true, false),
                action("speak", "朗读", "ctrl+r", false, false),
                action("clear", "清空历史", "ctrl+shift+d", true, true),
            ],
        },
    ));
    PanelScene {
        tree: Rc::new(Tree {
            root: node("root", Kind::Column { children }),
        }),
        pictures: Vec::new(),
        notice: None,
        wide: WIDTH,
        room: None,
        least: 0.0,
    }
}

struct History;

impl history::HistoryHost for History {
    fn scene(&self, _: i32, _: i32, _: f32) -> history::Scene {
        let row = |id, kind, text, detail: &str, pinned, rule_above| history::Row {
            id,
            selected: id == 2,
            kind,
            text,
            thumb: None,
            detail: detail.into(),
            pinned,
            rule_above,
        };
        let body = "液态玻璃的三条规则\n\n1. 玻璃只用在浮起来的一层\n2. 文字对比度始终不低于 4.5:1\n3. 高对比度主题下用系统的颜色";
        let mut at = 0;
        let pieces: Vec<_> = body
            .split('\n')
            .map(|l| {
                let r = at..at + l.len();
                at = r.end + 1;
                r
            })
            .collect();
        history::Scene {
            chips: vec![
                ("全部", true),
                ("文本", false),
                ("图片", false),
                ("文件", false),
            ],
            rows: vec![
                row(
                    1,
                    "文本",
                    input::Marked::plain("发布清单：版本号、标签、签名"),
                    "记事本  ·  昨天",
                    true,
                    false,
                ),
                row(
                    2,
                    "文本",
                    marked("液态玻璃的三条规则", &[0, 1, 2, 3]),
                    "记事本  ·  刚刚",
                    false,
                    true,
                ),
                row(
                    3,
                    "文件",
                    input::Marked::plain("设计稿.fig 等 3 个文件"),
                    "资源管理器  ·  5 分钟前",
                    false,
                    false,
                ),
                row(
                    4,
                    "文本",
                    input::Marked::plain("https://example.com/glass"),
                    "浏览器  ·  1 小时前",
                    false,
                    false,
                ),
                row(
                    5,
                    "图片",
                    input::Marked::plain("1920 × 1080"),
                    "截图工具  ·  2 小时前",
                    false,
                    false,
                ),
                row(
                    6,
                    "文本",
                    input::Marked::plain("cargo test --locked -p ft-ui"),
                    "终端  ·  3 小时前",
                    false,
                    false,
                ),
                row(
                    7,
                    "文本",
                    input::Marked::plain("会议纪要：下周三前确认图标"),
                    "记事本  ·  昨天",
                    false,
                    false,
                ),
                row(
                    8,
                    "文件",
                    input::Marked::plain("报价单.xlsx"),
                    "资源管理器  ·  2 天前",
                    false,
                    false,
                ),
                row(
                    9,
                    "文本",
                    input::Marked::plain("#5B5BD6"),
                    "浏览器  ·  2 天前",
                    false,
                    false,
                ),
            ],
            extent: Extent {
                top: 0,
                shown: 9,
                total: 128,
            },
            empty: None,
            preview: Some(history::Preview {
                info: "记事本  ·  今天 14:20  ·  96 字".into(),
                body: history::PreviewBody::Lines(history::Lines {
                    token: 1,
                    body: body.into(),
                    pieces: pieces.into(),
                }),
            }),
            status: "共 128 条，置顶 1 条".into(),
            hints: vec![
                ("Enter", "粘贴"),
                ("Shift+Enter", "仅复制"),
                ("Ctrl+P", "置顶"),
                ("Ctrl+D", "删除"),
                ("Tab", "切换类型"),
            ],
        }
    }

    fn event(&self, _: history::HistoryEvent) {}
}

/// The centre, on 设置 or on 管理中心 (`true`); the page is the same, made up.
struct Centre(Shade, bool);

impl centre::CentreHost for Centre {
    fn scene(&self) -> Rc<centre::Scene> {
        use centre::{Button, Item, Opt, NavGroup, NavPage, Row, Tone};
        use ft_launcher_win::centre::PageId;
        let page = |key: u32, glyph: char, label: &str| NavPage {
            key,
            glyph,
            label: label.into(),
            note: String::new(),
            count: 0,
            fold: None,
            selected: key == 1,
        };
        let group = |name: &str, pages: Vec<NavPage>| NavGroup {
            name: name.into(),
            pages,
        };
        let accents = Preset::ALL.map(|p| ft_prefs_core::palette::preset_colour(p, self.0));
        let names = ["蓝", "青", "绿", "紫", "粉", "红", "橙", "石墨"];
        let items = vec![
            Item::Choice {
                id: 1,
                label: "主题模式".into(),
                options: ["跟随系统", "浅色", "深色"].map(Opt::plain).to_vec(),
                selected: Some(0),
                enabled: true,
            },
            Item::Choice {
                id: 2,
                label: "主题色".into(),
                options: names
                    .iter()
                    .zip(accents)
                    .map(|(n, c)| Opt {
                        label: (*n).into(),
                        swatch: Some((c.0, c.1, c.2)),
                    })
                    .collect(),
                selected: Some(0),
                enabled: true,
            },
            Item::Field {
                id: 3,
                label: "自定义颜色".into(),
                value: "#3A7BD5".into(),
                epoch: 0,
                placeholder: String::new(),
                hint: "填 #RRGGBB".into(),
                wide: false,
                limit: Some(7),
            },
            Item::Heading("行为".into()),
            Item::Switch {
                id: 4,
                label: "开机启动".into(),
                on: true,
                enabled: true,
            },
            Item::Switch {
                id: 5,
                label: "显示托盘图标".into(),
                on: false,
                enabled: true,
            },
            Item::Hotkey {
                id: 6,
                label: "呼出快捷键".into(),
                text: "Alt+Space".into(),
                recording: false,
            },
            Item::List {
                id: 7,
                rows: ["必应", "百度", "维基百科"].map(Row::plain).to_vec(),
                selected: Some(1),
                visible: 3,
                two_lines: false,
                empty: String::new(),
                sortable: false,
            },
            Item::Buttons(vec![
                Button::new(8, "上移"),
                Button::new(9, "下移"),
                Button {
                    enabled: false,
                    ..Button::new(10, "移除")
                },
            ]),
            Item::Text {
                text: "这个快捷键已被其他程序占用。".into(),
                tone: Tone::Warning,
            },
        ];
        Rc::new(centre::Scene {
            chip: if self.1 { "管理中心" } else { "设置" }.into(),
            search: if self.1 { "搜索管理中心" } else { "搜索设置" }.into(),
            home: (!self.1).then(|| "管理中心".into()),
            in_settings: !self.1,
            person: centre::Person {
                picture: None,
                name: "未登录".into(),
                note: "本机使用".into(),
                selected: false,
            },
            nav: if self.1 {
                vec![
                    group(
                        "扩展",
                        vec![
                            page(PageId::PluginStore.key(), '\u{E719}', "商店"),
                            page(PageId::PluginsInstalled.key(), '\u{EA86}', "我的扩展"),
                        ],
                    ),
                    group(
                        "搜索",
                        vec![
                            page(1, '\u{E71D}', "应用与动作"),
                            page(3, '\u{E774}', "搜索引擎"),
                        ],
                    ),
                ]
            } else {
                vec![
                    group(
                        "系统",
                        vec![
                            page(0, '\u{E772}', "常规"),
                            page(10, '\u{E9D5}', "快速设置"),
                            page(1, '\u{E790}', "外观"),
                            page(2, '\u{E765}', "快捷键"),
                            page(3, '\u{E708}', "免打扰"),
                        ],
                    ),
                    group(
                        "功能",
                        vec![
                            page(4, '\u{E721}', "输入窗"),
                            page(5, '\u{E945}', "动作"),
                            page(6, '\u{E77F}', "剪贴板历史"),
                            page(7, '\u{E7A8}', "截图与贴图"),
                        ],
                    ),
                    group(
                        "维护",
                        vec![
                            page(8, '\u{E74E}', "数据"),
                            page(9, '\u{E946}', "关于"),
                        ],
                    ),
                ]
            },
            page: 1,
            title: if self.1 { "应用与动作" } else { "外观" }.into(),
            items,
            ..Default::default()
        })
    }

    fn event(&self, _: centre::Event) {}

    fn logo(&self, side_px: u32) -> Option<Picture> {
        let (pixels, side) = ft_launcher_win::logo::for_side(side_px);
        Picture::from_premultiplied_bgra(side, side, pixels)
    }
}

/// Puts the backdrop on top and the window `hwnd`, this many logical units large, in its middle.
/// How much larger a window is than what is drawn in it, in logical units.
fn frame(hwnd: isize) -> (f32, f32) {
    let hwnd = HWND(hwnd as *mut _);
    let (mut all, mut drawn) = (RECT::default(), RECT::default());
    // SAFETY: plain queries of this example's own window.
    let scale = unsafe {
        let _ = GetWindowRect(hwnd, &mut all);
        let _ = GetClientRect(hwnd, &mut drawn);
        GetDpiForWindow(hwnd).max(96) as f32 / 96.0
    };
    let more = |all: i32, drawn: i32| (all - drawn) as f32 / scale;
    (more(all.right - all.left, drawn.right), more(all.bottom - all.top, drawn.bottom))
}

fn show(hwnd: isize, wide: f32, high: f32, palette: &Palette) {
    show_in(hwnd, wide, high, (SIZE.0 - 2.0 * EDGE, SIZE.1 - 2.0 * EDGE), palette);
}

/// In the middle of the backdrop, of which the part of size `seen` around it is told.
fn show_in(hwnd: isize, wide: f32, high: f32, seen: (f32, f32), palette: &Palette) {
    let hwnd = HWND(hwnd as *mut _);
    // SAFETY: placing and showing this example's own windows, from local values.
    unsafe {
        let Ok(backdrop) = FindWindowW(w!("Zed::Window"), &HSTRING::from(backdrop_title())) else {
            return;
        };
        let scale = GetDpiForWindow(backdrop).max(96) as f32 / 96.0;
        let to = |v: f32| (v * scale).round() as i32;
        println!(
            "{} {} {} {}",
            to(PLACE.0 + (SIZE.0 - seen.0) / 2.0),
            to(PLACE.1 + (SIZE.1 - seen.1) / 2.0),
            to(seen.0),
            to(seen.1)
        );
        let _ = SetWindowPos(
            backdrop,
            Some(HWND_TOPMOST),
            to(PLACE.0),
            to(PLACE.1),
            to(SIZE.0),
            to(SIZE.1),
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
        let round = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            std::ptr::from_ref(&round).cast(),
            4,
        );
        let dark = i32::from(palette.look == Look::Shaded(Shade::Dark));
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            std::ptr::from_ref(&dark).cast(),
            4,
        );
        let (x, y) = (
            PLACE.0 + (SIZE.0 - wide) / 2.0,
            PLACE.1 + (SIZE.1 - high) / 2.0,
        );
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            to(x),
            to(y),
            to(wide),
            to(high),
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
    }
}

/// The pages of the plug-ins as the program draws them, over a store made up here: an install takes a moment, and the
/// last one fails.
mod store {
    use super::*;
    use std::cell::{Cell, RefCell};
    use std::collections::HashMap;
    use std::sync::Arc;

    use centre::Event;
    use ft_launcher_win::centre::plugins::{
        self, ids, GettingNow, IndexNow, InstalledNow, LastStep, OwnNow, OwnPage, PluginsAct, PluginsHooks, PluginsNow, Way,
    };
    use ft_launcher_win::centre::PageId;
    use ft_plugin_core::settings::Page;
    use ft_plugin_store::index::{self, EntryFile, File, PackageFile};
    use ft_plugin_store::{text, RELEASES};

    thread_local! {
        static NOW: RefCell<Option<PluginsNow>> = const { RefCell::new(None) };
        /// The pages shown, the last on top, each with its visit.
        static TRAIL: RefCell<Vec<(PageId, u32)>> = const { RefCell::new(Vec::new()) };
        static VISITS: Cell<u32> = const { Cell::new(0) };
        pub static WINDOW: RefCell<Option<centre::CentreHandle>> = const { RefCell::new(None) };
        /// The page of settings that `settings=` names.
        static SETTINGS: RefCell<Option<Page>> = const { RefCell::new(None) };
    }

    struct Made {
        id: &'static str,
        name: &'static str,
        version: &'static str,
        kb: u64,
        keywords: &'static [&'static str],
        page: &'static str,
    }

    const MADE: [Made; 5] = [
        Made { id: "display", name: "显示器亮度", version: "0.1.3", kb: 542, keywords: &["显示器", "亮度", "display", "brightness", "ld"], page: r#"{"summary":"调亮度、刷新率和 HDR，一键关闭屏幕","features":["多个显示器一起调亮度，或只调一个","切换刷新率和 HDR","查看型号、尺寸和接口","一键关闭所有屏幕"],"changes":["新的图标","修正亮度滑块偶尔跳回原处"],"released":"2026-12-24","needs":"没有","network":"不联网","running":"不在后台运行","cost":"免费","note":""}"# },
        Made { id: "imagegen", name: "AI 生图", version: "0.3.1", kb: 865, keywords: &["生图", "imagegen", "画图", "banana"], page: r#"{"summary":"打一句话画一张图，存进「下载」","features":["用 ChatGPT 订阅、OpenAI 密钥或 Gemini 密钥","拖入参考图","拿生成的图继续改"],"changes":["新的图标"],"released":"2026-12-24","needs":"ChatGPT 订阅，或 OpenAI、Gemini 密钥","network":"提示词和参考图发给你选的那一家","running":"不在后台运行","cost":"用订阅算进订阅用量；用密钥按那一家的价格计费","note":""}"# },
        Made { id: "roon", name: "Roon 播放器", version: "0.4.2", kb: 635, keywords: &["roon", "音乐"], page: r#"{"summary":"看正在播放的歌，切歌、调音量","features":["看正在播放的歌曲和封面","搜索并播放专辑和歌曲","切换和分组播放区域","全局快捷键：不打开面板就暂停和切歌"],"changes":["新的图标","封面加载更快"],"released":"2026-12-24","needs":"局域网里的 Roon Server","network":"只连局域网里的 Roon Server","running":"在后台运行，快捷键才随时可用","cost":"免费","note":"不是 Roon Labs 的产品"}"# },
        Made { id: "tinyimg", name: "TinyImg", version: "0.3.2", kb: 1060, keywords: &["tinyimg", "压缩图片", "图片压缩"], page: r#"{"summary":"把 PNG、JPG、WebP 图片压小","features":["拖入图片就压缩，存在原图旁边","可以替换原图，原图移到回收站","限制大小和最长边","对比压缩前后"],"changes":["新的图标"],"released":"2026-12-24","needs":"没有","network":"默认不联网；填了密钥才用 Tinify","running":"不在后台运行","cost":"免费","note":""}"# },
        Made { id: "volume", name: "音量", version: "0.2.1", kb: 502, keywords: &["音量", "volume", "yl"], page: r#"{"summary":"分别调每个应用和设备的音量","features":["每个应用单独调","切换播放设备","一键静音"],"changes":["新的图标"],"released":"2026-12-24","needs":"没有","network":"不联网","running":"不在后台运行","cost":"免费","note":""}"# },
    ];

    fn installed(made: &Made, version: &str) -> InstalledNow {
        InstalledNow {
            id: made.id.into(),
            name: made.name.into(),
            version: ft_plugin_core::version::Version::parse(version).expect("a version"),
            author: "FinalTools".into(),
            description: String::new(),
            keywords: made.keywords.iter().map(|k| (*k).to_string()).collect(),
            custom_keywords: false,
            enabled: Some(true),
            background: made.id == "roon",
            may_stay: false,
            stays: made.id == "roon",
            in_row: None,
            running: made.id == "roon",
            memory: (made.id == "roon").then_some(9 << 20),
            hand_made: false,
            place: String::new(),
            may_run: true,
            app: None,
            asks: false,
            settings: made.id == "roon" && SETTINGS.with(|s| s.borrow().is_some()),
            update: None,
        }
    }

    fn with<R>(f: impl FnOnce(&mut PluginsNow) -> R) -> R {
        NOW.with(|n| f(n.borrow_mut().as_mut().expect("the store")))
    }

    fn begun(id: &str) {
        let name = MADE.iter().find(|m| m.id == id).expect("a plug-in").name;
        with(|n| {
            n.outcomes.retain(|o| o.plugin.as_deref() != Some(id));
            n.getting.push(GettingNow {
                id: id.into(),
                line: text::downloading(name),
                waits: false,
                part: Some(40),
            });
        });
    }

    fn came(id: &str, ok: bool) {
        let made = MADE.iter().find(|m| m.id == id).expect("a plug-in");
        let new = installed(made, made.version);
        with(|n| {
            n.getting.retain(|g| g.id != id);
            let said = if ok {
                text::installed(made.name, &new.version)
            } else {
                text::DOWNLOAD_FAILED.into()
            };
            n.outcomes.push(LastStep {
                plugin: Some(id.into()),
                ok,
                text: said,
            });
            if ok {
                n.installed.retain(|p| p.id != id);
                n.installed.push(new);
            }
        });
    }

    fn act(a: PluginsAct) -> PluginsNow {
        match a {
            PluginsAct::Install { id, .. } => begun(&id),
            PluginsAct::Own { id, .. } => {
                let page = SETTINGS.with(|s| s.borrow().clone()).unwrap_or_default();
                with(|n| n.own = id.map(|id| (id, OwnNow::Here(Arc::new(OwnPage::new(Arc::new(page), Vec::new()))))));
            }
            PluginsAct::Set { row, value, .. } => println!("{row} is set to {value:?}"),
            _ => {}
        }
        with(|n| n.clone())
    }

    /// The pages over the made-up store. Its pictures are the files `<id>.png` and `<id>-<n>.png` of folder `pictures`.
    pub fn start(pictures: Option<&str>, settings: Option<&str>) {
        let page = settings.map(|file| serde_json::from_str(&std::fs::read_to_string(file).expect("the settings")).expect("a page of settings"));
        SETTINGS.with(|s| *s.borrow_mut() = page);
        let read = |name: &str| std::fs::read(std::path::Path::new(pictures?).join(format!("{name}.png"))).ok();
        let mut have = HashMap::new();
        let mut icons = HashMap::new();
        let mut image = |bytes: &[u8], picture: Picture| {
            let sha256 = format!("{:064x}", have.len() + 1);
            let json = serde_json::json!({ "url": format!("{RELEASES}/download/store-index/{sha256}.png"), "size": bytes.len(), "sha256": sha256 });
            have.insert(sha256, picture);
            json
        };
        let plugins = MADE
            .iter()
            .map(|made| {
                let told = pictures.and_then(|from| std::fs::read_to_string(std::path::Path::new(from).join(format!("{}.json", made.id))).ok());
                let told = told.unwrap_or_else(|| made.page.into());
                let mut page: serde_json::Value = serde_json::from_str(&told).expect("the page");
                let titles = page["shots"].take();
                if let Some((bytes, icon)) = read(made.id).and_then(|b| Some((b.clone(), Picture::from_sent(&b)?))) {
                    page["icon"] = image(&bytes, icon.clone());
                    icons.insert(made.id.to_string(), icon);
                }
                let shots = (1..=8).map_while(|n| {
                    let bytes = read(&format!("{}-{n}", made.id))?;
                    let mut shot = image(&bytes, Picture::from_shot(&bytes)?);
                    shot["title"] = titles[n - 1]["title"].as_str().map_or(format!("画面 {n}"), Into::into).into();
                    Some(shot)
                });
                page["shots"] = shots.collect::<Vec<_>>().into();
                EntryFile {
                    id: made.id.into(),
                    name: made.name.into(),
                    version: made.version.into(),
                    author: "FinalTools".into(),
                    description: String::new(),
                    api: ft_plugin_core::API,
                    keywords: made.keywords.iter().map(|k| (*k).to_string()).collect(),
                    permissions: Default::default(),
                    panel: true,
                    background: made.id == "roon",
                    icon: None,
                    app: None,
                    en: None,
                    page,
                    package: PackageFile {
                        url: format!("{RELEASES}/download/t/{}.zip", made.id),
                        size: made.kb << 10,
                        sha256: "ab".repeat(32),
                    },
                }
            })
            .collect();
        let list = index::encode(&File {
            v: 1,
            generated: 0,
            plugins,
            ..File::default()
        });
        let entries = index::decode(&list, RELEASES).expect("the list").plugins;
        let update = |id: &str, version: &str| {
            let made = MADE.iter().find(|m| m.id == id).expect("a plug-in");
            let entry = entries.iter().find(|e| e.id == id && made.version != version);
            InstalledNow { update: entry.cloned(), ..installed(made, version) }
        };
        let installed = vec![update("roon", "0.4.0"), update("tinyimg", "0.3.1"), update("volume", "0.2.0")];
        NOW.with(|n| {
            *n.borrow_mut() = Some(PluginsNow {
                shot: ft_shot_core::watch::Status::Enabled,
                store_allowed: true,
                offline: None,
                index: IndexNow::Ready {
                    entries: entries.into(),
                    front: Default::default(),
                    age_secs: 0,
                    refresh_failed: None,
                },
                installed,
                broken: Vec::new(),
                together: 2,
                wanted: Vec::new(),
                busy: None,
                getting: Vec::new(),
                leaving: None,
                alerts: Vec::new(),
                outcomes: Vec::new(),
                handed: None,
                own: None,
                icons,
                pictures: have,
                program: env!("CARGO_PKG_VERSION"),
            });
        });
        plugins::install(PluginsHooks {
            current: || Some(with(|n| n.clone())),
            act,
            leave: || {},
        });
        enter(PageId::PluginsInstalled);
    }

    fn page() -> PageId {
        TRAIL.with(|t| t.borrow().last().expect("a page").0)
    }

    fn enter(id: PageId) {
        assert!(plugins::create(id, false));
        VISITS.with(|v| v.set(v.get() + 1));
        TRAIL.with(|t| t.borrow_mut().push((id, VISITS.with(|v| v.get()))));
    }

    fn back() {
        let on = TRAIL.with(|t| {
            let mut t = t.borrow_mut();
            if t.len() > 1 {
                t.pop();
            }
            t.last().expect("a page").0
        });
        assert!(plugins::create(on, true));
    }

    fn leads_to(way: Way) {
        match way {
            Way::Store(search) => {
                enter(PageId::PluginStore);
                plugins::search(&search);
            }
            Way::Page(place) => {
                plugins::turn_to(&place);
                enter(PageId::PluginPage);
            }
            Way::Update => println!("the settings would open where FinalTools is updated"),
            Way::Manage(id) => {
                enter(PageId::PluginsInstalled);
                plugins::choose_installed(&id);
            }
            Way::OpenWith(id, input) => println!("the input window would open {id} with {input:?}"),
            Way::Open(id) => println!("the input window would open {id}"),
        }
    }

    /// The page as `args` have it, once it was drawn.
    pub fn show(args: &[String]) {
        for arg in args {
            let Some((what, row)) = arg.split_once('=') else {
                match arg.as_str() {
                    "shop" => leads_to(Way::Store(String::new())),
                    "back" => back(),
                    _ => {}
                }
                continue;
            };
            let made = || {
                let at = |row: &str| MADE.get(row.parse::<usize>().ok()?);
                MADE.iter().find(|m| m.id == row).or_else(|| at(row)).unwrap_or_else(|| panic!("{arg}: no such plug-in"))
            };
            match what {
                "open" => leads_to(Way::Page(made().id.into())),
                "choose" => leads_to(Way::Manage(made().id.into())),
                "press" => said(&Event::Press(ids::STORE_LIST, row.parse().expect("a row"))),
                "click" => said(&Event::Click(row.parse().expect("a button"))),
                "shot" => said(&Event::Choose(ids::SHOTS, row.parse().expect("a screenshot"))),
                "search" => said(&Event::Search(row.into())),
                "busy" => begun(made().id),
                "done" => came(made().id, true),
                "failed" => came(made().id, false),
                "pictures" | "settings" => {}
                "choice" => {
                    let (row, option) = row.split_once(':').expect("a row and an option");
                    said(&Event::Choose(row.parse().expect("a row"), option.parse().expect("an option")));
                }
                _ => panic!("{arg}"),
            }
            plugins::own_due();
            plugins::refresh();
        }
        drawn_again();
    }

    fn drawn_again() {
        plugins::refresh();
        plugins::own_due();
        if let Some(window) = WINDOW.with(|w| w.borrow().clone()) {
            window.refresh();
        }
    }

    fn said(event: &Event) {
        if let Some(way) = plugins::leads(event) {
            return leads_to(way);
        }
        if plugins::event(event) {
            return;
        }
        match event {
            Event::Leave => back(),
            Event::Select(plugins::ids::INSTALLED_LIST, row) => {
                if let Some(id) = plugins::on_row("", *row) {
                    plugins::choose_installed(&id);
                }
            }
            Event::Page(key) if *key == PageId::PluginStore.key() => leads_to(Way::Store(String::new())),
            _ => {}
        }
    }

    pub struct Host(pub super::Centre);

    impl centre::CentreHost for Host {
        fn scene(&self) -> Rc<centre::Scene> {
            let mut scene = (*centre::CentreHost::scene(&self.0)).clone();
            let page = page();
            let up = TRAIL.with(|t| t.borrow().iter().rev().nth(1).map_or(PageId::PluginStore, |(p, _)| *p));
            for p in scene.nav.iter_mut().flat_map(|g| &mut g.pages) {
                let mine = p.key == PageId::PluginsInstalled.key();
                p.selected = p.key == if page == PageId::PluginPage { up } else { page }.key();
                p.count = if mine { with(|n| n.updates()) } else { 0 };
                p.fold = if mine { plugins::fold(None, "", false) } else { None };
            }
            match page {
                PageId::PluginStore => scene.search = text::SEARCH.into(),
                PageId::PluginPage => {
                    scene.search.clear();
                    scene.chip = plugins::leads_back(up == PageId::PluginStore).unwrap_or_else(|| up.title().into());
                }
                _ => {}
            }
            let drawn = plugins::drawn(false, None);
            scene.title = if page.is_store() || drawn.bar.as_ref().is_some_and(|b| b.back.is_some()) { "" } else { page.title() }.into();
            scene.back = page == PageId::PluginPage;
            if page == PageId::PluginStore {
                scene.typed.0 = plugins::query();
            }
            (scene.items, scene.lead, scene.foot, scene.sheet, scene.tabs) = (drawn.items, drawn.lead, drawn.foot, drawn.sheet, drawn.tabs);
            (scene.bar, scene.comes) = (drawn.bar, drawn.comes);
            scene.page = TRAIL.with(|t| t.borrow().last().expect("a page").1);
            scene.typed.1 = scene.page;
            scene.page ^= plugins::place() << 16;
            Rc::new(scene)
        }

        fn event(&self, event: Event) {
            said(&event);
            drawn_again();
        }

        fn logo(&self, side: u32) -> Option<Picture> {
            centre::CentreHost::logo(&self.0, side)
        }
    }

    /// The first of the installs under way, if any, comes to its end.
    pub fn go_on() {
        let Some(id) = with(|n| n.getting.first().map(|g| g.id.clone())) else {
            return;
        };
        came(&id, id != "imagegen");
        drawn_again();
    }
}

/// Opens the backdrop, then does `next`.
fn backdrop(cx: &mut App, quiet: Option<bool>, next: impl FnOnce(&mut App) + 'static) {
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            point(px(PLACE.0), px(PLACE.1)),
            size(px(SIZE.0), px(SIZE.1)),
        ))),
        titlebar: None,
        focus: false,
        show: true,
        kind: WindowKind::PopUp,
        ..Default::default()
    };
    let opening = cx.open_window(options, move |window, cx| {
        window.set_window_title(&backdrop_title());
        cx.new(|_| Backdrop { quiet })
    });
    cx.spawn(async move |cx| {
        opening.await.expect("the backdrop");
        cx.update(next);
    })
    .detach();
}

fn main() {
    // SAFETY: the first call of the process, before any window: as the program does.
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |name: &str| args.iter().any(|a| a == name);
    if has("en") {
        ft_common::lang::set(ft_common::lang::Lang::En);
    }
    let surface = args.first().cloned().unwrap_or_else(|| "input".into());
    let seconds = args
        .iter()
        .find_map(|a| a.parse::<u64>().ok())
        .unwrap_or(20);
    let dark = has("dark");
    let colours = SystemColours {
        window: ft_actions_core::tools::Rgb(0, 0, 0),
        window_text: ft_actions_core::tools::Rgb(255, 255, 255),
        gray_text: ft_actions_core::tools::Rgb(0x3F, 0xF2, 0x3F),
        highlight: ft_actions_core::tools::Rgb(0x1A, 0xEB, 0xFF),
        highlight_text: ft_actions_core::tools::Rgb(0, 0, 0),
    };
    let system = System {
        dark,
        high_contrast: has("contrast").then_some(colours),
        transparency: !has("solid"),
    };
    let palette = Palette::resolve(
        if dark {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        },
        Accent::Preset(Preset::Blue),
        system,
    );
    let with_menu = surface == "menu";
    let ran = ft_ui::run(move |cx| {
        theme::set(cx, palette);
        let quiet = (surface == "shown").then_some(dark);
        backdrop(cx, quiet, move |cx| match surface.as_str() {
            "shown" => {
                let file = args.iter().find_map(|a| a.strip_prefix("tree="));
                let icon = args.iter().find_map(|a| a.strip_prefix("icon="));
                let (input, typed) = told(file.expect("tree=<file>"), icon);
                let large = input.panel.as_ref().is_some_and(|p| p.room.is_some());
                let wanted = input.panel.as_ref().map_or(0.0, plugin_panel::wanted_height);
                let high = input::INPUT_HEIGHT + wanted.ceil() + footer::HEIGHT;
                let room = |seen: &(f32, f32)| seen.1 - 2.0 * FREE;
                let seen = *SHOWN.iter().find(|s| high <= room(s)).unwrap_or(&SHOWN[1]);
                let (seen, (wide, high)) = match large {
                    true => (SHOWN_LARGE, LARGE),
                    false => (seen, (WIDTH, high.min(room(&seen)))),
                };
                input::open(cx, Rc::new(input), move |h| {
                    let h = h.expect("the window");
                    h.set_rounded(true);
                    h.set_text(&typed);
                    // The program takes the system's unseen frame off its window; here the window is larger by it.
                    let frame = frame(h.hwnd());
                    show_in(h.hwnd(), wide + frame.0, high + frame.1, seen, &palette);
                });
            }
            "history" => history::open(cx, Rc::new(History), move |h| {
                let h = h.expect("the window");
                h.set_rounded(true);
                show(h.hwnd(), 760.0, 480.0, &palette);
            }),
            "centre" | "manage" => centre::open(
                cx,
                Rc::new(Centre(
                    if dark { Shade::Dark } else { Shade::Light },
                    surface == "manage",
                )),
                "FinalTools",
                move |h| {
                    let h = h.expect("the window");
                    h.set_rounded(true);
                    show(h.hwnd(), centre::DEFAULT_SIZE.0, centre::DEFAULT_SIZE.1, &palette);
                },
            ),
            "store" => {
                let of = |name: &str| args.iter().find_map(|a| a.strip_prefix(name));
                store::start(of("pictures="), of("settings="));
                let small = args.iter().any(|a| a == "small");
                let busy = args.iter().any(|a| a.starts_with("busy="));
                centre::open(
                    cx,
                    Rc::new(store::Host(Centre(
                        if dark { Shade::Dark } else { Shade::Light },
                        true,
                    ))),
                    "FinalTools",
                    move |h| {
                        let h = h.expect("the window");
                        h.set_rounded(true);
                        let size = if small {
                            centre::MIN_SIZE
                        } else {
                            centre::DEFAULT_SIZE
                        };
                        show(h.hwnd(), size.0, size.1, &palette);
                        store::WINDOW.with(|w| *w.borrow_mut() = Some(h));
                    },
                );
                cx.spawn(async move |cx| {
                    cx.background_executor()
                        .timer(Duration::from_millis(700))
                        .await;
                    cx.update(|_| store::show(&args[1..]));
                    loop {
                        cx.background_executor()
                            .timer(Duration::from_millis(1_800))
                            .await;
                        if !busy {
                            cx.update(|_| store::go_on());
                        }
                    }
                })
                .detach();
            }
            "gauges" => {
                let folder = args.iter().find_map(|a| a.strip_prefix("pictures="));
                let sent = |n: usize| Picture::from_sent(&std::fs::read(std::path::Path::new(folder?).join(format!("{n}.png"))).ok()?);
                let plain = [0xD97757, 0x8E8EF0, 0x9AA0AA, 0x4285F4, 0x35B37E, 0x7A7A80];
                let icons = plain.iter().enumerate().map(|(n, colour)| sent(n).or_else(|| icon(*colour))).collect();
                let glow = args.iter().find_map(|a| match a.as_str() {
                    "glow" => Some(GlowLook::Stripes),
                    a => serde_json::from_value(a.strip_prefix("glow=")?.into()).ok(),
                });
                input::open(cx, Rc::new(Gauges(icons, glow, args.iter().any(|a| a == "halo"))), move |h| {
                    let h = h.expect("the window");
                    h.set_rounded(true);
                    show(h.hwnd(), WIDTH, input::INPUT_HEIGHT + input::LINE_HEIGHT + footer::HEIGHT, &palette);
                })
            }
            "renewal" | "renewal=plugins" => {
                let host = Renewed(Input { panel: None, chip: String::new(), icon: None, lines: false }, std::time::Instant::now(), surface != "renewal");
                input::open(cx, Rc::new(host), move |h| {
                    let h = h.expect("the window");
                    h.set_rounded(true);
                    h.set_text("记");
                    show(h.hwnd(), WIDTH, input::INPUT_HEIGHT + 7.0 * input::LINE_HEIGHT + footer::HEIGHT, &palette);
                    // Nothing else tells the window that the next part has begun.
                    TICKED.with(|w| *w.borrow_mut() = Some(h));
                });
                cx.spawn(async move |cx| loop {
                    cx.background_executor().timer(Duration::from_millis(50)).await;
                    cx.update(|_| TICKED.with(|w| w.borrow().iter().for_each(|h| h.refresh())));
                })
                .detach();
            }
            "pins" => {
                let host = Pins(match args.iter().find(|a| ["plain", "focus"].contains(&a.as_str())).map(String::as_str) {
                    Some("plain") => PinLook::Plain,
                    Some(_) => PinLook::Focus,
                    None => PinLook::Tray,
                });
                let high = input::INPUT_HEIGHT + host.lines().len() as f32 * input::LINE_HEIGHT + footer::HEIGHT;
                input::open(cx, Rc::new(host), move |h| {
                    let h = h.expect("the window");
                    h.set_rounded(true);
                    show(h.hwnd(), WIDTH, high, &palette);
                })
            }
            "panel" => input::open(
                cx,
                Rc::new(Input {
                    lines: false,
                    panel: Some(panel()),
                    chip: "图片工具".into(),
                    icon: None,
                }),
                move |h| {
                    let h = h.expect("the window");
                    h.set_rounded(true);
                    show(h.hwnd(), WIDTH, 440.0, &palette);
                },
            ),
            "rings" => {
                let has = |name: &str| args.iter().any(|a| a == name);
                let input = Input { lines: false, panel: Some(drive(false, has("busy"), has("many"), has("chosen"))), chip: "磁盘空间".into(), icon: None };
                input::open(cx, Rc::new(Drive { input, since: std::time::Instant::now(), busy: has("busy"), many: has("many"), chosen: has("chosen"), goes: has("open") }), move |h| {
                    let h = h.expect("the window");
                    h.set_rounded(true);
                    // The launcher's window is all client area; this one keeps a sizing frame free.
                    show(h.hwnd(), LARGE.0 + 15.0, LARGE.1 + 8.0, &palette);
                    TICKED.with(|w| *w.borrow_mut() = Some(h));
                });
                if has("open") {
                    cx.spawn(async move |cx| loop {
                        cx.background_executor().timer(Duration::from_millis(100)).await;
                        cx.update(|_| TICKED.with(|w| w.borrow().iter().for_each(|h| h.refresh())));
                    })
                    .detach();
                }
            }
            "form" | "menu" | "page" => input::open(
                cx,
                Rc::new(Input {
                    lines: false,
                    panel: Some(parts(surface == "page")),
                    chip: "图片工具".into(),
                    icon: None,
                }),
                move |h| {
                    let h = h.expect("the window");
                    h.set_rounded(true);
                    show(h.hwnd(), WIDTH, 500.0, &palette);
                },
            ),
            _ => input::open(cx, Rc::new(Input { panel: None, chip: String::new(), icon: None, lines: false }), move |h| {
                let h = h.expect("the window");
                h.set_rounded(true);
                h.set_text("记");
                show(
                    h.hwnd(),
                    WIDTH,
                    input::INPUT_HEIGHT + 7.0 * input::LINE_HEIGHT + footer::HEIGHT,
                    &palette,
                );
            }),
        });
        // The key goes to the program's own windows, not through the system: the form opens its actions with it.
        cx.spawn(async move |cx| {
            cx.background_executor()
                .timer(Duration::from_millis(1_500))
                .await;
            let key = gpui::Keystroke::parse("ctrl-k").expect("a key");
            for window in cx.update(|cx| cx.windows()).into_iter().filter(|_| with_menu) {
                let _ = window.update(cx, |_, window, cx| window.dispatch_keystroke(key.clone(), cx));
            }
        })
        .detach();
        cx.spawn(async move |cx| {
            cx.background_executor()
                .timer(Duration::from_secs(seconds))
                .await;
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
    assert!(ran, "GPUI could not start");
}
