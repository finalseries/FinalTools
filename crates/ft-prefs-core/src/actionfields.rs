//! The settings window's edits of 03's settings (REQ-430): 带入时限, the built-in actions' switches, the search
//! engine list and the terminal. Every rule is 03's own: an engine is built by `Engine::new` (REQ-321), a terminal by
//! `TerminalSetting::new` (REQ-333, D7); this module only edits the list and says why something was refused.

use ft_actions_core::registry::{Builtin, Named, CONTENT, NAMED};
use ft_actions_core::search::{default_engines, Engine, EngineError, TemplateError};
use ft_actions_core::settings::{ActionSettings, BringIn, TerminalSetting};
use ft_actions_core::terminal::{CommandError, Terminal};

pub mod draft;

/// The 带入时限 rows, in order.
pub const BRING_IN: [(BringIn, &str); 5] = [
    (BringIn::Off, "关闭"),
    (BringIn::OneSecond, "1 秒"),
    (BringIn::ThreeSeconds, "3 秒"),
    (BringIn::FiveSeconds, "5 秒"),
    (BringIn::TenSeconds, "10 秒"),
];

/// The 终端 rows, in order.
pub const TERMINALS: [(Terminal, &str); 5] = [
    (Terminal::SystemDefault, "系统默认"),
    (Terminal::WindowsTerminal, "Windows Terminal"),
    (Terminal::PowerShell, "PowerShell"),
    (Terminal::CommandPrompt, "命令提示符"),
    (Terminal::Custom, "自定义命令"),
];

/// The built-in actions the page lists with a switch, with the text shown: every named action but 设置, which no
/// switch turns off (SAFE-401), then the content actions.
pub fn switches() -> Vec<(Builtin, &'static str)> {
    let named = NAMED.iter().filter(|r| r.action != Named::Settings).map(|r| (Builtin::Named(r.action), r.display));
    let content = CONTENT.iter().map(|r| (Builtin::Content(r.kind), r.display));
    named.chain(content).collect()
}

/// One change the 动作 page makes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ActionsEdit {
    BringIn(BringIn),
    Switch(Builtin, bool),
    /// A new engine at the end of the list, enabled.
    AddEngine { name: String, template: String },
    /// The engine at `index` with a new name and template; its switch is kept.
    SetEngine { index: usize, name: String, template: String },
    RemoveEngine(usize),
    /// The engine at `index` one place up (`true`) or down.
    MoveEngine { index: usize, up: bool },
    ToggleEngine(usize),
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
    /// The row the edit names is not in the list as it stands.
    NoSuchRow,
}

impl Refusal {
    pub fn text(&self) -> String {
        match self {
            Refusal::Engine(e) => engine_text(*e).to_string(),
            Refusal::Command(e) => command_text(*e),
            Refusal::NoSuchRow => "这一行已经不在列表里。".to_string(),
        }
    }
}

/// The reason under the engine fields (REQ-321).
pub fn engine_text(e: EngineError) -> &'static str {
    match e {
        EngineError::EmptyName => "名称不能为空。",
        EngineError::Template(TemplateError::Scheme) => "地址模板要以 http:// 或 https:// 开头。",
        EngineError::Template(TemplateError::NoPlaceholder) => "地址模板里要有一个 {q}，代表搜索的文字。",
        EngineError::Template(TemplateError::ManyPlaceholders) => "地址模板里只能有一个 {q}。",
        EngineError::Template(TemplateError::PlaceholderInAuthority) => "{q} 不能放在网址的主机部分。",
    }
}

/// The reason under the command field (REQ-333).
pub fn command_text(e: CommandError) -> String {
    match e {
        CommandError::LineBreak => "命令只能有一行。".into(),
        CommandError::Empty => "命令不能为空。".into(),
        CommandError::NoPlaceholder => "命令的参数里要有 {path}，代表起始目录。".into(),
        CommandError::PlaceholderInProgram => "{path} 不能放在程序名里。".into(),
        CommandError::PathGivenToShell { preset } => {
            let name = TERMINALS.iter().find(|(t, _)| *t == preset).map_or("对应的终端", |(_, n)| n);
            format!("这样写，文件夹路径可能被当作命令执行；要用这个程序，请直接选「{name}」。")
        }
    }
}

/// `s` after `edit`, or why not. 03's rules decide; nothing else is checked here.
pub fn apply(s: &ActionSettings, edit: &ActionsEdit) -> Result<ActionSettings, Refusal> {
    let mut out = s.clone();
    let row = |i: usize| if i < s.engines.len() { Ok(i) } else { Err(Refusal::NoSuchRow) };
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
        ActionsEdit::SetEngine { index, name, template } => {
            let i = row(*index)?;
            out.engines[i] = Engine::new(name, template, s.engines[i].enabled).map_err(Refusal::Engine)?;
        }
        ActionsEdit::RemoveEngine(index) => {
            out.engines.remove(row(*index)?);
        }
        ActionsEdit::MoveEngine { index, up } => {
            let i = row(*index)?;
            let j = if *up { i.checked_sub(1) } else { Some(i + 1).filter(|j| *j < s.engines.len()) };
            if let Some(j) = j {
                out.engines.swap(i, j);
            }
        }
        ActionsEdit::ToggleEngine(index) => {
            let i = row(*index)?;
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
    let state = if e.enabled { "" } else { "（已停用）" };
    format!("{}{state}　{}", e.name(), e.template.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;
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
        let s = apply(&s, &ActionsEdit::MoveEngine { index: 3, up: true }).unwrap();
        assert_eq!(s.engines[2].name(), "Ex");
        let s = apply(&s, &ActionsEdit::MoveEngine { index: 0, up: true }).unwrap();
        assert_eq!(s.engines[0].name(), "必应", "the first row does not move up");
        let s = apply(&s, &ActionsEdit::ToggleEngine(2)).unwrap();
        assert!(!s.engines[2].enabled);
        let s = apply(&s, &ActionsEdit::SetEngine { index: 2, name: "Ex2".into(), template: "https://e.com/{q}".into() }).unwrap();
        assert_eq!(s.engines[2].name(), "Ex2");
        assert!(!s.engines[2].enabled, "an edit keeps the row's switch");
        assert_eq!(apply(&s, &ActionsEdit::SetEngine { index: 2, name: " ".into(), template: "https://e.com/{q}".into() }), Err(Refusal::Engine(EngineError::EmptyName)));
        let s = apply(&s, &ActionsEdit::RemoveEngine(2)).unwrap();
        assert_eq!(s.engines.len(), 3);
        assert_eq!(apply(&s, &ActionsEdit::RemoveEngine(9)), Err(Refusal::NoSuchRow));
        let s = apply(&s, &ActionsEdit::DefaultEngines).unwrap();
        assert_eq!(s.engines, default_engines());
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
}
