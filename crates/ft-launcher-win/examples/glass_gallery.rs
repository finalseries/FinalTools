//! The program's windows drawn over a backdrop of this example's own, for looking at the glass (`docs/09-glass`): made-up
//! contents, no hotkey, no tray, no data folder, no clipboard. A picture taken of the rectangle printed shows nothing
//! else of the desktop.
//!
//! `cargo run -p ft-launcher-win --example glass_gallery -- <input|panel|form|menu|page|history|centre|manage>
//! <light|dark> [solid|contrast] [<seconds>]`. It takes no focus and ends by itself after the seconds given (20 at first).

use std::rc::Rc;
use std::time::Duration;

use ft_plugin_core::ui::{Action, Kind, ListRow, Node, RowButton, TextStyle, Tile, TileState, Tree};
use ft_prefs_core::palette::{Look, Palette, Shade, System, SystemColours};
use ft_prefs_core::prefs::{Accent, Preset, ThemeMode};
use ft_ui::gpui::{
    self, div, linear_color_stop, linear_gradient, point, prelude::*, px, rgb, size, App, Bounds,
    Context, Render, Window, WindowBounds, WindowKind, WindowOptions,
};
use ft_ui::listing::Extent;
use ft_ui::picture::Picture;
use ft_ui::plugin_panel::{Notice, PanelScene};
use ft_ui::{centre, history_window as history, input_window as input, theme};
use windows::core::{w, HSTRING};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE,
    DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
};
use windows::Win32::UI::HiDpi::{
    GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, SetWindowPos, HWND_TOPMOST, SWP_NOACTIVATE, SWP_SHOWWINDOW,
};

/// The backdrop's title, by which its native window is found: this process's own, whatever else runs the example.
fn backdrop_title() -> String {
    format!("FinalTools glass gallery backdrop {}", std::process::id())
}
/// Its place and size in logical units.
const PLACE: (f32, f32) = (60.0, 40.0);
const SIZE: (f32, f32) = (1000.0, 720.0);
/// Its outermost strip, left out of the rectangle printed: the system keeps an unseen frame and round corners there.
const EDGE: f32 = 16.0;

/// Strong colours, edges and small text: what a see-through window is hardest to read over.
struct Backdrop;

impl Render for Backdrop {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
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
}

impl input::InputHost for Input {
    fn scene(&self, _: i32, _: i32, _: f32) -> input::Scene {
        if self.panel.is_some() {
            return input::Scene {
                chip: Some("图片工具".into()),
                chip_close: true,
                panel: self.panel.clone(),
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
            },
            input::Line::Action {
                selected: false,
                name: input::Marked::plain("锁屏"),
                second: None,
                glyph: '\u{E72E}',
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
            ..Default::default()
        }
    }

    fn event(&self, _: input::InputEvent) {}

    fn clipboard_offers_files(&self) -> bool {
        false
    }

    fn logo(&self, _: u32) -> Option<Picture> {
        icon(0x5B5BD6)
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
        notice: Some(Notice {
            text: "一张图片读不出来，已跳过".into(),
            level: ft_plugin_core::protocol::Level::Warning,
        }),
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
    let text = "# 今天的天气\n**多云**，*傍晚有雨*，出门带伞。详细的在 [天气网站](https://example.com/weather)。\n\n## 注意\n- 气温 `18 °C` 到 `24 °C`\n  - 早晚温差大，多带一件外套，尤其是要在外面待到晚上的时候\n1. 先看地铁有没有停运\n2. 再决定几点走\n\n> 数据每小时更新一次。\n\n```\ncurl https://example.com/weather?city=上海\n```\n---\n### 来源\n由插件整理。";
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
        let page = |key: u32, glyph: char, label: &str| NavPage {
            key,
            glyph,
            label: label.into(),
            note: String::new(),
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
            },
            Item::Switch {
                id: 5,
                label: "显示托盘图标".into(),
                on: false,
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
                        "指令",
                        vec![
                            page(1, '\u{E71D}', "指令"),
                            page(2, '\u{E92E}', "指令快捷键"),
                            page(3, '\u{E774}', "动作与搜索引擎"),
                        ],
                    ),
                    group(
                        "插件",
                        vec![
                            page(4, '\u{E719}', "商店"),
                            page(5, '\u{EA86}', "已安装"),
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
            title: if self.1 { "指令" } else { "外观" }.into(),
            items,
            focus: None,
        })
    }

    fn event(&self, _: centre::Event) {}

    fn logo(&self, _: u32) -> Option<Picture> {
        icon(0x5B5BD6)
    }
}

/// Puts the backdrop on top and the window `hwnd`, this many logical units large, in its middle.
fn show(hwnd: isize, wide: f32, high: f32, palette: &Palette) {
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
            to(PLACE.0 + EDGE),
            to(PLACE.1 + EDGE),
            to(SIZE.0 - 2.0 * EDGE),
            to(SIZE.1 - 2.0 * EDGE)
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

/// Opens the backdrop, then does `next`.
fn backdrop(cx: &mut App, next: impl FnOnce(&mut App) + 'static) {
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
    let opening = cx.open_window(options, |window, cx| {
        window.set_window_title(&backdrop_title());
        cx.new(|_| Backdrop)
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
        backdrop(cx, move |cx| match surface.as_str() {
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
                    show(h.hwnd(), 940.0, 660.0, &palette);
                },
            ),
            "panel" => input::open(
                cx,
                Rc::new(Input {
                    panel: Some(panel()),
                }),
                move |h| {
                    let h = h.expect("the window");
                    h.set_rounded(true);
                    show(h.hwnd(), 640.0, 440.0, &palette);
                },
            ),
            "form" | "menu" | "page" => input::open(
                cx,
                Rc::new(Input {
                    panel: Some(parts(surface == "page")),
                }),
                move |h| {
                    let h = h.expect("the window");
                    h.set_rounded(true);
                    show(h.hwnd(), 640.0, 500.0, &palette);
                },
            ),
            _ => input::open(cx, Rc::new(Input { panel: None }), move |h| {
                let h = h.expect("the window");
                h.set_rounded(true);
                h.set_text("记");
                show(
                    h.hwnd(),
                    640.0,
                    input::INPUT_HEIGHT + 7.0 * input::LINE_HEIGHT,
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
