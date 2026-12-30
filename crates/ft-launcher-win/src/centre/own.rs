//! A plug-in's own settings on 我的扩展 (`docs/08-plugins/native.md`, section 3): what the plug-in said they are ([`OwnNow`])
//! as groups of rows, and what the person does with them as [`PluginsAct::Set`].
//!
//! What the plug-in sends is the truth. A switch is shown turned at once all the same, and the next page says whether it is.
//! While the settings open again (the page was away for a moment) the last ones show, and are set once the plug-in can hear
//! of it. A text is told when the person is done with it: with Enter, or by leaving its field, its page or its plug-in.

use std::collections::HashMap;
use std::sync::Arc;

use ft_common::lang::Text;
use ft_common::summon::Hotkey;
use ft_common::trf;
use ft_plugin_core::protocol::Level;
use ft_plugin_core::settings::{self, Choice, Kind, Look, Preview, Sub, Value, MAX_TYPED};
use ft_ui::centre::{Bar, Comes, Group, Set, Setting, Sheet, Stage, View, SHEET};
use ft_ui::gauge::Gauge;
use ft_plugin_core::moving::Moving;
use ft_ui::picture::Picture;

use super::kit::{self, Event, FieldText, Id, Item};
use super::plugins::{InstalledNow, OwnNow, OwnPage, PluginsAct, PluginsNow};
use crate::dialogs::MenuEntry;

/// The rows' numbers begin here, in the order they were first seen in.
const ROWS: Id = 100_000;
const BACK: Id = ROWS - 1;
const CANCEL: Id = ROWS - 2;
const DO: Id = ROWS - 3;
const AGAIN: Id = ROWS - 4;
const WAITING: Id = ROWS - 5;

pub mod text {
    use super::Text;
    pub const LOADING: Text = Text::new("正在读取设置…", "Loading settings…");
    pub const AGAIN: Text = Text::new("重新启动", "Start Again");
    pub const NEEDS_NEWER: Text = Text::new("更新 FinalTools 后才能改这一项", "Update FinalTools to change this");
    pub const FILLED: Text = Text::new("已填入", "Saved");
    pub const NOT_SET: Text = Text::new("未设置", "Not set");
    pub const PRESS: Text = Text::new("按下快捷键…", "Press the keys…");
    pub const NEEDS_HELD: Text = Text::new("快捷键需要配合 Ctrl、Alt 或 Win 使用。", "A shortcut needs Ctrl, Alt or Win.");
    pub const NOT_A_KEY: Text = Text::new("这个按键不能用作扩展的快捷键。", "This key can’t be used for an extension’s shortcut.");
}

/// What the page holds of the settings of the plug-in chosen.
#[derive(Default)]
pub(super) struct Own {
    of: String,
    page: Option<Arc<OwnPage>>,
    /// They are open: the plug-in hears what is set.
    here: bool,
    /// The rows' ids, each at its number.
    ids: Vec<String>,
    /// The page below the first that shows.
    at: Option<String>,
    comes: Comes,
    fields: HashMap<String, FieldText>,
    /// What was set and not answered.
    flips: HashMap<String, Value>,
    /// The button that is to be confirmed.
    asks: Option<String>,
    /// What the previews show, by their group or their row and its option.
    stages: HashMap<(String, usize), Stage>,
    /// The row whose keys are recorded.
    records: Option<String>,
    /// Why keys were refused, and for which row.
    said: Option<(String, String)>,
    /// The last page of each plug-in looked at since the window opened.
    last: HashMap<String, Arc<OwnPage>>,
}

/// Whether plug-in `p` has settings that can be shown now.
fn has(p: &InstalledNow) -> bool {
    p.settings && p.may_run && p.enabled == Some(true)
}

/// Of these the settings are to open once the person stays with the plug-in for a moment.
pub(super) fn wanted(now: &PluginsNow, chosen: Option<&InstalledNow>) -> Option<String> {
    chosen.filter(|p| has(p) && now.own.as_ref().is_none_or(|(id, _)| *id != p.id)).map(|p| p.id.clone())
}

/// Whether settings are open that no page shows any more.
pub(super) fn left_open(now: &PluginsNow, chosen: Option<&InstalledNow>) -> bool {
    now.own.as_ref().is_some_and(|(id, _)| !chosen.is_some_and(|p| p.id == *id && has(p)))
}

/// A look at the page as groups: which a stage belongs to.
fn stage_of_group(at: Option<&str>, i: usize) -> (String, usize) {
    (format!("{} {i}", at.unwrap_or_default()), usize::MAX)
}

impl Own {
    /// The plug-in chosen, and its settings, as they stand now.
    pub(super) fn follow(&mut self, chosen: Option<&str>, now: &PluginsNow) {
        if self.of != chosen.unwrap_or_default() {
            let last = std::mem::take(&mut self.last);
            *self = Own { of: chosen.unwrap_or_default().to_string(), last, ..Own::default() };
            if let Some(page) = self.last.get(&self.of).cloned() {
                self.take(page, now);
            }
        }
        match now.own.as_ref().filter(|(id, _)| *id == self.of).map(|(_, own)| own) {
            Some(OwnNow::Here(page)) => {
                if self.page.as_ref() != Some(page) {
                    self.flips.clear();
                    self.said = None;
                    self.take(page.clone(), now);
                    self.last.insert(self.of.clone(), page.clone());
                }
                self.here = true;
            }
            Some(OwnNow::Coming) | None => (self.here, self.asks) = (false, None),
            Some(OwnNow::Gone(_)) => {
                self.here = false;
                self.flips.clear();
                self.asks = None;
                self.at = None;
            }
        }
    }

    fn take(&mut self, page: Arc<OwnPage>, now: &PluginsNow) {
        let p = &page.page;
        let of = (self.of.clone(), now.icons.get(&self.of).cloned());
        if self.at.as_ref().is_some_and(|at| !p.pages.iter().any(|sub| sub.id == *at)) {
            self.at = None;
            self.comes = Comes::There;
        }
        let was = self.page.take();
        // What is agreed to is what was asked.
        let question = |page: &settings::Page, id: &str| page.row(id).filter(|row| !row.off).and_then(|row| if let Kind::Button { confirm, .. } = &row.kind { confirm.clone() } else { None });
        if self.asks.as_ref().is_some_and(|id| !p.takes(id, &Value::Pressed) || was.as_ref().and_then(|was| question(&was.page, id)) != question(p, id)) {
            self.asks = None;
        }
        // What was typed as one kind of text is not told as the other. The field of a row that is gone goes on counting: the
        // window may still have it when the row comes back.
        let secret = |page: &settings::Page, id: &str| page.row(id).and_then(|row| match row.kind {
            Kind::Text { .. } => Some(false),
            Kind::Secret { .. } => Some(true),
            _ => None,
        });
        for (id, field) in &mut self.fields {
            let is = secret(p, id);
            if is.is_none() || was.as_ref().and_then(|was| secret(&was.page, id)) != is {
                field.show("");
            }
        }
        self.stages.clear();
        for (at, groups) in std::iter::once((None, &p.groups)).chain(p.pages.iter().map(|sub| (Some(sub.id.as_str()), &sub.groups))) {
            for (i, group) in groups.iter().enumerate() {
                if let Some(stage) = group.preview.as_ref().and_then(|preview| stage(&of, preview, &page)) {
                    self.stages.insert(stage_of_group(at, i), stage);
                }
                for row in &group.rows {
                    if !self.ids.contains(&row.id) {
                        self.ids.push(row.id.clone());
                    }
                    match &row.kind {
                        Kind::Text { value, .. } => self.fields.entry(row.id.clone()).or_default().show_unless_typed(value),
                        Kind::Secret { .. } => drop(self.fields.entry(row.id.clone()).or_default()),
                        Kind::Styles { options, .. } => {
                            for (i, option) in options.iter().enumerate() {
                                if let Some(stage) = stage(&of, &option.preview, &page) {
                                    self.stages.insert((row.id.clone(), i), stage);
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        self.page = Some(page);
    }

    fn number(&self, id: &str) -> Id {
        self.ids.iter().position(|i| i == id).map_or(WAITING, |at| ROWS + at as Id)
    }

    fn row(&self, id: Id) -> Option<&settings::Row> {
        self.page.as_ref()?.page.row(self.ids.get(id.checked_sub(ROWS)? as usize)?)
    }

    fn sub(&self) -> Option<&Sub> {
        let at = self.at.as_ref()?;
        self.page.as_ref()?.page.pages.iter().find(|p| p.id == *at)
    }

    /// The page below the first that shows, for what is kept by page.
    pub(super) fn place(&self) -> Option<&str> {
        self.at.as_deref()
    }

    pub(super) fn comes(&self) -> Comes {
        self.comes
    }

    /// The way back from a page below the first.
    pub(super) fn bar(&self, name: &str) -> Option<Bar> {
        self.sub().map(|sub| Bar { back: Some((BACK, name.to_string())), title: sub.title.clone(), picture: None })
    }

    /// The rows of the page that shows, as they are set. `recording`: the keys pressed are recorded, and what was said of the
    /// last ones.
    pub(super) fn items(&self, now: &PluginsNow, p: &InstalledNow, recording: bool, said: Option<&str>) -> Vec<Item> {
        if !has(p) || self.of != p.id {
            return Vec::new();
        }
        let one = |row: Setting| vec![Item::Group(Group { rows: vec![row], ..Group::default() })];
        if let Some((id, OwnNow::Gone(why))) = &now.own {
            if *id == p.id {
                return one(Setting { id: AGAIN, title: why.clone(), set: Set::Button { label: text::AGAIN.to_string(), danger: false, busy: false }, ..Setting::default() });
            }
        }
        let Some(page) = self.page.as_ref() else {
            return one(Setting { id: WAITING, title: text::LOADING.to_string(), off: true, ..Setting::default() });
        };
        let (at, groups) = match self.sub() {
            Some(sub) => (Some(sub.id.as_str()), &sub.groups),
            None => (None, &page.page.groups),
        };
        groups.iter().enumerate().map(|(i, group)| Item::Group(self.group(at, i, group, page, recording, said))).collect()
    }

    fn group(&self, at: Option<&str>, i: usize, group: &settings::Group, page: &OwnPage, recording: bool, said: Option<&str>) -> Group {
        // Alone on its card, a list or a row of looks is named over the card.
        let named_over = matches!(group.rows.as_slice(), [settings::Row { kind: Kind::Choice { listed: true, .. } | Kind::Styles { .. }, detail, .. }] if detail.is_empty()) && group.preview.is_none();
        let mut rows: Vec<Setting> = group.rows.iter().map(|row| self.setting(row, recording)).collect();
        let mut title = group.title.clone();
        if let ([row], true) = (rows.as_mut_slice(), named_over) {
            let own = std::mem::take(&mut row.title);
            if title.is_empty() {
                title = own;
            } else if own != title {
                row.title = own;
            }
        }
        let is_here = |row: &str| group.rows.iter().any(|r| r.id == row);
        let trouble = page.page.trouble.as_ref().filter(|t| is_here(&t.row) && !self.flips.contains_key(&t.row)).map(|t| t.text.clone());
        let keys = self.said.as_ref().filter(|(row, _)| is_here(row)).map(|(_, why)| why.clone());
        let said = said.filter(|_| self.records.as_deref().is_some_and(is_here)).map(String::from);
        Group { title, stage: self.stages.get(&stage_of_group(at, i)).cloned(), rows, note: group.note.clone(), warns: said.or(keys).or(trouble).unwrap_or_default() }
    }

    /// What `row` is set to: what the person did last, or what the plug-in says.
    fn flipped(&self, row: &str) -> Option<&Value> {
        self.flips.get(row)
    }

    fn setting(&self, row: &settings::Row, recording: bool) -> Setting {
        let id = self.number(&row.id);
        // What only leads on does without the plug-in.
        let leads = matches!(row.kind, Kind::Link { .. } | Kind::Panel { .. } | Kind::Info { .. });
        let (mut detail, mut off) = (row.detail.clone(), row.off || !self.here && !leads);
        let flipped = self.flipped(&row.id);
        let names = |options: &[Choice]| options.iter().map(|o| o.title.clone()).collect::<Vec<_>>();
        let place = |options: Vec<&str>, chosen: &str| {
            let chosen = flipped.and_then(Value::text).unwrap_or(chosen);
            options.iter().position(|id| *id == chosen)
        };
        let field = |hint: &str| Box::new(self.fields.get(&row.id).cloned().unwrap_or_default().hinting(id, hint, MAX_TYPED as u32));
        let set = match &row.kind {
            Kind::Switch { on } => Set::Switch(flipped.and_then(Value::on).unwrap_or(*on)),
            Kind::Segments { options, chosen } => Set::Segments(names(options), place(options.iter().map(|o| o.id.as_str()).collect(), chosen)),
            Kind::Choice { options, chosen, listed } => {
                let at = place(options.iter().map(|o| o.id.as_str()).collect(), chosen);
                if *listed { Set::Listed(names(options), at) } else { Set::Menu(at.map(|at| options[at].title.clone()).unwrap_or_default()) }
            }
            Kind::Styles { options, chosen } => {
                let looks = options.iter().enumerate().map(|(i, o)| (o.title.clone(), self.stages.get(&(row.id.clone(), i)).cloned())).collect();
                Set::Styles(looks, place(options.iter().map(|o| o.id.as_str()).collect(), chosen))
            }
            Kind::Text { hint, .. } => Set::Field { field: field(hint), masked: false, clears: false, short: false, buttons: Vec::new() },
            Kind::Secret { filled, hint } => {
                let filled = flipped.and_then(Value::text).map_or(*filled, |text| !text.is_empty());
                Set::Field { field: field(if filled { text::FILLED.s() } else { hint }), masked: true, clears: filled, short: false, buttons: Vec::new() }
            }
            Kind::Hotkey { value } => {
                let value = flipped.and_then(Value::text).unwrap_or(value);
                let recording = recording && self.records.as_deref() == Some(&row.id);
                Set::Hotkey { keys: caps(value), says: if recording { text::PRESS } else { text::NOT_SET }.to_string(), recording, clears: true }
            }
            Kind::Button { label, danger, busy, .. } => Set::Button { label: label.clone(), danger: *danger, busy: *busy },
            Kind::Link { value, level, .. } => Set::Link(value.clone(), *level),
            Kind::Info { value, level } => Set::Info(value.clone(), *level),
            Kind::Panel { .. } => Set::Link(String::new(), Level::Info),
            Kind::Unknown => {
                (detail, off) = (text::NEEDS_NEWER.to_string(), true);
                Set::default()
            }
        };
        Setting { id, title: row.title.clone(), detail, off, set, ..Setting::default() }
    }

    /// What is asked before a button of the plug-in's does what it does.
    pub(super) fn sheet(&self, picture: Option<Picture>) -> Option<Sheet> {
        let id = self.asks.as_ref()?;
        let row = self.page.as_ref()?.page.row(id)?;
        let Kind::Button { confirm: Some(confirm), .. } = &row.kind else { return None };
        let title = row.title.trim_end_matches(['…', '.']).to_string();
        let buttons = vec![kit::button(CANCEL, ft_plugin_store::text::CANCEL.s()), kit::strong_if(DO, &confirm.action, true)];
        Some(Sheet::Ask { picture, icon: None, title, note: String::new(), texts: vec![kit::text(&confirm.text)], buttons })
    }

    /// Sets a row to what the person said, as it is shown from now on; what the plug-in is to hear of it.
    fn set(&mut self, row: &str, value: Value) -> Option<PluginsAct> {
        if !self.here || !self.page.as_ref()?.page.takes(row, &value) {
            return None;
        }
        if value != Value::Pressed {
            self.flips.insert(row.to_string(), value.clone());
        }
        Some(PluginsAct::Set { id: self.of.clone(), row: row.to_string(), value })
    }

    /// The text of a field the person is done with. While nobody hears it the field keeps it.
    fn commit(&mut self, row: &str) -> Option<PluginsAct> {
        if !self.here {
            return None;
        }
        let secret = matches!(self.page.as_ref()?.page.row(row)?.kind, Kind::Secret { .. });
        let field = self.fields.get_mut(row)?;
        if !field.is_changed() {
            return None;
        }
        let typed = field.take_typed()?;
        if secret {
            // It is not shown again.
            field.show("");
        }
        (!secret || !typed.is_empty()).then(|| self.set(row, Value::Text(typed)))?
    }

    /// Every text typed and not told yet: another page, or another plug-in, is about to show.
    pub(super) fn commit_all(&mut self) -> Vec<PluginsAct> {
        let typed: Vec<String> = self.fields.iter().filter(|(_, f)| f.is_changed()).map(|(id, _)| id.clone()).collect();
        typed.iter().filter_map(|row| self.commit(row)).collect()
    }

    /// One page back, if one below the first shows.
    pub(super) fn step_back(&mut self) -> bool {
        let below = self.at.take().is_some();
        if below {
            (self.comes, self.asks) = (Comes::Left, None);
        }
        below
    }

    /// The panel that this row opens, with the text for it.
    pub(super) fn opens(&self, id: Id) -> Option<String> {
        self.row(id).filter(|r| !r.off).and_then(|r| if let Kind::Panel { input } = &r.kind { Some(input.clone()) } else { None })
    }

    /// What the person did on the page; `None` when it is not about these.
    pub(super) fn event(&mut self, event: &Event) -> Option<Did> {
        let nothing = Some(Did::Acts(Vec::new()));
        let acts = |act: Option<PluginsAct>| Some(Did::Acts(act.into_iter().collect()));
        match event {
            Event::Click(BACK) => {
                let told = self.commit_all();
                self.step_back();
                return Some(Did::Acts(told));
            }
            Event::Click(CANCEL) => {
                self.asks = None;
                return nothing;
            }
            Event::Escape(SHEET) if self.asks.is_some() => {
                self.asks = None;
                return nothing;
            }
            Event::Click(DO) => {
                let row = self.asks.take()?;
                return acts(self.set(&row, Value::Pressed));
            }
            Event::Click(AGAIN) => return Some(Did::Acts(vec![PluginsAct::Own { id: Some(self.of.clone()), again: true }])),
            _ => {}
        }
        let id = match event {
            Event::Click(id) | Event::Choose(id, _) | Event::Press(id, _) | Event::Typed(id, _) | Event::Enter(id) | Event::Blur(id) | Event::Escape(id) | Event::Menu { id, .. } => *id,
            _ => return None,
        };
        let row = self.row(id)?.clone();
        if self.setting(&row, false).off {
            return nothing;
        }
        let option = |options: &[Choice], i: usize| options.get(i).map(|o| Value::Chosen(o.id.clone()));
        let current = |chosen: &str| self.flipped(&row.id).and_then(Value::text).unwrap_or(chosen).to_string();
        match (event, &row.kind) {
            (Event::Click(_), Kind::Switch { on }) => {
                let on = self.flipped(&row.id).and_then(Value::on).unwrap_or(*on);
                acts(self.set(&row.id, Value::On(!on)))
            }
            (Event::Click(_), Kind::Button { confirm: Some(_), .. }) => {
                self.asks = Some(row.id);
                Some(Did::Asks(CANCEL))
            }
            (Event::Click(_), Kind::Button { .. }) => acts(self.set(&row.id, Value::Pressed)),
            (Event::Click(_), Kind::Link { page, .. }) => {
                let told = self.commit_all();
                (self.at, self.comes) = (Some(page.clone()), Comes::Right);
                Some(Did::Acts(told))
            }
            (Event::Click(_), Kind::Hotkey { .. }) => {
                (self.records, self.said) = (Some(row.id), None);
                Some(Did::Records)
            }
            (Event::Choose(_, i), Kind::Segments { options, chosen } | Kind::Choice { options, chosen, .. }) => {
                let value = option(options, *i).filter(|v| v.text() != Some(&current(chosen)));
                acts(value.and_then(|v| self.set(&row.id, v)))
            }
            (Event::Choose(_, i), Kind::Styles { options, chosen }) => {
                let value = options.get(*i).filter(|o| o.id != current(chosen)).map(|o| Value::Chosen(o.id.clone()));
                acts(value.and_then(|v| self.set(&row.id, v)))
            }
            (Event::Menu { at, .. }, Kind::Choice { options, chosen, .. }) => {
                let chosen = current(chosen);
                // CheckMark.
                let entries = options.iter().map(|o| if o.id == chosen { MenuEntry::with_glyph(&o.title, '\u{E73E}') } else { MenuEntry::plain(&o.title) }).collect();
                let options = options.iter().map(|o| o.id.clone()).collect();
                Some(Did::Menu { of: self.of.clone(), row: row.id, options, entries, at: *at })
            }
            (Event::Press(..), Kind::Secret { .. } | Kind::Hotkey { .. }) => {
                self.said = None;
                if let Some(field) = self.fields.get_mut(&row.id) {
                    field.show("");
                }
                acts(self.set(&row.id, Value::Text(String::new())))
            }
            (Event::Typed(_, text), Kind::Text { .. } | Kind::Secret { .. }) => {
                self.fields.entry(row.id).or_default().typed(text.clone());
                nothing
            }
            (Event::Enter(_) | Event::Blur(_), Kind::Text { .. } | Kind::Secret { .. }) => acts(self.commit(&row.id)),
            // With nothing typed it is not the field's.
            (Event::Escape(_), Kind::Text { .. } | Kind::Secret { .. }) if self.fields.get(&row.id).is_none_or(|f| !f.is_changed()) => None,
            (Event::Escape(_), Kind::Text { .. } | Kind::Secret { .. }) => {
                let shows = match (self.flipped(&row.id), &row.kind) {
                    (Some(Value::Text(text)), Kind::Text { .. }) => text.clone(),
                    (_, Kind::Text { value, .. }) => value.clone(),
                    _ => String::new(),
                };
                self.fields.entry(row.id).or_default().show(&shows);
                nothing
            }
            _ => nothing,
        }
    }

    /// `option` was chosen in the menu of `row`, a setting of plug-in `of`: by their names, as another page may have come while
    /// the menu was up.
    pub(super) fn chose(&mut self, of: &str, row: &str, option: &str) -> Option<PluginsAct> {
        let Kind::Choice { chosen, .. } = &self.page.as_ref().filter(|_| self.of == of)?.page.row(row)?.kind else { return None };
        let now = self.flipped(row).and_then(Value::text).unwrap_or(chosen);
        if now == option {
            return None;
        }
        self.set(row, Value::Chosen(option.to_string()))
    }

    /// Keys were pressed for the row that records. `taken`: the program has them itself.
    pub(super) fn recorded(&mut self, keys: Hotkey, taken: bool) -> Option<PluginsAct> {
        let row = self.records.take()?;
        let refused = |why: String| Some((row.clone(), why));
        let Some(value) = written(keys) else {
            let held = keys.ctrl || keys.alt || keys.win;
            self.said = refused(if held { text::NOT_A_KEY } else { text::NEEDS_HELD }.to_string());
            return None;
        };
        let page = &self.page.as_ref()?.page;
        let other = page.all_groups().flat_map(|g| &g.rows).find(|r| {
            r.id != row && matches!(&r.kind, Kind::Hotkey { value: v } if *self.flipped(&r.id).and_then(Value::text).unwrap_or(v) == value)
        });
        let name = caps(&value).join("+");
        if let Some(other) = other {
            self.said = refused(trf!("{name} 已经用于「{0}」。", "{name} is already used for “{0}”.", other.title));
            return None;
        }
        if taken {
            self.said = refused(trf!("{name} 已被 FinalTools 使用。", "FinalTools already uses {name}."));
            return None;
        }
        self.set(&row, Value::Text(value))
    }
}

/// What comes of something the person did.
pub(super) enum Did {
    Acts(Vec<PluginsAct>),
    /// Something is asked first: the button that takes it back gets the keyboard.
    Asks(Id),
    /// The keys pressed next are recorded ([`Own::recorded`]).
    Records,
    /// A menu comes up; the entry chosen is one of the `options` of the row ([`Own::chose`]).
    Menu { of: String, row: String, options: Vec<String>, entries: Vec<MenuEntry>, at: (i32, i32) },
}

/// What `preview` of a plug-in, with its own icon, shows, drawn by what draws it in earnest.
fn stage((plugin, own_icon): &(String, Option<Picture>), preview: &Preview, page: &OwnPage) -> Option<Stage> {
    let picture = |i: usize| page.pictures.get(i).cloned().flatten();
    let moving = |m: &Moving| Some(ft_ui::moving::Moving { light: picture(m.index)?, dark: m.dark.and_then(picture), fps: m.frames.fps });
    let view = match &preview.look {
        Look::Layout { layout } => View::Layout { tree: Arc::new((**layout).clone()), images: page.pictures.clone().into(), tint: page.tint },
        Look::Gauge { gauge: g, icon, moving: around } => View::Gauge(Box::new(Gauge {
            plugin: plugin.clone(),
            icon: icon.map_or_else(|| own_icon.clone(), picture),
            rings: g.rings.clone(),
            text: g.text.clone(),
            badge: g.badge.clone(),
            glow: g.glow,
            card: None,
            halo: g.halo,
            others: Vec::new(),
            moving: around.as_ref().and_then(moving),
        })),
        Look::Moving(m) => View::Moving(moving(m)?),
        Look::Picture { index, dark } => View::Picture(picture(*index)?, dark.and_then(picture)),
        Look::Nothing => return None,
    };
    Some(Stage { place: preview.place, view })
}

/// Keys with a name of more than one letter, as they are told and as they are shown.
const NAMED: [(u16, &str, &str); 14] = [
    (0x20, "space", "Space"),
    (0x09, "tab", "Tab"),
    (0x0D, "enter", "Enter"),
    (0x08, "backspace", "Backspace"),
    (0x2E, "delete", "Delete"),
    (0x2D, "insert", "Insert"),
    (0x24, "home", "Home"),
    (0x23, "end", "End"),
    (0x21, "pageup", "PageUp"),
    (0x22, "pagedown", "PageDown"),
    (0x26, "up", "↑"),
    (0x28, "down", "↓"),
    (0x25, "left", "←"),
    (0x27, "right", "→"),
];

/// Keys as a plug-in is told them ([`settings::is_hotkey`]), unless it cannot be.
fn written(keys: Hotkey) -> Option<String> {
    let key = match keys.virtual_key {
        vk @ (0x30..=0x39 | 0x41..=0x5A) => char::from(vk as u8).to_ascii_lowercase().to_string(),
        vk @ 0x70..=0x87 => format!("f{}", vk - 0x6F),
        vk => NAMED.iter().find(|n| n.0 == vk)?.1.to_string(),
    };
    let held = [(keys.ctrl, "ctrl"), (keys.alt, "alt"), (keys.shift, "shift"), (keys.win, "win")];
    let text = held.into_iter().filter(|h| h.0).map(|h| h.1).chain([key.as_str()]).collect::<Vec<_>>().join("+");
    settings::is_hotkey(&text).then_some(text)
}

/// The same keys as a person reads them, each by itself.
fn caps(keys: &str) -> Vec<String> {
    let shown = |key: &str| match NAMED.iter().find(|n| n.1 == key) {
        Some(named) => named.2.to_string(),
        None => key[..1].to_ascii_uppercase() + &key[1..],
    };
    keys.split('+').filter(|k| !k.is_empty()).map(shown).collect()
}

#[cfg(test)]
mod tests;
