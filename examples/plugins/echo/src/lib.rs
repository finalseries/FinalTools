//! The example plug-in. It shows a title, what was typed after the keyword, a drop zone that takes any file and a
//! list with one row per dropped file: the name, the size the host reported, and once the file is read, how many
//! bytes arrived. 清空 empties the list. It is what the host crate's tests load, and the model of a plug-in for the
//! document.

use ft_plugin_guest::core::protocol::{FileId, FileOutcome, FromPlugin, Level, RequestId, ToPlugin};
use ft_plugin_guest::core::ui::{Event, Kind, ListRow, Node, RowButton, TextStyle, Tree};
use ft_plugin_guest::{Host, Plugin};

#[derive(Default)]
pub struct Echo {
    typed: String,
    files: Vec<Entry>,
    next_request: u32,
}

struct Entry {
    file: FileId,
    name: String,
    size: u64,
    /// The request its read went out under, until the answer came.
    request: Option<RequestId>,
    /// How many bytes the host handed over, or what went wrong.
    read: Option<Result<usize, String>>,
}

impl Plugin for Echo {
    fn handle(&mut self, message: ToPlugin, payload: &[u8], host: &mut Host) {
        match message {
            ToPlugin::Open { .. } => {}
            ToPlugin::Input { text } => self.typed = text,
            ToPlugin::Event { event } => match event {
                Event::Dropped { files, .. } => {
                    for f in files {
                        let request = RequestId(self.next_request);
                        self.next_request = self.next_request.wrapping_add(1);
                        host.send(&FromPlugin::Read { request, file: f.file }, &[]);
                        self.files.push(Entry { file: f.file, name: f.name, size: f.size, request: Some(request), read: None });
                    }
                }
                Event::Clicked { id } if id == "clear" => self.files.clear(),
                Event::RowButton { button, row, .. } if button == "remove" => {
                    self.files.retain(|e| e.file.0.to_string() != row);
                }
                _ => {}
            },
            ToPlugin::File { request, outcome } => {
                if let Some(entry) = self.files.iter_mut().find(|e| e.request == Some(request)) {
                    entry.request = None;
                    entry.read = Some(match outcome {
                        FileOutcome::Data { size } if size == payload.len() as u64 => Ok(payload.len()),
                        FileOutcome::Data { size } => Err(format!("说有 {size} 字节，收到 {}", payload.len())),
                        FileOutcome::Refused => Err("没有读取权限".into()),
                        FileOutcome::Missing => Err("文件不见了".into()),
                        FileOutcome::TooLarge { size } => Err(format!("太大（{size} 字节）")),
                        FileOutcome::Failed => Err("读不了".into()),
                    });
                    if matches!(entry.read, Some(Err(_))) {
                        host.notify(&format!("{}：读取失败", entry.name), Level::Warning);
                    }
                }
            }
            ToPlugin::Written { .. } | ToPlugin::Http { .. } => {}
            ToPlugin::Close => {
                host.close();
                return;
            }
        }
        host.ui(self.tree());
    }
}

impl Echo {
    fn tree(&self) -> Tree {
        let mut children = vec![
            Node { id: "title".into(), kind: Kind::Text { text: "Echo".into(), style: TextStyle::Title } },
            Node { id: "typed".into(), kind: Kind::Text { text: if self.typed.is_empty() { "在关键字后面输入文字，这里会原样显示。".into() } else { self.typed.clone() }, style: TextStyle::Hint } },
            Node { id: "drop".into(), kind: Kind::DropZone { label: "把文件拖到这里".into(), accept: vec![], multiple: true } },
        ];
        if !self.files.is_empty() {
            let rows = self
                .files
                .iter()
                .map(|e| ListRow {
                    id: e.file.0.to_string(),
                    icon: None,
                    title: e.name.clone(),
                    subtitle: match &e.read {
                        None => "正在读取…".into(),
                        Some(Ok(n)) => format!("读到 {n} 字节"),
                        Some(Err(why)) => why.clone(),
                    },
                    right: size_text(e.size),
                    buttons: vec![RowButton { id: "remove".into(), label: "移除".into() }],
                })
                .collect();
            children.push(Node { id: "files".into(), kind: Kind::List { rows } });
            children.push(Node { id: "clear".into(), kind: Kind::Button { label: "清空".into(), enabled: true } });
        }
        Tree { root: Node { id: "root".into(), kind: Kind::Column { children } } }
    }
}

/// `1.2 MB`, `340 KB`, `12 B`.
fn size_text(size: u64) -> String {
    const KB: u64 = 1024;
    const MB: u64 = KB * 1024;
    if size >= MB {
        format!("{:.1} MB", size as f64 / MB as f64)
    } else if size >= KB {
        format!("{} KB", size / KB)
    } else {
        format!("{size} B")
    }
}

ft_plugin_guest::plugin!(Echo);

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use ft_plugin_guest::core::ui::DroppedFile;
    use ft_plugin_guest::{deliver, sent};

    fn ui(out: &[(FromPlugin, Vec<u8>)]) -> &Tree {
        match &out.last().unwrap().0 {
            FromPlugin::Ui { tree } => tree,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn open_shows_the_panel_and_a_drop_asks_to_read_each_file() {
        let mut echo = Echo::default();
        deliver(&mut echo, ToPlugin::Open { api: 1 }, &[]);
        let out = sent();
        assert_eq!(out.len(), 1);
        assert!(ui(&out).find("drop").is_some());
        assert!(ui(&out).find("files").is_none());
        let files = vec![DroppedFile { file: FileId(1), name: "a.png".into(), size: 1200 }, DroppedFile { file: FileId(2), name: "b.txt".into(), size: 3 * 1024 * 1024 }];
        deliver(&mut echo, ToPlugin::Event { event: Event::Dropped { id: "drop".into(), files } }, &[]);
        let out = sent();
        assert_eq!(out[0].0, FromPlugin::Read { request: RequestId(0), file: FileId(1) });
        assert_eq!(out[1].0, FromPlugin::Read { request: RequestId(1), file: FileId(2) });
        let tree = ui(&out);
        assert_eq!(tree.check(), Ok(()));
        let Kind::List { rows } = &tree.find("files").unwrap().kind else { panic!() };
        assert_eq!((rows[0].title.as_str(), rows[0].right.as_str(), rows[0].subtitle.as_str()), ("a.png", "1 KB", "正在读取…"));
        assert_eq!(rows[1].right, "3.0 MB");
        deliver(&mut echo, ToPlugin::File { request: RequestId(0), outcome: FileOutcome::Data { size: 1200 } }, &[7u8; 1200]);
        let out = sent();
        let Kind::List { rows } = &ui(&out).find("files").unwrap().kind else { panic!() };
        assert_eq!(rows[0].subtitle, "读到 1200 字节");
        deliver(&mut echo, ToPlugin::File { request: RequestId(1), outcome: FileOutcome::Refused }, &[]);
        let out = sent();
        assert_eq!(out[0].0, FromPlugin::Notify { text: "b.txt：读取失败".into(), level: Level::Warning });
        deliver(&mut echo, ToPlugin::Event { event: Event::RowButton { list: "files".into(), row: "1".into(), button: "remove".into() } }, &[]);
        let out = sent();
        let Kind::List { rows } = &ui(&out).find("files").unwrap().kind else { panic!() };
        assert_eq!(rows.len(), 1);
        deliver(&mut echo, ToPlugin::Event { event: Event::Clicked { id: "clear".into() } }, &[]);
        let out = sent();
        assert!(ui(&out).find("files").is_none());
        deliver(&mut echo, ToPlugin::Close, &[]);
        assert_eq!(sent().last().unwrap().0, FromPlugin::Close);
    }

    #[test]
    fn typed_text_is_echoed() {
        let mut echo = Echo::default();
        deliver(&mut echo, ToPlugin::Input { text: "你好".into() }, &[]);
        let out = sent();
        assert_eq!(ui(&out).find("typed").unwrap().kind, Kind::Text { text: "你好".into(), style: TextStyle::Hint });
        assert_eq!(size_text(12), "12 B");
    }
}
