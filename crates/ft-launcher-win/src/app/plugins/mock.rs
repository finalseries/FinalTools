//! The mock plug-in of the test builds: a plug-in written in Rust that stands where an installed one's process stands
//! ([`Running`]), so the panel can be driven and walked through without one. It echoes: the typed
//! input, the files dropped on it (each read back through the program, its size shown), the text submitted in its
//! field, how many characters its masked field holds; it sends a picture of its own on request, writes a file next
//! to the last dropped one and shows its folder, runs out of time on 超时, works until it is stopped on 忙, and closes
//! itself on its 关闭 button. 写文件 is enabled only once a file is dropped, so a walk with the mock never writes into
//! the person's Downloads folder.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use ft_plugin_core::manifest::Plugin;
use ft_plugin_core::process::AskFrom;
use ft_plugin_core::protocol::{Answer, FileId, FileOutcome, HttpOutcome, Level, PictureId, RequestId, SaveOutcome, WriteOutcome};
use ft_plugin_core::ui::{Event, Kind, ListRow, Node, Picture, RowButton, TextStyle, Tree};
use ft_plugin_core::version::Version;
use ft_plugin_core::API;
use ft_plugin_host::{Action, Dropped, Record};

use super::{Fault, Opener, Running, Runtime, Start, Stop};

pub const ID: &str = "mock-echo";
/// Typed in the input window to summon it: an ASCII word and a Chinese one (an input method passes the Chinese one
/// through as it is).
pub const KEYWORDS: [&str; 2] = ["mock", "插件测试"];
/// The file 写文件 writes.
pub const WRITE_NAME: &str = "回声.txt";
/// How long 忙 works before it runs out of time itself, as the host's limit would end it.
const BUSY_FOR: Duration = Duration::from_secs(60);
/// How long 超时 works before it runs out of time.
const TIMEOUT_AFTER: Duration = Duration::from_millis(300);

pub struct MockRuntime {
    pub(super) plugins: Vec<Plugin>,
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
            amounts: Vec::new(),
            entry: "mock.exe".into(),
            panel: true,
            background: false,
            may_stay: false,
            large: false,
            lines: false,
            gauges: false,
            strip: false,
            settings: false,
            previews: false,
            answers: None,
            hosted: false,
            icon: None,
            app: None,
            account: None,
            close_first: false,
            memory: None,
            removal: None,
            en: None,
        };
        MockRuntime { plugins: vec![plugin] }
    }

    /// One that also answers in the result list ([`Mock::ask`]).
    #[cfg(test)]
    pub fn answering() -> MockRuntime {
        use ft_plugin_core::manifest::{Answers, Typed};
        use ft_plugin_core::script::Scripts;
        let mut mock = MockRuntime::new();
        mock.plugins[0].answers = Some(Answers { attached: Some(2_000), typed: Some(Typed::Latin), scripts: Scripts::named(["kana", "han"]) });
        mock
    }
}

impl Runtime for MockRuntime {
    fn plugins(&self) -> &[Plugin] {
        &self.plugins
    }

    fn icon(&self, _: &str) -> Option<Vec<u8>> {
        None
    }

    fn opener(&self, id: &str) -> Option<Opener> {
        (id == ID).then(|| {
            Box::new(|Start { stop, .. }: Start| {
                let mock = Mock { stop, ..Mock::default() };
                let first = vec![Action::Ui(mock.tree())];
                Ok((Box::new(mock) as Box<dyn Running>, first))
            }) as Opener
        })
    }
}

#[derive(Default)]
struct Mock {
    stop: Stop,
    asks: u32,
    /// The answer the panel was opened from.
    answer: Option<u32>,
    input: String,
    files: BTreeMap<FileId, Dropped>,
    next_file: u32,
    submitted: Vec<String>,
    /// The characters in the masked field.
    key_chars: usize,
    /// The picture it sent is shown instead of the last dropped file.
    sent_picture: bool,
    pictures: BTreeMap<PictureId, Vec<u8>>,
    next_request: u32,
    /// The file it wrote, as the program wrote it.
    written: Option<PathBuf>,
}

impl Running for Mock {
    fn open(&mut self, answer: Option<u32>, _record: Option<Record>) -> Result<Vec<Action>, Fault> {
        (self.answer, self.input) = (answer, String::new());
        Ok(vec![Action::Ui(self.tree())])
    }

    /// `食べる` and words beginning with `love` mean something, as does the sum `20/3`, `offer` is something it can do, over `crash` it goes, and to `slow` it never
    /// says anything.
    fn ask(&mut self, text: &str, _from: AskFrom) -> Result<(Option<u32>, Vec<Action>), Fault> {
        self.asks += 1;
        let answer = match text.split_whitespace().next().unwrap_or_default() {
            "crash" => return Err(Fault::Exited),
            "slow" => return Ok((Some(self.asks), Vec::new())),
            "offer" => Some(Answer { title: "翻译".into(), text: "按 Enter 才会发送".into(), offer: true, ..Answer::default() }),
            "食べる" => Some(Answer { title: "食べる".into(), text: "吃".into(), ..Answer::default() }),
            "爱" => Some(Answer { title: "爱".into(), text: "love".into(), ..Answer::default() }),
            word if word.starts_with("love") => Some(Answer { title: word.into(), note: "/lʌv/".into(), text: "爱".into(), enter: "细看".into(), offer: false }),
            "20/3" => Some(Answer { title: "20/3".into(), text: "三分之二十".into(), ..Answer::default() }),
            _ => None,
        };
        Ok((Some(self.asks), vec![Action::Answer { ask: self.asks, answer }]))
    }

    fn input(&mut self, text: &str) -> Result<Vec<Action>, Fault> {
        self.input = text.to_string();
        Ok(vec![Action::Ui(self.tree())])
    }

    fn event(&mut self, event: Event) -> Result<Vec<Action>, Fault> {
        let mut out = Vec::new();
        match event {
            Event::Clicked { id } => match id.as_str() {
                "clear" => {
                    self.files.clear();
                    self.submitted.clear();
                    self.sent_picture = false;
                }
                "picture" => {
                    self.pictures.insert(PictureId(1), gradient_bmp(64, 32));
                    out.push(Action::Picture(PictureId(1)));
                    self.sent_picture = true;
                }
                "write" => {
                    self.next_request += 1;
                    let beside = self.files.values().last().map(|f| f.path.clone());
                    out.push(Action::Write { request: RequestId(self.next_request), name: WRITE_NAME.into(), bytes: "回声插件写的文件\r\n".as_bytes().to_vec(), beside });
                }
                "reveal" => out.extend(self.written.clone().map(|path| Action::Reveal { path })),
                "timeout" => {
                    std::thread::sleep(TIMEOUT_AFTER);
                    return Err(Fault::Time);
                }
                "busy" => {
                    let start = Instant::now();
                    while start.elapsed() < BUSY_FOR {
                        if self.stop.is_stopped() {
                            return Err(Fault::Cancelled);
                        }
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    return Err(Fault::Time);
                }
                "close" => return Ok(vec![Action::Close]),
                _ => {}
            },
            Event::Changed { id, value } if id == "key" => self.key_chars = value.chars().count(),
            Event::Changed { .. } | Event::Slid { .. } | Event::Chosen { .. } | Event::TileClicked { .. } | Event::SpotClicked { .. } | Event::SliceClicked { .. } | Event::Switched { .. } | Event::Acted { .. } | Event::LinkClicked { .. } | Event::Key { .. } => {}
            Event::Submitted { id, value } if id == "name" => self.submitted.push(value),
            Event::Submitted { .. } | Event::Entered { .. } => {}
            Event::Dropped { .. } => {}
            Event::RowClicked { row, .. } => {
                let name = self.files.iter().find(|(f, _)| row_id(**f) == row).map(|(_, d)| d.name.clone()).unwrap_or(row);
                out.push(Action::Notify { text: format!("选了 {name}"), level: Level::Info });
            }
            Event::RowButton { row, button, .. } => {
                if button == "remove" {
                    self.files.retain(|f, _| row_id(*f) != row);
                }
            }
        }
        out.push(Action::Ui(self.tree()));
        Ok(out)
    }

    fn drop_files(&mut self, _zone: &str, files: Vec<Dropped>) -> Result<Vec<Action>, Fault> {
        let mut out = Vec::new();
        for (k, d) in files.into_iter().enumerate() {
            self.next_file += 1;
            let file = FileId(self.next_file);
            if k == 0 {
                self.next_request += 1;
                out.push(Action::Read { request: RequestId(self.next_request), file, path: d.path.clone() });
            }
            self.files.insert(file, d);
        }
        self.sent_picture = false;
        out.push(Action::Ui(self.tree()));
        Ok(out)
    }

    fn file_read(&mut self, _request: RequestId, outcome: FileOutcome, bytes: Vec<u8>) -> Result<Vec<Action>, Fault> {
        let (text, level) = match outcome {
            FileOutcome::Data { size } if size as usize == bytes.len() => (format!("读到 {size} 字节"), Level::Info),
            FileOutcome::Data { size } => (format!("读到 {size} 字节，但只收到 {}", bytes.len()), Level::Error),
            FileOutcome::Refused => ("没有读取文件的权限".to_string(), Level::Warning),
            FileOutcome::Missing => ("文件不见了".to_string(), Level::Warning),
            FileOutcome::TooLarge { size } => (format!("文件太大：{size} 字节"), Level::Warning),
            FileOutcome::Failed => ("读取失败".to_string(), Level::Error),
        };
        Ok(vec![Action::Notify { text, level }, Action::Ui(self.tree())])
    }

    fn written(&mut self, _request: RequestId, outcome: Result<PathBuf, WriteOutcome>) -> Result<Vec<Action>, Fault> {
        let (text, level) = match outcome {
            Ok(path) => {
                let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                self.written = Some(path);
                (format!("已写出 {name}"), Level::Info)
            }
            Err(why) => (format!("写出失败：{why:?}"), Level::Error),
        };
        Ok(vec![Action::Notify { text, level }, Action::Ui(self.tree())])
    }

    fn http(&mut self, _request: RequestId, _outcome: HttpOutcome, _body: Vec<u8>) -> Result<Vec<Action>, Fault> {
        Ok(Vec::new())
    }

    fn saved(&mut self, _request: RequestId, _outcome: SaveOutcome) -> Result<Vec<Action>, Fault> {
        Ok(Vec::new())
    }

    fn close(&mut self) -> Result<Vec<Action>, Fault> {
        Ok(Vec::new())
    }

    fn picture(&self, id: PictureId) -> Option<Vec<u8>> {
        self.pictures.get(&id).cloned()
    }

    fn file(&self, id: FileId) -> Option<Dropped> {
        self.files.get(&id).cloned()
    }
}

fn row_id(f: FileId) -> String {
    format!("f{}", f.0)
}

fn node(id: &str, kind: Kind) -> Node {
    Node { id: id.into(), kind }
}

fn button(id: &str, label: &str, enabled: bool) -> Node {
    node(id, Kind::Button { label: label.into(), enabled, strong: false })
}

impl Mock {
    fn tree(&self) -> Tree {
        let rows: Vec<ListRow> = self
            .files
            .iter()
            .map(|(f, d)| ListRow {
                id: row_id(*f),
                icon: Some(Picture::File { file: *f }),
                title: d.name.clone(),
                subtitle: format!("{} 字节", d.size),
                right: d.name.rsplit_once('.').map(|(_, e)| e.to_uppercase()).unwrap_or_default(),
                buttons: vec![RowButton { id: "remove".into(), label: "移除".into() }],
            })
            .collect();
        let last = self.files.keys().last().copied();
        let preview = if self.sent_picture {
            Some(node("preview", Kind::Picture { picture: Picture::Sent { picture: PictureId(1) }, caption: "插件发来的图".into(), large: false, spots: vec![] }))
        } else {
            last.map(|f| node("preview", Kind::Picture { picture: Picture::File { file: f }, caption: self.files[&f].name.clone(), large: false, spots: vec![] }))
        };
        let progress = if self.files.is_empty() { None } else { Some((self.files.len() as f32 / 4.0).min(1.0)) };
        let mut children = vec![
            node("title", Kind::Text { text: "回声插件（测试）".into(), style: TextStyle::Title }),
            node("input", Kind::Text { text: format!("输入：{}{}", self.input, self.answer.map(|n| format!("（答案 {n}）")).unwrap_or_default()), style: TextStyle::Hint }),
            node(
                "bar",
                Kind::Row {
                    children: vec![
                        node("name", Kind::TextField { value: String::new(), placeholder: "输入文字后按 Enter".into(), masked: false }),
                        button("clear", "清空", true),
                        button("picture", "发图", true),
                        button("close", "关闭", true),
                        button("off", "停用", false),
                    ],
                },
            ),
            node(
                "bar2",
                Kind::Row {
                    children: vec![
                        node("key", Kind::TextField { value: String::new(), placeholder: "密钥（遮罩显示）".into(), masked: true }),
                        button("write", "写文件", !self.files.is_empty()),
                        button("reveal", "打开所在文件夹", self.written.is_some()),
                        button("timeout", "超时", true),
                        button("busy", "忙", true),
                    ],
                },
            ),
            node(
                "drop",
                Kind::DropZone {
                    label: "把图片拖到这里（png、jpg、gif、bmp、webp）".into(),
                    accept: ["png", "jpg", "jpeg", "gif", "bmp", "webp"].iter().map(|e| e.to_string()).collect(),
                    multiple: true,
                    slim: false,
                },
            ),
            node("files", Kind::List { rows }),
            node("progress", Kind::Progress { value: progress }),
        ];
        children.extend(preview);
        children.push(node("sep", Kind::Divider));
        let submitted = if self.submitted.is_empty() { "还没有提交".to_string() } else { format!("已提交：{}", self.submitted.join("、")) };
        children.push(node("submitted", Kind::Text { text: submitted, style: TextStyle::Body }));
        children.push(node("key-length", Kind::Text { text: format!("密钥 {} 个字", self.key_chars), style: TextStyle::Hint }));
        Tree { root: node("root", Kind::Column { children }) }
    }
}

/// A 24-bit BMP of `width` x `height` pixels, red rising left to right and green top to bottom.
pub(super) fn gradient_bmp(width: u32, height: u32) -> Vec<u8> {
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

    #[test]
    fn its_tree_passes_the_check() {
        let mock = Mock::default();
        assert_eq!(mock.tree().check(), Ok(()));
    }
}
