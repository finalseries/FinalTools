//! A fictitious player. Everything except the content and the actions is handled locally by the host.
use ft_plugin_guest::core::blocks::{Align, Click, Icon, Kind, Layout, Line, Node, Progress, Stack, Style, STEPS};
use ft_plugin_guest::core::strip::Act;
use ft_plugin_guest::Host;
use std::time::Instant;

const ROOMS: [&str; 6] = ["客厅", "书房", "卧室", "厨房", "阳台", "工作室"];
const LENGTH: u32 = 254_000;

pub(super) struct Player {
    track: usize,
    room: usize,
    group: [bool; 6],
    levels: [u16; 6],
    muted: bool,
    playing: bool,
    at: u32,
    since: Instant,
}
fn press(id: impl Into<String>) -> Click {
    Click::Press(id.into())
}
fn icon(id: &str, icon: Icon, side: u16, strong: bool) -> Node {
    Node::new(Kind::Icon { icon, mask: None, strong, disabled: false }).fixed(side).click(press(id))
}
fn slider(id: String, value: u16, muted: bool) -> Node {
    Node::new(Kind::Slider { id, value, muted, neutral: true, wheel: 20 }).fill()
}
fn row(gap: u16, children: Vec<Node>) -> Node {
    Node::row(gap, children).fill()
}

impl Player {
    pub fn new(case: &str) -> Self {
        let room = if case == "steps" { 2 } else { 0 };
        let mut group = [false; 6];
        group[room] = true;
        group[1] = case == "group";
        Self {
            room,
            track: match case {
                "long" => 1,
                "empty" => 2,
                _ => 0,
            },
            group,
            levels: [420, 300, 500, 620, 490, 250],
            muted: case == "muted",
            playing: true,
            at: 99_000,
            since: Instant::now(),
        }
    }
    fn title(&self) -> &'static str {
        ["月光码头", "A Very Long Song Title — 星光与海岸线 (Live at the Riverside, Extended Edition)", "暮色列车"][self.track]
    }
    fn now(&self) -> u32 {
        if self.playing {
            self.at.saturating_add(self.since.elapsed().as_millis() as u32).min(LENGTH)
        } else {
            self.at
        }
    }
    pub fn act(&mut self, act: Act) {
        self.at = self.now();
        self.since = Instant::now();
        match act {
            Act::Sought { at } => self.at = at,
            Act::ItemSet { item, value, .. } => {
                if item == "main" {
                    self.levels[self.room] = value;
                } else if let Some(i) = item.strip_prefix("level-").and_then(|s| s.parse::<usize>().ok()).filter(|i| *i < ROOMS.len()) {
                    self.levels[i] = value;
                }
            }
            Act::Pressed { button } => match button.as_str() {
                "play" => self.playing = !self.playing,
                "back" | "next" => {
                    self.track = (self.track + if button == "next" { 1 } else { 2 }) % 3;
                    self.at = 0;
                }
                "mute" => self.muted = !self.muted,
                "minus" => self.levels[self.room] = self.levels[self.room].saturating_sub(20),
                "plus" => self.levels[self.room] = (self.levels[self.room] + 20).min(STEPS),
                "down" | "up" => {
                    self.levels[2] = if button == "up" { (self.levels[2] + 20).min(STEPS) } else { self.levels[2].saturating_sub(20) }
                }
                _ => {
                    if let Some((action, i)) =
                        button.split_once('-').and_then(|(a, n)| Some((a, n.parse::<usize>().ok()?))).filter(|(_, i)| *i < ROOMS.len())
                    {
                        if action == "group" {
                            self.group[i] = !self.group[i];
                        } else {
                            self.room = i;
                            self.group = [false; 6];
                            self.group[i] = true;
                            if action == "transfer" {
                                self.playing = true;
                            }
                        }
                    }
                }
            },
            Act::ItemPressed { .. } => {}
        }
    }

    fn left(&self) -> Node {
        let room = ROOMS[self.room];
        let toggle = || Click::Toggle("rooms".into());
        let switch = Node::row(
            3,
            vec![
                Node::text(room, Style::Secondary),
                Node::new(Kind::Icon { icon: Icon::Down, mask: None, strong: false, disabled: false }).fixed(11),
            ],
        )
        .click(toggle());
        let title =
            Node::row(4, vec![Node::text(self.title(), Style::Title).fill().click(Click::Open), Node::hover(Node::default(), switch)]).high(22);
        let mut by = vec![Node::text(format!("林夜 · {room}"), Style::Secondary).click(toggle())];
        let mute = || icon("mute", if self.muted { Icon::Mute } else { Icon::Volume }, 20, false);
        if self.muted {
            by.push(mute());
        }
        let transport = Node::row(
            8,
            vec![
                icon("back", Icon::Previous, 18, false),
                icon("play", if self.playing { Icon::Pause } else { Icon::Play }, 28, true),
                icon("next", Icon::Next, 18, false),
            ],
        );
        let buttons = if self.room == 2 {
            vec![
                transport,
                Node::new(Kind::Row(Stack {
                    justify: Align::End,
                    children: vec![mute(), icon("minus", Icon::Minus, 26, false), icon("plus", Icon::Add, 26, false)],
                    gap: 5,
                    ..Stack::default()
                }))
                .fill(),
            ]
        } else {
            vec![transport, mute(), slider("main".into(), self.levels[self.room], self.muted)]
        };
        let middle = Node::hover(
            Node::new(Kind::Row(Stack { children: by, gap: 4, align: Align::Start, justify: Align::Start, ..Stack::default() })).high(33),
            Node::row(9, buttons).high(33),
        );
        let bar = Node::new(Kind::Progress { times: false, remaining: true }).high(17);
        Node::new(Kind::Row(Stack {
            gap: 13,
            pad: [0, 14, 0, 12],
            children: vec![
                Node::new(Kind::Image { index: 0 }).fixed(72).high(72).click(Click::Open),
                Node::column(0, vec![title, middle, bar]).fill().high(72),
            ],
            ..Stack::default()
        }))
        .fixed(316)
        .high(96)
    }

    fn rooms(&self) -> Node {
        let mut children = vec![];
        for (i, name) in ROOMS.iter().enumerate() {
            let active = i == self.room;
            let label =
                Node::text(format!("{} {name}", if self.group[i] { "•" } else { "  " }), if active { Style::Strong } else { Style::Body })
                    .click(press(format!("room-{i}")));
            let mut items = vec![label.fixed(86)];
            if i != 2 {
                items.push(slider(format!("level-{i}"), self.levels[i], active && self.muted));
                items.push(Node::text((self.levels[i] / 10).to_string(), Style::Small).fixed(21));
            } else {
                items.push(
                    Node::new(Kind::Row(Stack {
                        justify: Align::End,
                        children: vec![icon("down", Icon::Minus, 23, false), icon("up", Icon::Add, 23, false)],
                        gap: 5,
                        ..Stack::default()
                    }))
                    .fill(),
                );
            }
            let button = |text: &str, act: &str| Node::new(Kind::Capsule { text: text.into() }).click(press(format!("{act}-{i}")));
            if !active && i != 2 {
                items.push(button(if self.group[i] { "移出" } else { "一起播放" }, "group"));
            }
            children.push(Node::row(7, items).high(28));
            if i >= 2 && !active {
                children.push(
                    Node::row(
                        4,
                        vec![Node::text("正在播放「夜航」", Style::Small).fill(), button("转到这里", "transfer"), button("切换", "room")],
                    )
                    .high(24),
                );
            }
        }
        Node::new(Kind::Scroll { id: "outputs".into(), children }).high(84)
    }

    fn layout(&self) -> Layout {
        let fallback = Node::column(4, vec![Node::text("远岸来信", Style::Strong), Node::text("没有歌词", Style::Secondary)]).high(72);
        let lines = Node::new(Kind::Lines { three: true, fallback: Box::new(fallback) }).high(84);
        let right = Node::new(Kind::Column(Stack {
            align: Align::Stretch,
            pad: [0, 12, 0, 14],
            children: vec![Node::view("rooms", 500, lines, self.rooms())],
            ..Stack::default()
        }))
        .fill()
        .high(96);
        let root = row(0, vec![self.left(), Node::new(Kind::Divider { horizontal: false }), right]);
        let mut tree = Layout::new(96, root);
        tree.progress = Some(Progress { at: self.now(), of: LENGTH, moves: self.playing, seeks: true });
        if self.track != 2 {
            let words = [
                "海风吹过沉睡的街灯",
                "带着没有寄出去的信",
                "潮水退到很远的地方",
                "月亮替我们守着空椅子",
                "等第一班船慢慢靠岸",
                "再沿着潮声走回家",
            ];
            tree.lines =
                words.into_iter().zip([0, 60_000, 90_000, 120_000, 150_000, 200_000]).map(|(s, at)| Line { at, text: s.into(), ..Line::default() }).collect();
        }
        tree
    }

    pub fn show(&self, host: &Host) {
        let cover = std::fs::read(host.data_dir().join("strip.png")).unwrap_or_else(|_| night());
        host.blocks(self.layout(), &[&cover]);
    }
}

/// A small 24-bit bitmap for a fresh installation with no strip.png.
fn night() -> Vec<u8> {
    const SIDE: i32 = 144;
    let mut bmp = vec![0; 54];
    bmp[..2].copy_from_slice(b"BM");
    bmp[2..6].copy_from_slice(&(54 + SIDE * SIDE * 3).to_le_bytes());
    bmp[10] = 54;
    bmp[14] = 40;
    bmp[18..22].copy_from_slice(&SIDE.to_le_bytes());
    bmp[22..26].copy_from_slice(&SIDE.to_le_bytes());
    bmp[26] = 1;
    bmp[28] = 24;
    for y in (0..SIDE).rev() {
        for x in 0..SIDE {
            let radius = (x - 96).pow(2) + (y - 43).pow(2);
            let wave = (x as f32 / 23.).sin() * 6.;
            let pixel = if y as f32 > 110. - wave {
                [84, 35, 33]
            } else if y as f32 > 91. - wave {
                [126, 56, 58]
            } else if radius < 342 {
                [195, 241, 254]
            } else if radius < 930 {
                [154, 86, 92]
            } else {
                [87 + (y * 2 / 3) as u8, 32 + y as u8 / 3, 28 + y as u8 / 3]
            };
            bmp.extend(pixel);
        }
    }
    bmp
}

#[test]
fn examples_fit_and_controls_change_the_next_tree() {
    for case in ["normal", "long", "empty", "muted", "steps", "group"] {
        let mut player = Player::new(case);
        let mut tree = player.layout();
        tree.images = vec![123];
        assert!(tree.fits(123), "{case}");
        assert_eq!(tree.lines.is_empty(), case == "empty");
        assert_eq!(tree.has_slider("main"), case != "steps");
        player.act(Act::Pressed { button: "group-1".into() });
        assert_eq!(player.group[1], case != "group");
        player.act(Act::ItemSet { item: "level-1".into(), value: 731, done: true });
        assert_eq!(player.levels[1], 731);
    }
}
/// A strip whose picture moves.
pub(super) fn moving(host: &Host) {
    let comet = crate::settings::COMET;
    let picture = Kind::Moving(ft_plugin_guest::core::moving::Moving { index: 0, dark: Some(1), frames: comet.frames });
    let root = Node::new(Kind::Row(Stack { children: vec![Node::new(picture).fixed(48).high(48), Node::text("自带动画", Style::Strong).fill()], gap: 12, pad: [0, 14, 0, 14], ..Stack::default() }));
    host.blocks(Layout::new(64, root), &[comet.light, comet.dark]);
}

