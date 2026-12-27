//! The settings window's edits of 03's settings (REQ-430): 带入时限, the built-in actions' switches, the search
//! engine list and the terminal. Every rule is 03's own: an engine is built by `Engine::new` (REQ-321), a terminal by
//! `TerminalSetting::new` (REQ-333, D7); this module only edits the list and says why something was refused.

use ft_common::lang::Text;
use ft_common::{tr, trf};
use ft_actions_core::registry::{Builtin, Named, CONTENT, NAMED};
use ft_actions_core::search::{default_engines, Engine, EngineError, TemplateError};
use ft_actions_core::settings::{ActionSettings, BringIn, TerminalSetting};
use ft_actions_core::terminal::{CommandError, Terminal};

pub mod draft;

use draft::Row;

/// The 带入时限 rows, in order.
pub const BRING_IN: [(BringIn, Text); 5] = [
    (BringIn::Off, Text::new("关闭", "Off")),
    (BringIn::OneSecond, Text::new("1 秒", "1 second")),
    (BringIn::ThreeSeconds, Text::new("3 秒", "3 seconds")),
    (BringIn::FiveSeconds, Text::new("5 秒", "5 seconds")),
    (BringIn::TenSeconds, Text::new("10 秒", "10 seconds")),
];

/// The 终端 rows, in order.
pub const TERMINALS: [(Terminal, Text); 5] = [
    (Terminal::SystemDefault, Text::new("系统默认", "System default")),
    (Terminal::WindowsTerminal, Text::same("Windows Terminal")),
    (Terminal::PowerShell, Text::same("PowerShell")),
    (Terminal::CommandPrompt, Text::new("命令提示符", "Command Prompt")),
    (Terminal::Custom, Text::new("自定义命令", "Custom command")),
];

/// The built-in actions the page lists with a switch, with the text shown: every named action but 设置, which no
/// switch turns off (SAFE-401), then the content actions.
pub fn switches() -> Vec<(Builtin, &'static str)> {
    let named = NAMED.iter().filter(|r| r.action != Named::Settings).map(|r| (Builtin::Named(r.action), r.display.s()));
    let content = CONTENT.iter().map(|r| (Builtin::Content(r.kind), r.display.s()));
    named.chain(content).collect()
}

/// One change the 动作 page makes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ActionsEdit {
    BringIn(BringIn),
    Switch(Builtin, bool),
    /// A new engine at the end of the list, enabled.
    AddEngine { name: String, template: String },
    /// The engine at `index` with a new name and template; its switch is kept. Each edit that names a row carries the
    /// row it was built from (`was`), and is refused as stale when the row at `index` is not that row (S3).
    SetEngine { index: usize, was: Row, name: String, template: String },
    RemoveEngine { index: usize, was: Row },
    /// The engine at `index` one place up (`true`) or down.
    MoveEngine { index: usize, up: bool, was: Row },
    /// The engine at `index` taken out and put back so that it stands at `to` (the list's indices after the move);
    /// the rows between shift one place. A drag of the row to a new place (REQ-321's 调整顺序 in one step).
    PlaceEngine { index: usize, to: usize, was: Row },
    ToggleEngine { index: usize, was: Row },
    DefaultEngines,
    Terminal(Terminal),
    /// The custom command, with the terminal as chosen.
    Command(String),
    /// 自定义命令 chosen with this command, the two checked together by 03's own rule (G1-3): the page's pending
    /// Custom choice, saved only when the command passes.
    Custom(String),
}

/// Why an edit was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    Engine(EngineError),
    Command(CommandError),
    /// The row the edit was built from is not at its index in the list as it stands (S3).
    Stale,
}

/// What the page does to the selected engine row; [`row_edit`] makes the edit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RowOp {
    Save { name: String, template: String },
    Remove,
    Up,
    Down,
    /// The row at `usize` after the move.
    Place(usize),
    Toggle,
}

/// The edit of row `index` of `shown` (the list the page shows), carrying that row as it is there (S3); `None` when
/// there is no such row.
pub fn row_edit(shown: &ActionSettings, index: usize, op: RowOp) -> Option<ActionsEdit> {
    let was = draft::rows(shown).into_iter().nth(index)?;
    Some(match op {
        RowOp::Save { name, template } => ActionsEdit::SetEngine { index, was, name, template },
        RowOp::Remove => ActionsEdit::RemoveEngine { index, was },
        RowOp::Up => ActionsEdit::MoveEngine { index, up: true, was },
        RowOp::Down => ActionsEdit::MoveEngine { index, up: false, was },
        RowOp::Place(to) => ActionsEdit::PlaceEngine { index, to, was },
        RowOp::Toggle => ActionsEdit::ToggleEngine { index, was },
    })
}

impl Refusal {
    pub fn text(&self) -> String {
        match self {
            Refusal::Engine(e) => engine_text(*e).to_string(),
            Refusal::Command(e) => command_text(*e),
            Refusal::Stale => tr!("设置已被文件更改，请重试。", "The settings were changed by a file. Try again.").to_string(),
        }
    }
}

/// The reason under the engine fields (REQ-321).
pub fn engine_text(e: EngineError) -> &'static str {
    match e {
        EngineError::EmptyName => tr!("名称不能为空。", "The name can't be empty."),
        EngineError::Template(TemplateError::Scheme) => tr!("地址模板要以 http:// 或 https:// 开头。", "The address template must start with http:// or https://."),
        EngineError::Template(TemplateError::NoPlaceholder) => tr!("地址模板里要有一个 {q}，代表搜索的文字。", "The address template needs a {q}, which stands for the text to search for."),
        EngineError::Template(TemplateError::ManyPlaceholders) => tr!("地址模板里只能有一个 {q}。", "The address template can have only one {q}."),
        EngineError::Template(TemplateError::PlaceholderInAuthority) => tr!("{q} 不能放在网址的主机部分。", "{q} can't be in the host part of the address."),
    }
}

/// The reason under the command field (REQ-333).
pub fn command_text(e: CommandError) -> String {
    match e {
        CommandError::LineBreak => tr!("命令只能有一行。", "The command must be one line.").into(),
        CommandError::Empty => tr!("命令不能为空。", "The command can't be empty.").into(),
        CommandError::NoPlaceholder => tr!("命令的参数里要有 {path}，代表起始目录。", "The command's arguments need a {path}, which stands for the starting folder.").into(),
        CommandError::PlaceholderInProgram => tr!("{path} 不能放在程序名里。", "{path} can't be in the program name.").into(),
        CommandError::PathGivenToShell { preset } => {
            let name = TERMINALS.iter().find(|(t, _)| *t == preset).map_or(Text::new("对应的终端", "the matching terminal"), |(_, n)| *n);
            trf!("这样写，文件夹路径可能被当作命令执行；要用这个程序，请直接选「{name}」。", "Written this way, a folder's path could be run as a command. To use this program, choose “{name}” instead.")
        }
    }
}

/// `s` after `edit`, or why not. 03's rules decide; nothing else is checked here.
pub fn apply(s: &ActionSettings, edit: &ActionsEdit) -> Result<ActionSettings, Refusal> {
    let mut out = s.clone();
    // S3: the row at the index must be the row the edit was built from.
    let row = |i: usize, was: &Row| if draft::rows(s).get(i) == Some(was) { Ok(i) } else { Err(Refusal::Stale) };
    match edit {
        ActionsEdit::BringIn(b) => out.bring_in = *b,
        ActionsEdit::Switch(b, on) => {
            if *b == Builtin::Named(Named::Settings) {
                return Ok(out);
            }
            if *on {
                out.disabled.remove(b);
            } else {
                out.disabled.insert(*b);
            }
        }
        ActionsEdit::AddEngine { name, template } => out.engines.push(Engine::new(name, template, true).map_err(Refusal::Engine)?),
        ActionsEdit::SetEngine { index, was, name, template } => {
            let i = row(*index, was)?;
            out.engines[i] = Engine::new(name, template, s.engines[i].enabled).map_err(Refusal::Engine)?;
        }
        ActionsEdit::RemoveEngine { index, was } => {
            out.engines.remove(row(*index, was)?);
        }
        ActionsEdit::MoveEngine { index, up, was } => {
            let i = row(*index, was)?;
            let j = if *up { i.checked_sub(1) } else { Some(i + 1).filter(|j| *j < s.engines.len()) };
            if let Some(j) = j {
                out.engines.swap(i, j);
            }
        }
        ActionsEdit::PlaceEngine { index, to, was } => {
            let i = row(*index, was)?;
            // A place outside the list, as a move past its ends, changes nothing.
            if *to < s.engines.len() && *to != i {
                let e = out.engines.remove(i);
                out.engines.insert(*to, e);
            }
        }
        ActionsEdit::ToggleEngine { index, was } => {
            let i = row(*index, was)?;
            out.engines[i].enabled = !out.engines[i].enabled;
        }
        ActionsEdit::DefaultEngines => out.engines = default_engines(),
        ActionsEdit::Terminal(t) => {
            // D7: the command is checked only when 自定义命令 is chosen; a refused one keeps the choice as it was.
            out.terminal = TerminalSetting::new(*t, s.terminal.custom_command()).map_err(Refusal::Command)?;
        }
        ActionsEdit::Command(text) => {
            out.terminal = TerminalSetting::new(s.terminal.choice(), text).map_err(Refusal::Command)?;
        }
        ActionsEdit::Custom(text) => out.terminal = TerminalSetting::new(Terminal::Custom, text).map_err(Refusal::Command)?,
    }
    Ok(out)
}

/// The row an engine shows in the list.
pub fn engine_row(e: &Engine) -> String {
    let state = if e.enabled { "" } else { tr!("（已停用）", " (disabled)") };
    format!("{}{state}　{}", e.shown_name(), e.template.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ft_common::lang::{with, Lang};
    use ft_actions_core::registry::ContentKind;

    #[test]
    fn k424_a_template_without_q_is_refused_and_the_list_is_unchanged() {
        let s = ActionSettings::default();
        let edit = ActionsEdit::AddEngine { name: "Example".into(), template: "https://example.com/".into() };
        let r = apply(&s, &edit).unwrap_err();
        assert_eq!(r, Refusal::Engine(EngineError::Template(TemplateError::NoPlaceholder)));
        assert_eq!(r.text(), "地址模板里要有一个 {q}，代表搜索的文字。");
    }

    #[test]
    fn the_engine_list_is_edited_in_place() {
        let s = ActionSettings::default();
        let s = apply(&s, &ActionsEdit::AddEngine { name: "Ex".into(), template: "https://example.com/?q={q}".into() }).unwrap();
        assert_eq!(s.engines.len(), 4);
        assert!(s.engines[3].enabled);
        let edit = |s: &ActionSettings, i: usize, op: RowOp| row_edit(s, i, op).expect("a row");
        let s = apply(&s, &edit(&s, 3, RowOp::Up)).unwrap();
        assert_eq!(s.engines[2].name(), "Ex");
        let s = apply(&s, &edit(&s, 0, RowOp::Up)).unwrap();
        assert_eq!(s.engines[0].name(), "Google", "the first row does not move up");
        let s = apply(&s, &edit(&s, 2, RowOp::Toggle)).unwrap();
        assert!(!s.engines[2].enabled);
        let save = |name: &str| RowOp::Save { name: name.into(), template: "https://e.com/{q}".into() };
        let s = apply(&s, &edit(&s, 2, save("Ex2"))).unwrap();
        assert_eq!(s.engines[2].name(), "Ex2");
        assert!(!s.engines[2].enabled, "an edit keeps the row's switch");
        assert_eq!(apply(&s, &edit(&s, 2, save(" "))), Err(Refusal::Engine(EngineError::EmptyName)));
        let s = apply(&s, &edit(&s, 2, RowOp::Remove)).unwrap();
        assert_eq!(s.engines.len(), 3);
        assert_eq!(row_edit(&s, 9, RowOp::Remove), None, "no such row");
        let s = apply(&s, &ActionsEdit::DefaultEngines).unwrap();
        assert_eq!(s.engines, default_engines());
    }

    /// A drag's place: the row is taken out and put back at the index named, the rows between shifting; a place at
    /// its own index or past the end changes nothing; the edit is stale when its row moved meanwhile.
    #[test]
    fn a_row_dragged_to_a_place_shifts_the_rows_between() {
        let names = |s: &ActionSettings| s.engines.iter().map(|e| e.name().to_string()).collect::<Vec<_>>();
        let s = named(&["A", "B", "C", "D"]);
        let down = apply(&s, &row_edit(&s, 0, RowOp::Place(2)).unwrap()).unwrap();
        assert_eq!(names(&down), ["B", "C", "A", "D"], "A dropped after C");
        let up = apply(&s, &row_edit(&s, 3, RowOp::Place(0)).unwrap()).unwrap();
        assert_eq!(names(&up), ["D", "A", "B", "C"], "D dropped before A");
        assert_eq!(apply(&s, &row_edit(&s, 1, RowOp::Place(1)).unwrap()).unwrap(), s, "its own place");
        assert_eq!(apply(&s, &row_edit(&s, 1, RowOp::Place(4)).unwrap()).unwrap(), s, "past the end");
        assert!(matches!(row_edit(&s, 1, RowOp::Place(0)), Some(ActionsEdit::PlaceEngine { index: 1, to: 0, .. })));
        assert_eq!(apply(&up, &row_edit(&s, 0, RowOp::Place(3)).unwrap()), Err(Refusal::Stale), "A is not at 0 any more");
    }

    fn named(names: &[&str]) -> ActionSettings {
        ActionSettings { engines: names.iter().map(|n| Engine::new(n, &format!("https://{n}.example/?q={{q}}"), true).unwrap()).collect(), ..ActionSettings::default() }
    }

    /// S3, the reviewer's first sequence at the level where the page builds the edit: 保存修改 built on [A, B] for A
    /// (a pending 终端 commit then lets an outside [B, A] in) is refused as stale against [B, A]; the draft goes to A's
    /// row, and saving there changes A and leaves B.
    #[test]
    fn a_save_built_on_a_b_is_stale_against_b_a_and_lands_on_a_after_the_remap() {
        let (ab, ba) = (named(&["A", "B"]), named(&["B", "A"]));
        let save = |name: &str| RowOp::Save { name: name.into(), template: "https://A2.example/?q={q}".into() };
        let edit = row_edit(&ab, 0, save("A2")).unwrap();
        assert_eq!(apply(&ba, &edit), Err(Refusal::Stale), "B is not overwritten");
        let d = draft::Draft::of(draft::rows(&ab), 0).unwrap().against(&draft::rows(&ba)).expect("A told apart");
        assert_eq!(d.row, 1);
        let done = apply(&ba, &row_edit(&ba, d.row, save("A2")).unwrap()).unwrap();
        assert_eq!(done.engines.iter().map(|e| e.name()).collect::<Vec<_>>(), ["B", "A2"]);
    }

    /// S3, the reviewer's second sequence: 保存修改 built on [A, B] for A, an outside removal leaving [B]: stale, and
    /// the draft cannot be told, so it is cleared (no selection, empty fields).
    #[test]
    fn a_save_built_on_a_b_is_stale_against_b_alone_and_the_draft_is_cleared() {
        let (ab, b) = (named(&["A", "B"]), named(&["B"]));
        let edit = row_edit(&ab, 0, RowOp::Save { name: "A2".into(), template: "https://A2.example/?q={q}".into() }).unwrap();
        assert_eq!(apply(&b, &edit), Err(Refusal::Stale));
        assert_eq!(draft::Draft::of(draft::rows(&ab), 0).unwrap().against(&draft::rows(&b)), None);
        for op in [RowOp::Remove, RowOp::Up, RowOp::Down, RowOp::Toggle] {
            assert_eq!(apply(&b, &row_edit(&ab, 0, op.clone()).unwrap()), Err(Refusal::Stale), "{op:?}");
        }
    }

    #[test]
    fn settings_has_no_switch_and_cannot_be_switched_off() {
        assert!(switches().iter().all(|(b, _)| *b != Builtin::Named(Named::Settings)));
        assert_eq!(switches().len(), NAMED.len() - 1 + CONTENT.len());
        let s = apply(&ActionSettings::default(), &ActionsEdit::Switch(Builtin::Named(Named::Settings), false)).unwrap();
        assert!(s.disabled.is_empty());
        let s = apply(&s, &ActionsEdit::Switch(Builtin::Content(ContentKind::WebSearch), false)).unwrap();
        assert!(!s.enabled(Builtin::Content(ContentKind::WebSearch)));
    }

    #[test]
    fn d7_the_command_is_checked_only_for_custom() {
        let s = ActionSettings::default();
        let s = apply(&s, &ActionsEdit::Command("bad".into())).unwrap();
        assert_eq!(s.terminal.custom_command(), "bad", "kept while another terminal is chosen");
        let r = apply(&s, &ActionsEdit::Terminal(Terminal::Custom)).unwrap_err();
        assert_eq!(r, Refusal::Command(CommandError::NoPlaceholder));
        let s = apply(&s, &ActionsEdit::Command(r#""C:\T\t.exe" -d {path}"#.into())).unwrap();
        let s = apply(&s, &ActionsEdit::Terminal(Terminal::Custom)).unwrap();
        assert_eq!(s.terminal.choice(), Terminal::Custom);
        assert_eq!(apply(&s, &ActionsEdit::Command("x\ny {path}".into())).unwrap_err(), Refusal::Command(CommandError::LineBreak));
        let shell = apply(&s, &ActionsEdit::Command("cmd /k cd {path}".into())).unwrap_err();
        assert!(matches!(shell, Refusal::Command(CommandError::PathGivenToShell { .. })), "{shell:?}");
        assert!(shell.text().contains("请直接选「"), "{}", shell.text());
    }

    /// G1-3: from the defaults (系统默认, no command), 自定义命令 is reached with its command in one edit; a refused
    /// command leaves the settings as they were.
    #[test]
    fn custom_is_reached_from_the_defaults_with_its_command() {
        let s = ActionSettings::default();
        assert_ne!(s.terminal.choice(), Terminal::Custom);
        assert!(apply(&s, &ActionsEdit::Terminal(Terminal::Custom)).is_err(), "the empty command alone is refused");
        assert_eq!(apply(&s, &ActionsEdit::Custom("bad".into())).unwrap_err(), Refusal::Command(CommandError::NoPlaceholder));
        let done = apply(&s, &ActionsEdit::Custom(r#""C:\T\t.exe" -d {path}"#.into())).unwrap();
        assert_eq!(done.terminal.choice(), Terminal::Custom);
        assert_eq!(done.terminal.custom_command(), r#""C:\T\t.exe" -d {path}"#);
    }

    #[test]
    fn a_reason_and_the_terminal_in_it_are_in_one_language() {
        let e = CommandError::PathGivenToShell { preset: Terminal::SystemDefault };
        assert!(command_text(e).ends_with("请直接选「系统默认」。"));
        assert!(with(Lang::En, || command_text(e)).ends_with("choose “System default” instead."));
    }
}
