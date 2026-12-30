//! `!rings`: what fills a made-up drive, as rings with a list of the same things. A press on a slice or a row that has
//! something in it goes into it, one on the middle goes out again, and so does Esc until the whole drive is there; the ids stay the same, so FinalTools moves the slices.

use ft_plugin_guest::core::ui::{Action, Event, Kind, ListRow, Node, Slice, ESC, WHOLE};

/// A folder: its name, and what is in it, or how many GB it has.
enum Folder {
    Of(&'static str, &'static [Folder]),
    Has(&'static str, u32),
}

use Folder::{Has, Of};

const DRIVE: Folder = Of(
    "系统盘 (C:)",
    &[
        Of("用户", &[Of("视频", &[Has("旅行", 61), Has("录屏", 38), Has("素材", 27)]), Of("文档", &[Has("扫描件", 22), Has("论文", 9)]), Has("下载", 34), Has("图片", 26)]),
        Of("游戏", &[Has("已安装", 88), Has("创意工坊", 14)]),
        Of("Windows", &[Has("WinSxS", 13), Has("System32", 11), Has("Installer", 8)]),
        Of("Program Files", &[Has("办公", 16), Has("开发", 15), Has("驱动", 7)]),
        Has("其他", 21),
    ],
);

impl Folder {
    fn name(&self) -> &'static str {
        let (Of(name, _) | Has(name, _)) = self;
        name
    }

    fn within(&self) -> &'static [Folder] {
        match self {
            Of(_, within) => within,
            Has(..) => &[],
        }
    }

    fn size(&self) -> u32 {
        match self {
            Of(_, within) => within.iter().map(Folder::size).sum(),
            Has(_, size) => *size,
        }
    }

    /// The slices of what is in it, each named by the way to it.
    fn slices(&self, way: &str, within: Option<u32>, (whole, hue): (u32, Option<u8>), out: &mut Vec<Slice>) {
        for (k, folder) in (0u8..).zip(self.within()) {
            let (id, hue) = (format!("{way}.{k}"), hue.unwrap_or(k));
            let share = (u64::from(folder.size()) * u64::from(WHOLE) / u64::from(whole)) as u32;
            out.push(Slice { id: id.clone(), within, share, label: folder.name().into(), value: format!("{} GB", folder.size()), hue, rest: folder.name() == "其他" });
            folder.slices(&id, Some(out.len() as u32 - 1), (whole, Some(hue)), out);
        }
    }
}

/// Where the person is in it: the way there, a place in the folder before it for each step.
#[derive(Default)]
pub struct Rings {
    way: Vec<usize>,
    /// `!rings busy`: it is still being counted.
    pub busy: bool,
}

impl Rings {
    fn folder(way: &[usize]) -> Option<&'static Folder> {
        way.iter().try_fold(&DRIVE, |at, k| at.within().get(*k))
    }

    /// Whether the event was for these.
    pub fn event(&mut self, event: &Event) -> bool {
        match event {
            Event::SliceClicked { id, slice: to } | Event::RowClicked { list: id, row: to } if id == "rings" || id == "folders" => {
                let way: Vec<usize> = to.split('.').skip(1).filter_map(|k| k.parse().ok()).collect();
                if Self::folder(&way).is_some_and(|f| !f.within().is_empty()) {
                    self.way = way;
                }
                true
            }
            Event::Clicked { id } | Event::Acted { id, .. } if id == "rings" || id == "out" => {
                self.way.pop();
                true
            }
            _ => false,
        }
    }

    /// Esc goes one step out; none at the outermost, where it closes the panel.
    pub fn out(&self) -> Option<Node> {
        let action = Action { id: "up".into(), label: "上一级".into(), shortcut: ESC.into(), enabled: true, danger: false };
        (!self.way.is_empty()).then(|| Node { id: "out".into(), kind: Kind::Actions { actions: vec![action] } })
    }

    pub fn node(&self) -> Node {
        let folder = Self::folder(&self.way).unwrap_or(&DRIVE);
        let way = self.way.iter().fold("c".to_string(), |way, k| format!("{way}.{k}"));
        let mut slices = Vec::new();
        folder.slices(&way, None, (folder.size(), None), &mut slices);
        let row = |s: &Slice| ListRow { id: s.id.clone(), icon: None, title: s.label.clone(), subtitle: String::new(), right: s.value.clone(), buttons: vec![] };
        let rows = slices.iter().filter(|s| s.within.is_none()).map(row).collect();
        let rings = ft_plugin_guest::core::ui::Rings {
            title: folder.name().into(),
            value: format!("{} GB", folder.size()),
            note: if self.busy { "正在统计".into() } else { String::new() },
            slices,
            back: !self.way.is_empty(),
            busy: self.busy,
            list: "folders".into(),
            ..Default::default()
        };
        let rings = Node { id: "rings".into(), kind: Kind::Rings(Box::new(rings)) };
        Node { id: "drive".into(), kind: Kind::Row { children: vec![Node { id: "folders".into(), kind: Kind::List { rows } }, rings] } }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ft_plugin_guest::core::ui::Tree;

    #[test]
    fn a_slice_is_gone_into_and_out_of() {
        let mut rings = Rings::default();
        let ids = |rings: &Rings| {
            let tree = Tree { root: rings.node() };
            assert_eq!(tree.check(), Ok(()));
            let Some(Kind::Rings(r)) = tree.find("rings").map(|n| n.kind.clone()) else { panic!() };
            (r.title, r.back, r.slices.into_iter().map(|s| s.id).collect::<Vec<_>>())
        };
        let (title, back, all) = ids(&rings);
        assert_eq!((title.as_str(), back), ("系统盘 (C:)", false));
        let press = |slice: &str| Event::SliceClicked { id: "rings".into(), slice: slice.into() };
        assert!(rings.event(&press("c.0")));
        let (title, back, inside) = ids(&rings);
        assert_eq!((title.as_str(), back), ("用户", true));
        assert!(inside.iter().all(|id| all.contains(id)), "the same ids");
        // One with nothing in it stays where it is.
        assert!(rings.event(&press("c.0.2")) && ids(&rings).0 == "用户");
        assert!(rings.event(&Event::RowClicked { list: "folders".into(), row: "c.0.0".into() }) && ids(&rings).0 == "视频");
        assert!(rings.event(&Event::Clicked { id: "rings".into() }) && ids(&rings).0 == "用户");
        assert!(!rings.event(&Event::Clicked { id: "clear".into() }));
        let out = Tree { root: rings.out().unwrap() };
        assert_eq!((out.check(), out.esc_action().map(|(id, a)| (id, a.id.as_str()))), (Ok(()), Some(("out", "up"))));
        assert!(rings.event(&Event::Acted { id: "out".into(), action: "up".into() }) && rings.out().is_none());
    }
}
