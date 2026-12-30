//! The example's settings in 我的扩展: one row of each kind, previews drawn by the host, a page below the first and the ways a
//! change goes wrong. They are kept in `settings.txt` in the plug-in's folder, a line each, in use from the moment they are set.
use ft_plugin_guest::core::blocks::{Layout, Line, Node, Progress, Style as TextStyle};
use ft_plugin_guest::core::moving::Frames;
use ft_plugin_guest::core::protocol::{Gauge, Glow, GlowLook, Level, Ring};
use ft_plugin_guest::core::settings::{Confirm, Group, Kind, Page, Place, Preview, Style, Value};
use ft_plugin_guest::Moving;
use std::path::{Path, PathBuf};

const LOOKS: [(&str, &str, GlowLook); 5] =
    [("stripes", "警示条纹", GlowLook::Stripes), ("crumble", "消散", GlowLook::Crumble), ("dust", "星尘", GlowLook::Dust), ("count", "倒数", GlowLook::Count), ("fuse", "引线", GlowLook::Fuse)];
/// A look of its own beside those FinalTools has: two dots that go round, 24 frames of 96 by 96 pixels side by side.
pub(super) const COMET: Moving = Moving { light: include_bytes!("comet.png"), dark: include_bytes!("comet-dark.png"), frames: Frames { count: 24, fps: 12 } };
const OWN: (&str, &str) = ("comet", "彗星（自带动画）");
const STRIPS: [(&str, &str); 3] = [("lyrics", "三行歌词"), ("line", "一行歌词"), ("bar", "只有进度")];

pub(super) struct Settings {
    file: Option<PathBuf>,
    pub rings: bool,
    days: String,
    pub glow: GlowLook,
    /// [`COMET`] is chosen, and `glow` stands in for it where it is not played.
    pub own: bool,
    strip: String,
    room: String,
    language: String,
    name: String,
    /// What was typed is not shown again.
    key: String,
    hotkey: String,
    /// 清空记录 was pressed so many times.
    cleared: u32,
}

impl Default for Settings {
    fn default() -> Settings {
        let [days, strip, room, language, name, key, hotkey] = ["2", "lyrics", "study", "auto", "Echo", "", ""].map(String::from);
        Settings { file: None, rings: false, days, glow: GlowLook::Fuse, own: false, strip, room, language, name, key, hotkey, cleared: 0 }
    }
}

impl Settings {
    /// As they were kept in `folder`; as they are to begin with where nothing was.
    pub fn read(folder: &Path) -> Settings {
        let mut s = Settings { file: (!folder.as_os_str().is_empty()).then(|| folder.join("settings.txt")), ..Settings::default() };
        let kept = s.file.as_ref().and_then(|f| std::fs::read_to_string(f).ok()).unwrap_or_default();
        for (id, value) in kept.lines().filter_map(|l| l.split_once('=')) {
            let _ = s.put(id, value);
        }
        s
    }

    fn put(&mut self, id: &str, value: &str) -> Result<(), String> {
        let to = match id {
            "rings" => {
                self.rings = value == "true";
                return Ok(());
            }
            "glow" => {
                self.own = value == OWN.0;
                if self.own {
                    return Ok(());
                }
                self.glow = LOOKS.iter().find(|l| l.0 == value).map(|l| l.2).ok_or("没有这种样式")?;
                return Ok(());
            }
            "days" => &mut self.days,
            "strip" => &mut self.strip,
            "room" => &mut self.room,
            "language" => &mut self.language,
            "name" => &mut self.name,
            "key" => &mut self.key,
            "hotkey" => &mut self.hotkey,
            _ => return Err("没有这一项".into()),
        };
        *to = value.to_string();
        Ok(())
    }

    pub fn set(&mut self, id: &str, value: &Value) -> Result<(), String> {
        match (id, value) {
            ("clear", Value::Pressed) => {
                self.cleared += 1;
                return Ok(());
            }
            ("name", Value::Text(name)) if name.trim().is_empty() => return Err("名称不能是空的".into()),
            ("key", Value::Text(key)) if !key.is_empty() && !key.starts_with("key-") => return Err("这个密钥不对：它以 key- 开头".into()),
            // As when another program has them.
            ("hotkey", Value::Text(keys)) if keys == "ctrl+alt+x" => return Err("Ctrl+Alt+X 已被另一个程序使用，请换一个".into()),
            (id, Value::On(on)) => self.put(id, &on.to_string())?,
            (id, value) => self.put(id, value.text().unwrap_or_default())?,
        }
        self.keep()
    }

    fn keep(&self) -> Result<(), String> {
        let Some(file) = &self.file else { return Ok(()) };
        let Settings { rings, days, strip, room, language, name, key, hotkey, .. } = self;
        let text = format!("rings={rings}\nglow={}\ndays={days}\nstrip={strip}\nroom={room}\nlanguage={language}\nname={name}\nkey={key}\nhotkey={hotkey}\n", self.glow_id());
        // A key would be kept with `Host::save`, encrypted: this one opens nothing.
        std::fs::write(file, text).map_err(|e| format!("没有保存：{e}"))
    }

    fn glow_id(&self) -> &'static str {
        if self.own {
            return OWN.0;
        }
        LOOKS.iter().find(|l| l.2 == self.glow).map_or("stripes", |l| l.0)
    }

    /// `moves`: this FinalTools plays a picture of the plug-in's own. Where it does not, that look is not offered.
    pub fn page(&self, moves: bool) -> Page {
        let mut page = Page::new();
        let comet = moves.then(|| (page.picture(COMET.light), Some(page.picture(COMET.dark))));
        let mut looks: Vec<Style> = LOOKS.map(|(id, title, look)| Style::glow(id, title, look)).into();
        looks.extend(comet.map(|(light, dark)| Style::around(OWN.0, OWN.1, light, dark, COMET.frames)));
        let chosen = if self.own && !moves { "" } else { self.glow_id() };
        let rings = vec![Ring { value: 64, ..Ring::default() }, Ring { value: 30, level: Level::Warning, mark: None }];
        let glow = Glow { step: 2, left: 20, of: 72, look: self.glow };
        let row = Gauge { rings: if self.rings { rings } else { Vec::new() }, glow: self.rings.then_some(glow), ..Gauge::default() };
        let key = if self.key.is_empty() { ("未填写", Level::Warning) } else { ("已填入", Level::Info) };
        let preview = Preview::gauge(row, None);
        let preview = match comet.filter(|_| self.own && self.rings) {
            Some((light, dark)) => preview.around(light, dark, COMET.frames),
            None => preview,
        };
        page.group(
                Group::new()
                    .preview(preview)
                    .toggle("rings", "在输入栏显示圆环", self.rings)
                    .segments("days", "提前几天提醒", &[(1, "1"), (2, "2"), (3, "3"), (5, "5"), (7, "7")], &self.days)
                    .enabled(self.rings)
                    .styles("glow", "提醒样式", looks, chosen)
                    .enabled(self.rings)
                    .note("越接近重置时间，提醒越明显。"),
            )
            .group(
                Group::titled("输入栏上方")
                    .preview(Preview::layout(Place::AboveInput, layout(&self.strip)))
                    .styles("strip", "样式", STRIPS.map(|(id, title)| Style::new(id, title, layout(id))).into(), &self.strip)
                    .choice("room", "音箱", &[("living", "客厅"), ("study", "书房"), ("bed", "卧室")], &self.room),
            )
            .group(
                Group::titled("连接")
                    .row("account", "密钥与名称", Kind::Link { page: "account".into(), value: key.0.into(), level: key.1 })
                    .hotkey("hotkey", "快捷键", &self.hotkey)
                    .note("快捷键在任何程序里都能用。"),
            )
            .group(Group::titled("歌词语言").list("language", "歌词语言", &[("auto", "跟随歌曲"), ("zh", "中文"), ("en", "English")], &self.language))
            .group(Group::new().panel("editor", "打开编辑器", "").detail("在面板里编辑。").info("cleared", "清空过", &format!("{} 次", self.cleared)).danger("clear", "清空记录…", "这台电脑上的记录会被删除，不能恢复。", "清空"))
            .page(
                "account",
                "密钥与名称",
                vec![
                    Group::new().secret("key", "密钥", !self.key.is_empty(), "key-…").note("密钥只保存在这台电脑上。"),
                    Group::new().text("name", "名称", &self.name, "Echo").row("busy", "检查密钥", busy()),
                ],
            )
    }
}

fn busy() -> Kind {
    Kind::Button { label: "检查".into(), danger: false, busy: true, confirm: None::<Confirm> }
}

/// The same moment of the same song in each look.
fn layout(look: &str) -> Layout {
    use ft_plugin_guest::core::blocks::{Kind as Block, Stack};
    let words = |three| Node::new(Block::Lines { three, fallback: Box::default() }).fill();
    let bar = || Node::new(Block::Progress { remaining: false, times: true }).fill();
    let (height, root) = match look {
        "lyrics" => (84, words(true)),
        "line" => (44, words(false)),
        _ => (52, Node::column(4, vec![Node::text("月光码头", TextStyle::Strong), bar()]).fill()),
    };
    let root = Node::new(Block::Row(Stack { children: vec![root], pad: [0, 14, 0, 14], ..Stack::default() }));
    let line = |at, text: &str| Line { at, text: text.into(), ..Line::default() };
    Layout { progress: Some(Progress { at: 61_000, of: 254_000, moves: false, seeks: false }), lines: vec![line(55_000, "灯塔慢慢亮起来"), line(60_000, "风把船名念了一遍"), line(66_000, "你说再等一等")], ..Layout::new(height, root) }
}

#[cfg(test)]
mod tests {
    use crate::Echo;
    use ft_plugin_guest::core::protocol::{FromPlugin, ToPlugin};
    use ft_plugin_guest::core::settings::{Kind, Page, Trouble, Value};
    use ft_plugin_guest::{deliver, sent};

    fn page() -> Page {
        let (message, payload) = sent().pop().expect("a page");
        assert_eq!(message.check(payload.len()), Ok(()));
        let FromPlugin::Settings { session: 7, page } = message else { panic!("{message:?}") };
        *page
    }

    #[test]
    fn each_change_is_answered_with_the_page_as_it_is() {
        let mut echo = Echo::default();
        deliver(&mut echo, ToPlugin::SettingsOpen { session: 7, record: None }, &[]);
        let first = page();
        assert_eq!(first.row("rings").unwrap().kind, Kind::Switch { on: false });
        assert!(first.row("days").unwrap().off, "what the switch governs");
        let mut set = |id: &str, value| {
            assert!(first.row(id).is_some());
            deliver(&mut echo, ToPlugin::Set { session: 7, id: id.into(), value }, &[]);
            page()
        };
        let on = set("rings", Value::On(true));
        assert_eq!((on.row("rings").unwrap().kind.clone(), on.row("days").unwrap().off), (Kind::Switch { on: true }, false));
        let wrong = set("key", Value::Text("abc".into()));
        assert_eq!(wrong.trouble.as_ref().map(|t: &Trouble| t.row.as_str()), Some("key"));
        assert!(matches!(wrong.row("key").unwrap().kind, Kind::Secret { filled: false, .. }));
        let own = set("glow", Value::Chosen("comet".into()));
        assert_eq!((own.moving().len(), own.images.len()), (2, 2), "in the preview and among the looks");
        assert_eq!(super::Settings::default().page(false).moving(), [], "not where it is not played");
        let right = set("key", Value::Text("key-1".into()));
        assert!(right.trouble.is_none() && matches!(right.row("key").unwrap().kind, Kind::Secret { filled: true, .. }));
        deliver(&mut echo, ToPlugin::SettingsClose { session: 7 }, &[]);
        assert!(sent().is_empty(), "nobody looks at them");
    }
}
