//! The mock plug-in of the test builds: a plug-in written in Rust against the same protocol a WebAssembly plug-in
//! speaks, so the panel can be driven and walked through before the host crate is wired in. It echoes: the typed
//! input, the files dropped on it (each read back through the host, its size shown), the text submitted in its
//! field; it sends a picture of its own on request, and closes itself on its 关闭 button.

use ft_plugin_core::manifest::{Files, Plugin};
use ft_plugin_core::protocol::{FileOutcome, FromPlugin, Level, PictureId, RequestId, ToPlugin};
use ft_plugin_core::ui::{DroppedFile, Event, Kind, ListRow, Node, Picture, RowButton, TextStyle, Tree};
use ft_plugin_core::version::Version;
use ft_plugin_core::API;

use super::{Instance, Runtime};

pub const ID: &str = "mock-echo";
/// Typed in the input window to summon it: an ASCII word and a Chinese one (an input method passes the Chinese one
/// through as it is).
pub const KEYWORDS: [&str; 2] = ["mock", "插件测试"];

pub struct MockRuntime {
    plugins: Vec<Plugin>,
}

impl Default for MockRuntime {
    fn default() -> MockRuntime {
        MockRuntime::new()
    }
}

impl MockRuntime {
    pub fn new() -> MockRuntime {
        let plugin = Plugin {
            api: API,
            id: ID.into(),
            name: "回声（测试插件）".into(),
            version: Version::parse("0.1.0").expect("a version"),
            author: "FinalTools".into(),
            description: "测试用：回显输入、拖入的文件与提交的文字。".into(),
            keywords: KEYWORDS.iter().map(|k| k.to_string()).collect(),
            entry: "mock.wasm".into(),
            files: Files { read: true, write: false },
            net: Vec::new(),
            icon: None,
        };
        MockRuntime { plugins: vec![plugin] }
    }
}

impl Runtime for MockRuntime {
    fn plugins(&self) -> &[Plugin] {
        &self.plugins
    }

    fn icon(&self, _: &str) -> Option<Vec<u8>> {
        None
    }

    fn open(&mut self, id: &str) -> Option<Box<dyn Instance>> {
        (id == ID).then(|| Box::new(Mock::default()) as Box<dyn Instance>)
    }
}

#[derive(Default)]
struct Mock {
    input: String,
    files: Vec<DroppedFile>,
    submitted: Vec<String>,
    /// The picture it sent is shown instead of the last dropped file.
    sent_picture: bool,
    next_request: u32,
    /// What the last read came back as, for the notice.
    read: Option<String>,
}

impl Instance for Mock {
    fn handle(&mut self, message: ToPlugin, payload: &[u8]) -> Vec<(FromPlugin, Vec<u8>)> {
        let mut out = Vec::new();
        match message {
            ToPlugin::Open { .. } => {}
            ToPlugin::Close => return out,
            ToPlugin::Input { text } => self.input = text,
            ToPlugin::Event { event } => match event {
                Event::Clicked { id } => match id.as_str() {
                    "clear" => {
                        self.files.clear();
                        self.submitted.clear();
                        self.sent_picture = false;
                        self.read = None;
                    }
                    "picture" => {
                        out.push((FromPlugin::Picture { picture: PictureId(1) }, gradient_bmp(64, 32)));
                        self.sent_picture = true;
                    }
                    "close" => return vec![(FromPlugin::Close, Vec::new())],
                    _ => {}
                },
                Event::Changed { .. } => {}
                Event::Submitted { value, .. } => self.submitted.push(value),
                Event::Dropped { files, .. } => {
                    if let Some(first) = files.first() {
                        self.next_request += 1;
                        out.push((FromPlugin::Read { request: RequestId(self.next_request), file: first.file }, Vec::new()));
                    }
                    self.files.extend(files);
                    self.sent_picture = false;
                }
                Event::RowClicked { row, .. } => {
                    let name = self.files.iter().find(|f| row_id(f) == row).map(|f| f.name.clone()).unwrap_or(row);
                    out.push((FromPlugin::Notify { text: format!("选了 {name}"), level: Level::Info }, Vec::new()));
                }
                Event::RowButton { row, button, .. } => {
                    if button == "remove" {
                        self.files.retain(|f| row_id(f) != row);
                    }
                }
            },
            ToPlugin::File { outcome, .. } => {
                let (text, level) = match outcome {
                    FileOutcome::Data { size } if size as usize == payload.len() => (format!("读到 {size} 字节"), Level::Info),
                    FileOutcome::Data { size } => (format!("读到 {size} 字节，但只收到 {}", payload.len()), Level::Error),
                    FileOutcome::Refused => ("没有读取文件的权限".to_string(), Level::Warning),
                    FileOutcome::Missing => ("文件不见了".to_string(), Level::Warning),
                    FileOutcome::TooLarge { size } => (format!("文件太大：{size} 字节"), Level::Warning),
                    FileOutcome::Failed => ("读取失败".to_string(), Level::Error),
                };
                self.read = Some(text.clone());
                out.push((FromPlugin::Notify { text, level }, Vec::new()));
            }
            ToPlugin::Written { .. } | ToPlugin::Http { .. } => {}
        }
        out.push((FromPlugin::Ui { tree: self.tree() }, Vec::new()));
        out
    }
}

fn row_id(f: &DroppedFile) -> String {
    format!("f{}", f.file.0)
}

fn node(id: &str, kind: Kind) -> Node {
    Node { id: id.into(), kind }
}

impl Mock {
    fn tree(&self) -> Tree {
        let rows: Vec<ListRow> = self
            .files
            .iter()
            .map(|f| ListRow {
                id: row_id(f),
                icon: Some(Picture::File { file: f.file }),
                title: f.name.clone(),
                subtitle: format!("{} 字节", f.size),
                right: f.name.rsplit_once('.').map(|(_, e)| e.to_uppercase()).unwrap_or_default(),
                buttons: vec![RowButton { id: "remove".into(), label: "移除".into() }],
            })
            .collect();
        let preview = if self.sent_picture {
            Some(node("preview", Kind::Picture { picture: Picture::Sent { picture: PictureId(1) }, caption: "插件发来的图".into() }))
        } else {
            self.files.last().map(|f| node("preview", Kind::Picture { picture: Picture::File { file: f.file }, caption: f.name.clone() }))
        };
        let progress = if self.files.is_empty() { None } else { Some((self.files.len() as f32 / 4.0).min(1.0)) };
        let mut children = vec![
            node("title", Kind::Text { text: "回声插件（测试）".into(), style: TextStyle::Title }),
            node("input", Kind::Text { text: format!("输入：{}", self.input), style: TextStyle::Hint }),
            node(
                "bar",
                Kind::Row {
                    children: vec![
                        node("name", Kind::TextField { value: String::new(), placeholder: "输入文字后按 Enter".into() }),
                        node("clear", Kind::Button { label: "清空".into(), enabled: true }),
                        node("picture", Kind::Button { label: "发图".into(), enabled: true }),
                        node("close", Kind::Button { label: "关闭".into(), enabled: true }),
                        node("off", Kind::Button { label: "停用".into(), enabled: false }),
                    ],
                },
            ),
            node(
                "drop",
                Kind::DropZone {
                    label: "把图片拖到这里（png、jpg、gif、bmp、webp）".into(),
                    accept: ["png", "jpg", "jpeg", "gif", "bmp", "webp"].iter().map(|e| e.to_string()).collect(),
                    multiple: true,
                },
            ),
            node("files", Kind::List { rows }),
            node("progress", Kind::Progress { value: progress }),
        ];
        children.extend(preview);
        children.push(node("sep", Kind::Divider));
        let submitted = if self.submitted.is_empty() { "还没有提交".to_string() } else { format!("已提交：{}", self.submitted.join("、")) };
        children.push(node("submitted", Kind::Text { text: submitted, style: TextStyle::Body }));
        Tree { root: node("root", Kind::Column { children }) }
    }
}

/// A 24-bit BMP of `width` x `height` pixels, red rising left to right and green top to bottom.
fn gradient_bmp(width: u32, height: u32) -> Vec<u8> {
    let row = (width * 3).div_ceil(4) * 4;
    let pixels = row * height;
    let mut out = Vec::with_capacity(54 + pixels as usize);
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&(54 + pixels).to_le_bytes());
    out.extend_from_slice(&[0, 0, 0, 0]);
    out.extend_from_slice(&54u32.to_le_bytes());
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(width as i32).to_le_bytes());
    out.extend_from_slice(&(height as i32).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&24u16.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&pixels.to_le_bytes());
    out.extend_from_slice(&2835u32.to_le_bytes());
    out.extend_from_slice(&2835u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    for y in 0..height {
        for x in 0..width {
            let r = (x * 255 / width.max(1)) as u8;
            let g = (y * 255 / height.max(1)) as u8;
            out.extend_from_slice(&[64, g, r]);
        }
        out.extend(std::iter::repeat_n(0, (row - width * 3) as usize));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bmp_it_sends_is_a_picture() {
        let bytes = gradient_bmp(64, 32);
        let p = ft_ui::picture::Picture::from_encoded(&bytes).expect("a BMP");
        assert_eq!(p.size(), (64, 32));
    }

    #[test]
    fn its_manifest_passes_the_check() {
        let runtime = MockRuntime::new();
        let m = runtime.plugins()[0].to_manifest();
        assert_eq!(ft_plugin_core::manifest::check(&m).map(|p| p.id), Ok(ID.to_string()));
    }
}
