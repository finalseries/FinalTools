//! Text and glyphs for launcher actions, menus and notices.

use super::*;

/// PR 6: a row that could not be registered again when the foreground let it go (`Why::Lost`).
pub(super) fn lost_text(hk: Hotkey) -> String {
    trf!("FinalTools：快捷键 {} 暂时无法重新启用。打开快捷键页时会重试，也可以在那里录制其他快捷键。{HOTKEY_LINK}。", "FinalTools: {} can’t be turned on again right now. FinalTools will try again when you open the Shortcuts page, where you can also record another shortcut. {HOTKEY_LINK}.", hotkey_text(hk))
}

/// PR 6: 加入不呼出名单's two success notices; its failures go through [`tool_failed_text`] (03's REQ-307).
pub mod no_summon_text {
    use ft_common::lang::Text;
    use ft_common::trf;

    /// `已把 X 加入不呼出名单。`
    pub fn added(name: &str) -> String {
        trf!("已把 {name} 加入不呼出名单。", "Added {name} to the Do-Not-Summon List.")
    }
    /// `X 已在不呼出名单中。`
    pub fn already(name: &str) -> String {
        trf!("{name} 已在不呼出名单中。", "{name} is already in the Do-Not-Summon List.")
    }
    /// Another copy of FinalTools in front (the origin is never a window of this process).
    pub const OURS: Text = Text::new("不能把 FinalTools 加入不呼出名单。", "FinalTools can’t be added to the Do-Not-Summon List.");
}

/// The history's hotkey equal to the summon's at start: the summon keeps it, the history's is not registered (the
/// code owner's ruling of 2026-12-06); a click on the notice opens 快捷键 (REQ-401 ③).
pub(super) fn equal_at_start_text(hk: Hotkey) -> String {
    trf!("FinalTools：剪贴板历史的快捷键 {} 与输入窗的呼出快捷键相同，暂时无法用它呼出剪贴板历史。{HOTKEY_LINK}把它换成另一个快捷键。", "FinalTools: The clipboard history shortcut {} is the same as the launcher shortcut, so it can’t open the clipboard history for now. {HOTKEY_LINK} and choose another shortcut.", hotkey_text(hk))
}

/// A stored launcher hotkey of a form that is not a hotkey (REQ-416 ③).
pub(super) fn launcher_bad_form_text(hk: Hotkey) -> String {
    trf!(
        "FinalTools：保存的呼出快捷键 {} 不是可用的组合，没有启用。{HOTKEY_LINK}更换快捷键；在此之前，再次启动 FinalTools 即可呼出输入窗。",
        "FinalTools: The saved launcher shortcut {} can’t be used, so it’s not active. {HOTKEY_LINK} and change the shortcut. Until then, open FinalTools again to show the launcher.",
        hotkey_text(hk)
    )
}

/// A stored history hotkey of a form that is not a hotkey (REQ-416 ③).
pub(super) fn history_bad_form_text(hk: Hotkey) -> String {
    trf!("FinalTools：保存的剪贴板历史快捷键 {} 不是可用的组合，没有启用。{HOTKEY_LINK}更换剪贴板历史的快捷键。", "FinalTools: The saved clipboard history shortcut {} can’t be used, so it’s not active. {HOTKEY_LINK} and change the clipboard history shortcut.", hotkey_text(hk))
}

pub(super) fn equal_hotkeys_text(hk: Hotkey, of_history: bool) -> String {
    let (mine, other) = if of_history { (tr!("剪贴板历史", "clipboard history"), tr!("输入窗的呼出", "launcher")) } else { (tr!("输入窗的呼出", "launcher"), tr!("剪贴板历史", "clipboard history")) };
    trf!("FinalTools：快捷键 {} 已用作{other}快捷键，{mine}快捷键的这次更改没有生效，仍使用原来的快捷键。", "FinalTools: {} is already the {other} shortcut, so the {mine} shortcut wasn’t changed. The previous shortcut still works.", hotkey_text(hk))
}

pub fn hotkey_text(hk: Hotkey) -> String {
    crate::hotkeys::text(hk)
}

pub(super) fn notice_text(n: &Notice) -> String {
    match n {
        Notice::HotkeyUnavailable(hk) => trf!(
            "FinalTools：快捷键 {} 已被其他程序占用，暂时无法用它呼出输入窗。{HOTKEY_LINK}更换快捷键；在此之前，再次启动 FinalTools 即可呼出输入窗。",
            "FinalTools: Another app is using {}, so it can’t open the launcher for now. {HOTKEY_LINK} and change the shortcut. Until then, open FinalTools again to show the launcher.",
            hotkey_text(*hk)
        ),
        Notice::LaunchFailed { name } | Notice::FileFailed { name } => trf!("无法打开「{name}」：目标不存在、没有权限，或系统拒绝了启动。", "“{name}” couldn’t be opened. It may not exist, you may not have permission, or Windows may have blocked it."),
        Notice::ShotGone => tr!("这一条已不在剪贴板历史里。", "This item is no longer in the clipboard history.").into(),
        Notice::ShotFailed { item, failure } => shot_results::failed_text(*item, *failure),
        Notice::ActionFailed { action, failure } => action_failed_text(action, *failure),
        Notice::NoRoomToConfirm(n) => trf!(
            "没有执行「{}」：这里放不下它的确认步骤。请把输入窗移到更高的屏幕上，或缩小显示比例，再试一次。",
            "“{}” wasn’t run because there isn’t enough room to ask for confirmation. Move the launcher to a taller display or lower the display scale, then try again.",
            asked_face(n).0
        ),
        Notice::AttachedFailed { kind, engine, failure } => attached_failed_text(*kind, engine.as_deref(), *failure),
        Notice::ColorCopied(c) => trf!("已复制颜色值 {}", "Copied color {}", c.hex()),
        Notice::NoteSaved => tr!("已存为笔记。", "Saved to Notes.").into(),
        Notice::CommandTarget { hotkey, name, why } => command_target_text(*hotkey, name, *why),
        Notice::PinnedPastLimit { name, limit } => {
            trf!("已固定「{name}」，但固定区最多显示 {limit} 个，所以暂时看不到它。可以在设置中心「输入窗」页调大「固定区显示数量」，或取消固定其他项目。", "“{name}” is pinned, but it isn’t visible because the pinned area shows up to {limit}. To see it, increase “Number of pinned items shown” in Settings › Launcher, or unpin another item.")
        }
    }
}

/// 04's REQ-419: a command hotkey whose target is gone or disabled, named by its hotkey; a click opens 快捷键.
pub(super) fn command_target_text(hk: Hotkey, name: &str, why: TargetState) -> String {
    let state = match why {
        TargetState::Disabled => tr!("已停用", "is turned off"),
        TargetState::Gone | TargetState::Ready => tr!("已不存在", "no longer exists"),
    };
    trf!("{COMMAND_NOTICE} {} 的目标「{name}」{state}。{HOTKEY_LINK}修改或删除它。", "{COMMAND_NOTICE} {} is assigned to “{name}”, which {state}. {HOTKEY_LINK} and change or delete the shortcut.", hotkey_text(hk))
}

/// 03's REQ-307 for an action run on what was attached: the kind, the engine, and why; never the attached text,
/// address or path, which the session no longer holds.
fn attached_failed_text(kind: ContentKind, engine: Option<&str>, failure: Failure) -> String {
    const NO_BROWSER: Text = Text::new("系统没有可用的默认浏览器，或拒绝了打开。", "No default browser is available in Windows, or it couldn’t be opened.");
    match (kind, failure) {
        (ContentKind::WebSearch, _) => trf!("无法用{}搜索附带的文字：{NO_BROWSER}", "Couldn’t search for the attached text with {}. {NO_BROWSER}", engine.unwrap_or(tr!("网页", "a search engine"))),
        (ContentKind::OpenUrl, _) => trf!("无法打开附带的网址：{NO_BROWSER}", "The attached address couldn’t be opened. {NO_BROWSER}"),
        (ContentKind::GoToPath, Failure::Missing) => tr!("无法前往附带的路径：路径不存在，或没有访问权限。", "The attached path couldn’t be opened. It may not exist, or you may not have permission.").to_string(),
        (ContentKind::GoToPath, _) => tr!("无法前往附带的路径：系统拒绝了打开这个位置。", "The attached path couldn’t be opened because Windows blocked it.").to_string(),
        (ContentKind::Calculate, _) => sum_failed_text(failure),
        (ContentKind::CopyPath | ContentKind::OpenInTerminal, _) => file_failed_text(kind, failure),
        // The note is there and is tried again: nothing is lost while the program runs (11's REQ-1136).
        (ContentKind::SaveAsNote, Failure::Unsaved) => tr!("「存为笔记」还没有写进磁盘：文字在笔记窗里，会自动重试。请检查磁盘空间，以及数据文件夹能不能写入。", "Your note hasn’t been saved to disk yet. The text is in the Notes window, and FinalTools will keep trying to save it. Make sure the disk has free space and the data folder can be written to.").to_string(),
        (ContentKind::SaveAsNote, _) => tr!("没有存为笔记：这段文字放不进一条笔记，或者笔记现在不能用。", "The text wasn’t saved. It’s too long for one note, or Notes isn’t available right now.").to_string(),
    }
}

/// Why the result of a sum was not copied (03's REQ-307), never the sum or its result (SAFE-308).
fn sum_failed_text(failure: Failure) -> String {
    match failure {
        Failure::ClipboardBusy => tr!("剪贴板被其他程序占用，没有复制计算结果。", "Another app is using the clipboard, so the result wasn’t copied."),
        Failure::ClipboardEmptied => tr!("复制计算结果没有完成，剪贴板已被清空。", "The result couldn’t be copied, and the clipboard is now empty."),
        Failure::ClipboardLate => tr!("复制计算结果没有及时完成，剪贴板可能稍后改变。", "Copying the result is taking longer than expected. The clipboard may still change."),
        Failure::TooLate => tr!("没有复制计算结果：已超时或已重新呼出。", "The result wasn’t copied because it took too long, or the launcher was opened again."),
        // Copying fails in no other way.
        _ => tr!("无法复制计算结果：系统拒绝了这个操作。", "The result couldn’t be copied because Windows blocked it."),
    }
    .into()
}

/// Why copy path or open in terminal failed (03's REQ-307): one text per failure, never the path or the command.
pub(super) fn file_failed_text(kind: ContentKind, failure: Failure) -> String {
    let name = kind.row().display;
    match failure {
        Failure::NoFolder => trf!("无法{name}：这个文件资源管理器窗口显示的位置没有文件夹路径。", "“{name}” couldn’t be completed because this File Explorer location has no folder path."),
        Failure::SeveralTabs => trf!("无法{name}：这个文件资源管理器窗口打开了多个标签页，无法识别当前是哪一个。", "“{name}” couldn’t be completed because this File Explorer window has several tabs, and FinalTools can’t tell which one is active."),
        Failure::NoAnswer => trf!("无法{name}：文件资源管理器没有及时响应。", "“{name}” couldn’t be completed because File Explorer didn’t respond in time."),
        Failure::Gone => trf!("无法{name}：文件资源管理器窗口已关闭。", "“{name}” couldn’t be completed because the File Explorer window was closed."),
        Failure::Missing => trf!("无法{name}：文件或文件夹不存在，或没有访问权限。", "“{name}” couldn’t be completed. The file or folder may not exist, or you may not have permission."),
        Failure::NotInstalled => tr!("无法在终端打开：所选的终端没有安装。", "The folder couldn’t be opened in Terminal because the selected terminal isn’t installed.").to_string(),
        Failure::CommandRefused => tr!("没有执行自定义终端命令：它在运行时被拒绝（命令无效，或程序、{path} 的位置不安全）。请在设置中检查这条命令。", "The custom terminal command wasn’t run because it isn’t valid, or its program or the position of {path} isn’t safe. Check the command in Settings.").to_string(),
        Failure::TooLong => tr!("无法在终端打开：文件夹路径太长。", "The folder couldn’t be opened in Terminal because its path is too long.").to_string(),
        Failure::Semicolon => tr!("文件夹名含有「;」，Windows Terminal 无法在此打开。", "The folder name contains “;”, so Windows Terminal can’t open it.").to_string(),
        Failure::Unsupported => tr!("无法在终端打开：不在网络文件夹中打开终端。", "Network folders can’t be opened in Terminal.").to_string(),
        Failure::ClipboardBusy => tr!("剪贴板被其他程序占用，没有复制。", "Another app is using the clipboard, so nothing was copied.").to_string(),
        Failure::ClipboardEmptied => tr!("复制路径没有完成，剪贴板已被清空。", "The path couldn’t be copied, and the clipboard is now empty.").to_string(),
        Failure::ClipboardLate => tr!("复制路径没有及时完成，剪贴板可能稍后改变。", "Copying the path is taking longer than expected. The clipboard may still change.").to_string(),
        Failure::TooLate => trf!("没有执行「{name}」：已超时或已重新呼出。", "“{name}” wasn’t run because it took too long, or the launcher was opened again."),
        // The last three belong to the tools; a file action never fails with them.
        Failure::Refused | Failure::NoWindow | Failure::Elevated | Failure::Disabled | Failure::NoFocus => trf!("无法{name}：系统拒绝了这个操作。", "“{name}” couldn’t be completed because Windows blocked it."),
        Failure::Unsaved | Failure::DevelopmentBuild => trf!("无法执行「{name}」。", "“{name}” couldn’t be run."),
    }
}

/// The second line of a copy path or open in terminal row: the path, or why the file manager gave none.
pub(super) fn file_target(target: Result<&str, Unread>) -> String {
    match target {
        Ok(path) => path.to_owned(),
        Err(Unread::NoPath) => tr!("此位置没有文件夹路径", "This location has no folder path").to_string(),
        Err(Unread::SeveralTabs) => tr!("打开了多个标签页", "Several tabs are open").to_string(),
        Err(Unread::NoAnswer) => tr!("文件资源管理器没有响应", "File Explorer isn’t responding").to_string(),
        Err(Unread::Gone) => tr!("窗口已关闭", "The window was closed").to_string(),
    }
}

/// 03's REQ-307: what failed, by the kind of action and why. A browser is named only where one was asked for.
fn action_failed_text(action: &Action, failure: Failure) -> String {
    let c = match action {
        Action::Content(c) => c,
        Action::Named(n) => return named_failed_text(*n, failure),
    };
    const NO_BROWSER: Text = Text::new("系统没有可用的默认浏览器，或拒绝了打开。", "No default browser is available in Windows, or it couldn’t be opened.");
    match (c, failure) {
        (ContentAction::GoToPath(p), Failure::Missing) => trf!("无法前往「{}」：路径不存在，或没有访问权限。", "“{}” couldn’t be opened. The path may not exist, or you may not have permission.", clipped(p.text())),
        (ContentAction::GoToPath(p), _) => trf!("无法前往「{}」：系统拒绝了打开这个位置。", "“{}” couldn’t be opened because Windows blocked it.", clipped(p.text())),
        (ContentAction::OpenUrl(u), _) => trf!("无法打开「{}」：{NO_BROWSER}", "“{}” couldn’t be opened. {NO_BROWSER}", clipped(u.address())),
        (ContentAction::WebSearch(_), _) => trf!("无法打开「{}」：{NO_BROWSER}", "“{}” couldn’t be opened. {NO_BROWSER}", clipped(&c.display())),
        (ContentAction::Calculate(_), _) => sum_failed_text(failure),
        (ContentAction::CopyPath(_) | ContentAction::OpenInTerminal(_), _) => file_failed_text(c.kind(), failure),
        // The session keeps none of the text, so this is not asked for: [`Notice::AttachedFailed`] is.
        (ContentAction::SaveAsNote(_), _) => attached_failed_text(c.kind(), None, failure),
    }
}

/// A named action's failure (REQ-307, REQ-313): the action and why.
pub(super) fn named_failed_text(n: Named, failure: Failure) -> String {
    let name = n.row().display;
    if let Some(text) = tool_failed_text(n, failure) {
        return text;
    }
    match failure {
        Failure::Unsupported => trf!("无法{name}：这台电脑不支持{name}。", "“{name}” isn’t supported on this PC."),
        Failure::Unsaved => trf!("FinalTools 的数据没能及时保存到磁盘，所以没有执行「{name}」。请稍后再试，或从开始菜单操作。", "FinalTools couldn’t save its data in time, so “{name}” wasn’t run. Try again later, or use the Start menu."),
        Failure::DevelopmentBuild => {
            trf!("这份 FinalTools 是开发版本（在构建文件夹中，或由 cargo 启动），不执行「{name}」等电源操作。请使用复制到单独文件夹或安装的版本。", "This is a development version of FinalTools (in a build folder, or started by cargo), so it can’t run “{name}” or other power actions. Use an installed version, or one copied to its own folder.")
        }
        // The others belong to the file actions; a named action never fails with them.
        Failure::Missing
        | Failure::Refused
        | Failure::NoFolder
        | Failure::SeveralTabs
        | Failure::NoAnswer
        | Failure::Gone
        | Failure::NotInstalled
        | Failure::CommandRefused
        | Failure::TooLong
        | Failure::Semicolon
        | Failure::ClipboardBusy
        | Failure::ClipboardEmptied
        | Failure::ClipboardLate
        | Failure::TooLate
        | Failure::NoWindow
        | Failure::Elevated
        | Failure::Disabled
        | Failure::NoFocus => trf!("无法执行「{name}」：系统拒绝了这个操作。", "“{name}” couldn’t be run because Windows blocked it."),
    }
}

/// A tool's own failures (03's REQ-307, REQ-334, REQ-336, REQ-337); `None` for the ones it shares with every named
/// action. The colour's copy fails as copy path's does, said for the colour.
fn tool_failed_text(n: Named, failure: Failure) -> Option<String> {
    let name = n.row().display;
    Some(match (n, failure) {
        (Named::Screenshot, Failure::NotInstalled) => tr!("无法截图：系统截图工具不可用。", "The screenshot couldn’t be taken because the Windows screenshot tool isn’t available.").to_string(),
        (Named::Screenshot, Failure::Disabled) => tr!("无法截图：系统截图工具已被策略禁用。", "The screenshot couldn’t be taken because the Windows screenshot tool is turned off by policy.").to_string(),
        (Named::WindowInfo, Failure::NoWindow) => tr!("无法显示窗口信息：呼出输入窗之前没有窗口在前台，或那个窗口已关闭。", "Window info isn’t available because no window was in front before you opened the launcher, or the window was closed.").to_string(),
        (Named::ColorPicker, Failure::Unsupported) => tr!("无法取色：无法确定屏幕的实际像素位置。", "The color couldn’t be picked because FinalTools can’t determine the exact pixel positions on the display.").to_string(),
        (Named::ColorPicker, Failure::ClipboardBusy) => tr!("剪贴板被其他程序占用，没有复制颜色值。", "Another app is using the clipboard, so the color wasn’t copied.").to_string(),
        (Named::ColorPicker, Failure::ClipboardEmptied) => tr!("复制颜色值没有完成，剪贴板已被清空。", "The color couldn’t be copied, and the clipboard is now empty.").to_string(),
        (Named::ColorPicker, Failure::ClipboardLate) => tr!("复制颜色值没有及时完成，剪贴板可能稍后改变。", "Copying the color is taking longer than expected. The clipboard may still change.").to_string(),
        (Named::ColorPicker, Failure::TooLate) => tr!("没有复制颜色值：已超时或已重新呼出。", "The color wasn’t copied because it took too long, or the launcher was opened again.").to_string(),
        (Named::NoSummonAdd, Failure::NoWindow) => tr!("无法加入不呼出名单：呼出输入窗之前没有其他程序的窗口在前台，或那个窗口已关闭。", "Nothing was added to the Do-Not-Summon List because no other app was in front before you opened the launcher, or its window was closed.").to_string(),
        // `Missing` reads as `Refused`, as for every named action (`every_named_failure_has_a_notice`).
        (Named::NoSummonAdd, Failure::Refused | Failure::Missing) => tr!("无法加入不呼出名单：读不到这个窗口属于哪个程序。", "The app couldn’t be added to the Do-Not-Summon List because FinalTools can’t tell which app this window belongs to.").to_string(),
        (Named::NoSummonAdd, Failure::Unsupported) => tr!("无法加入不呼出名单：认不出这个应用的程序。", "This app couldn’t be added to the Do-Not-Summon List because it can’t be identified.").to_string(),
        (Named::NoSummonAdd, Failure::Unsaved) => tr!("无法加入不呼出名单：设置没能保存。请稍后再试，或在设置的「免打扰」页加入。", "The app couldn’t be added to the Do-Not-Summon List because the setting couldn’t be saved. Try again later, or add it in Settings › Do Not Disturb.").to_string(),
        (Named::AlwaysOnTop, Failure::NoWindow) => trf!("无法执行「{name}」：呼出输入窗之前没有窗口在前台，或那个窗口已关闭。", "“{name}” couldn’t be run because no window was in front before you opened the launcher, or the window was closed."),
        (Named::AlwaysOnTop, Failure::Unsupported) => trf!("无法执行「{name}」：桌面和任务栏不能置顶。", "“{name}” couldn’t be run because the desktop and the taskbar can’t be pinned."),
        (Named::AlwaysOnTop, Failure::Elevated) => trf!("无法执行「{name}」：这个窗口以管理员身份运行，而 FinalTools 不是。", "“{name}” couldn’t be run because this window runs as administrator and FinalTools doesn’t."),
        (Named::AlwaysOnTop | Named::UnpinAll, Failure::Refused | Failure::Missing) => trf!("无法执行「{name}」：窗口没有响应，或系统没有照做。", "“{name}” couldn’t be run because the window isn’t responding, or Windows blocked it."),
        (Named::WindowInfo | Named::ColorPicker | Named::Settings | Named::Notes | Named::NewNote | Named::MyPlugins, Failure::NoFocus) => {
            trf!("无法打开「{name}」：它的窗口没能取得键盘焦点。请再试一次。", "“{name}” couldn’t be opened because its window couldn’t get the keyboard focus. Try again.")
        }
        _ => return None,
    })
}

/// A user's text in a notice: its first 60 characters, and an ellipsis when it is longer.
pub(super) fn clipped(text: &str) -> String {
    const MAX: usize = 60;
    match text.char_indices().nth(MAX) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text.to_owned(),
    }
}

/// What an action row shows under its name, and its glyph from Segoe MDL2 Assets (the operator's decision 7.1):
/// the address, the path as typed, or the searched text.
pub(super) fn action_face(action: &Action) -> (String, char) {
    let c = match action {
        Action::Content(c) => c,
        Action::Named(n) => return (n.row().english().to_owned(), named_glyph(*n)),
    };
    match c {
        ContentAction::Calculate(s) => (s.line(), content_glyph(ContentKind::Calculate)),
        ContentAction::OpenUrl(u) => (u.address().to_owned(), content_glyph(ContentKind::OpenUrl)),
        ContentAction::GoToPath(p) => (p.text().to_owned(), content_glyph(ContentKind::GoToPath)),
        ContentAction::WebSearch(s) => (s.query().to_owned(), content_glyph(ContentKind::WebSearch)),
        // One more than are shown, so that it is seen to go on.
        ContentAction::SaveAsNote(s) => (s.text().trim_start().chars().take(TARGET_CHARS + 1).collect(), content_glyph(ContentKind::SaveAsNote)),
        ContentAction::CopyPath(p) => (file_target(p.text()), content_glyph(ContentKind::CopyPath)),
        ContentAction::OpenInTerminal(t) => {
            let at = t.at().map(|a| match a {
                StartAt::Folder(p) | StartAt::Item(p) => p.as_str(),
            });
            (file_target(at), content_glyph(ContentKind::OpenInTerminal))
        }
    }
}

/// How many characters of an attached target the second line shows.
const TARGET_CHARS: usize = 200;

/// The target as its line shows it: an attached one on one line and cut at [`TARGET_CHARS`]; a typed one as typed.
pub(super) fn shown_target(target: String, one_line: bool) -> String {
    if !one_line {
        return target;
    }
    let line = chip::one_line(&target);
    match line.char_indices().nth(TARGET_CHARS) {
        Some((cut, _)) => format!("{}…", &line[..cut]),
        None => line,
    }
}

/// A content action's glyph from Segoe MDL2 Assets.
pub(crate) fn content_glyph(kind: ContentKind) -> char {
    match kind {
        ContentKind::Calculate => '\u{E8EF}',
        ContentKind::OpenUrl => '\u{E774}',
        ContentKind::GoToPath => '\u{E838}',
        ContentKind::WebSearch => '\u{E721}',
        ContentKind::CopyPath => '\u{E8C8}',
        ContentKind::OpenInTerminal => '\u{E756}',
        ContentKind::SaveAsNote => '\u{E74E}',
    }
}

/// A named action's glyph from Segoe MDL2 Assets.
pub(crate) fn named_glyph(n: Named) -> char {
    match n {
        Named::Lock => '\u{E72E}',
        Named::Sleep => '\u{E708}',
        Named::SignOut => '\u{E748}',
        Named::Restart => '\u{E777}',
        Named::ShutDown => '\u{E7E8}',
        Named::ClearUsageHistory => '\u{E74D}',
        Named::WindowInfo => '\u{E946}',
        Named::ClipboardHistory => '\u{E77F}',
        Named::Screenshot => '\u{E722}',
        Named::ColorPicker => '\u{E790}',
        Named::NoSummonAdd => '\u{E8F8}',
        Named::Notes => '\u{E70B}',
        Named::NewNote => '\u{E710}',
        Named::MyPlugins => '\u{EA86}',
        Named::AlwaysOnTop => '\u{E840}',
        Named::UnpinAll => '\u{E77A}',
        Named::Quit => '\u{E8BB}',
        Named::Settings => '\u{E713}',
    }
}

pub(super) fn item_look(item: &MenuItem) -> (u8, char, String) {
    let (group, glyph, label) = match item {
        MenuItem::OpenLocation => (0, '\u{E838}', tr!("打开所在位置", "Open File Location")),
        MenuItem::RunAsAdmin => (0, '\u{E7EF}', tr!("以管理员身份运行", "Run as Administrator")),
        MenuItem::Pin => (1, '\u{E718}', tr!("固定", "Pin")),
        MenuItem::Unpin => (1, '\u{E77A}', tr!("取消固定", "Unpin")),
        MenuItem::AddAlias => (1, '\u{E8EC}', tr!("添加别名…", "Add Alias…")),
        MenuItem::RemoveAlias(a) => return (1, '\u{E711}', trf!("移除别名「{a}」", "Remove Alias “{a}”")),
        MenuItem::RemoveFromRecents => (2, '\u{E738}', tr!("从最近区移除", "Remove from Recent")),
        MenuItem::RemoveUserItem => (2, '\u{E74D}', tr!("移除条目", "Remove Item")),
    };
    (group, glyph, label.into())
}

pub(super) fn file_look(item: &FileItem) -> (u8, char, String) {
    let (group, glyph, label) = match item {
        FileItem::OpenLocation => return item_look(&MenuItem::OpenLocation),
        FileItem::RunAsAdmin => return item_look(&MenuItem::RunAsAdmin),
        FileItem::CopyPath => (1, '\u{E8C8}', tr!("复制路径", "Copy Path")),
        FileItem::AddUserItem => (1, '\u{E710}', tr!("加为自添条目", "Add as an Item")),
        FileItem::Info(true) => (0, '\u{E946}', tr!("显示信息\tAlt+I", "Show Info\tAlt+I")),
        FileItem::Info(false) => (0, '\u{E946}', tr!("收起信息\tAlt+I", "Hide Info\tAlt+I")),
        FileItem::Preview(true) => (2, '\u{E8FF}', tr!("显示预览\tAlt+P", "Show Preview\tAlt+P")),
        FileItem::Preview(false) => (2, '\u{ED1A}', tr!("不显示预览\tAlt+P", "Hide Preview\tAlt+P")),
    };
    (group, glyph, label.into())
}

pub(super) fn window_look(item: &WindowItem) -> (u8, char, String) {
    let (group, glyph, label) = match item {
        WindowItem::AddFile => (0, '\u{E8E5}', tr!("添加文件…", "Add Files…")),
        WindowItem::AddFolder => (0, '\u{E8F4}', tr!("添加文件夹…", "Add Folder…")),
        WindowItem::ClearHistory => (1, '\u{E74D}', tr!("清空使用历史", "Clear Usage History")),
    };
    (group, glyph, label.into())
}

/// What the line that goes on shows: its words and its glyph.
pub(super) fn asked_face(asked: &Asked) -> (String, char) {
    match asked {
        Asked::Named(n) => (n.row().display.s().into(), named_glyph(*n)),
        Asked::EndPlugin(what) => {
            let (glyph, label) = ending::face(what.again);
            (label.into(), glyph)
        }
    }
}

/// What the confirm step of a named action says will happen.
pub(super) fn confirm_prompt(n: Named) -> &'static str {
    match n {
        Named::SignOut => tr!("注销：关闭所有程序并注销当前用户。确定吗？", "Sign Out: This closes all apps and signs out the current user. Continue?"),
        Named::Restart => tr!("重启：关闭所有程序并重新启动电脑。确定吗？", "Restart: This closes all apps and restarts the PC. Continue?"),
        Named::ShutDown => tr!("关机：关闭所有程序并关闭电脑。确定吗？", "Shutdown: This closes all apps and turns off the PC. Continue?"),
        Named::ClearUsageHistory => tr!("清空使用历史：清除最近使用和学到的排序，固定的条目保留。确定吗？", "Clear History: This clears Recent and the order learned from how you use FinalTools. Pinned items are kept. Continue?"),
        Named::Lock
        | Named::Sleep
        | Named::WindowInfo
        | Named::ClipboardHistory
        | Named::Screenshot
        | Named::ColorPicker
        | Named::NoSummonAdd
        | Named::Notes
        | Named::NewNote
        | Named::MyPlugins
        | Named::AlwaysOnTop
        | Named::UnpinAll
        | Named::Quit
        | Named::Settings => tr!("确定吗？", "Continue?"),
    }
}

#[cfg(test)]
fn action_text(row: &ActionRow) -> (Marked, Marked, char) {
    labelled_action_text(row, row.action.display().into_owned())
}

/// Preserve the branded label when the winning lookup name is part of it.
/// Otherwise show the alternate name itself so highlights always have a home.
pub(super) fn labelled_action_text(row: &ActionRow, name: String) -> (Marked, Marked, char) {
    let (target, glyph) = action_face(&row.action);
    // Its name is a number, and the line under it says whether that was rounded (03's REQ-345).
    if matches!(row.action, Action::Content(ContentAction::Calculate(_))) {
        return (Marked::plain(name), Marked::plain(target), glyph);
    }
    let marked = |text: String, byte: usize| {
        let shift = text[..byte].chars().count() as u32;
        let marks = row.highlights.iter().map(|i| i + shift).collect();
        Marked { text, marks }
    };
    let Some(m) = row.matched.as_deref() else {
        return (marked(name, 0), Marked::plain(target), glyph);
    };
    if matches!(row.action, Action::Named(_)) {
        if let Some(pos) = name.find(m) {
            return (marked(name, pos), Marked::plain(target), glyph);
        }
        if let Some(pos) = target.to_ascii_lowercase().find(&m.to_ascii_lowercase()) {
            return (Marked::plain(name), marked(target, pos), glyph);
        }
    }
    (Marked::plain(name), marked(m.to_owned(), 0), glyph)
}

pub(super) fn content_verb(kind: ContentKind) -> &'static str {
    match kind {
        ContentKind::OpenUrl | ContentKind::GoToPath | ContentKind::OpenInTerminal => tr!("打开", "Open"),
        ContentKind::WebSearch => tr!("搜索", "Search"),
        ContentKind::Calculate | ContentKind::CopyPath => tr!("复制", "Copy"),
        ContentKind::SaveAsNote => tr!("保存", "Save"),
    }
}

pub fn status_text(s: Status) -> String {
    let loading = |l: bool| if l { tr!("（部分条目仍在加载）", " (some items are still loading)") } else { "" };
    match s {
        Status::NoMatch { loading: l } => trf!("没有匹配的条目{}", "No matching items{}", loading(l)),
        Status::Guide { loading: l } => trf!("输入名称、拼音或首字母来搜索{}", "Type a name, pinyin, or initials to search{}", loading(l)),
        Status::NoActions => tr!("没有适用于附带内容的动作；输入名称可照常搜索", "No actions for the attached content. Type a name to search").to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_no_room_notice_names_the_action() {
        for n in [Named::SignOut, Named::Restart, Named::ShutDown, Named::ClearUsageHistory] {
            let text = notice_text(&Notice::NoRoomToConfirm(Asked::Named(n)));
            assert!(text.contains(&format!("「{}」", n.row().display)) && text.contains("没有执行"), "{text}");
        }
    }

    /// Every way a named action can fail has its own notice, naming the action.
    #[test]
    fn every_named_failure_has_a_notice() {
        use ft_actions_core::registry::NAMED;
        for r in NAMED.iter() {
            let texts: Vec<String> =
                [Failure::Unsupported, Failure::Unsaved, Failure::DevelopmentBuild, Failure::Refused].iter().map(|f| action_failed_text(&Action::Named(r.action), *f)).collect();
            for t in &texts {
                assert!(t.contains(r.display.s()), "{t}");
            }
            let mut unique = texts.clone();
            unique.sort();
            unique.dedup();
            assert_eq!(unique.len(), texts.len(), "{texts:?}");
            assert_eq!(action_failed_text(&Action::Named(r.action), Failure::Missing), texts[3], "missing reads as refused");
        }
    }

    /// 03's REQ-307 for the tools: each failure of its own has its own text, naming the tool, and the colour's
    /// notice holds the value picked.
    #[test]
    fn each_tool_failure_has_its_own_text() {
        let cases = [
            (Named::Screenshot, Failure::NotInstalled),
            (Named::Screenshot, Failure::Disabled),
            (Named::WindowInfo, Failure::NoWindow),
            (Named::WindowInfo, Failure::NoFocus),
            (Named::Notes, Failure::NoFocus),
            (Named::NewNote, Failure::NoFocus),
            (Named::MyPlugins, Failure::NoFocus),
            (Named::AlwaysOnTop, Failure::NoWindow),
            (Named::AlwaysOnTop, Failure::Unsupported),
            (Named::AlwaysOnTop, Failure::Elevated),
            (Named::ColorPicker, Failure::Unsupported),
            (Named::ColorPicker, Failure::NoFocus),
            (Named::ColorPicker, Failure::ClipboardBusy),
            (Named::ColorPicker, Failure::ClipboardEmptied),
            (Named::ColorPicker, Failure::ClipboardLate),
            (Named::ColorPicker, Failure::TooLate),
        ];
        let texts: Vec<String> = cases.iter().map(|(n, f)| action_failed_text(&Action::Named(*n), *f)).collect();
        let refused: Vec<String> = cases.iter().map(|(n, _)| action_failed_text(&Action::Named(*n), Failure::Refused)).collect();
        for (((n, f), t), r) in cases.iter().zip(&texts).zip(&refused) {
            assert_ne!(t, r, "{n:?} {f:?} has a text of its own");
        }
        let mut unique = texts.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(unique.len(), texts.len(), "{texts:?}");
        for (t, n) in texts.iter().zip(cases.iter().map(|(n, _)| n)) {
            let named = match n {
                Named::Screenshot => "截图",
                Named::WindowInfo => "窗口信息",
                _ => "颜色值",
            };
            assert!(t.contains(named) || t.contains(n.row().display.s()), "{t}");
        }
        assert_eq!(notice_text(&Notice::ColorCopied(Rgb(0x1E, 0x90, 0xFF))), "已复制颜色值 #1E90FF");
    }

    /// A named row found by another lookup name shows that name under it, marked; found by its own name, its English
    /// name, unmarked.
    #[test]
    fn a_named_row_shows_the_name_it_was_found_by() {
        let row = |matched: Option<&str>, highlights: Vec<u32>| ActionRow {
            action: Action::Named(Named::Restart),
            section: Section::Results,
            highlights,
            matched: matched.map(Into::into),
        };
        let (name, second, glyph) = action_text(&row(Some("Reboot"), vec![0, 1]));
        assert_eq!((name.text.as_str(), name.marks.as_slice()), ("重启", &[][..]));
        assert_eq!((second.text.as_str(), second.marks.as_slice()), ("Reboot", &[0, 1][..]));
        assert_eq!(glyph, named_glyph(Named::Restart));
        let (name, second, _) = action_text(&row(None, vec![0]));
        assert_eq!((name.text.as_str(), name.marks.as_slice()), ("重启", &[0][..]));
        assert_eq!((second.text.as_str(), second.marks.as_slice()), ("Restart", &[][..]));
    }

    #[test]
    fn branded_action_labels_keep_their_highlights() {
        for (action, term, count, line, offset) in
            [(Named::Settings, "设置", 2, 0, 11), (Named::Settings, "Settings", 7, 1, 11), (Named::Quit, "退出", 2, 0, 0), (Named::Quit, "quit", 4, 1, 0)]
        {
            let row = ActionRow { action: Action::Named(action), section: Section::Results, matched: Some(term.into()), highlights: (0..count).collect() };
            let (name, second, _) = action_text(&row);
            assert_eq!(name.text, action.row().display);
            assert_eq!(second.text, action.row().english());
            let lines = [name, second];
            assert_eq!(lines[line].marks, (offset..offset + count).collect::<Vec<_>>());
            assert!(lines[1 - line].marks.is_empty());
            for l in lines {
                assert!(l.marks.iter().all(|&i| (i as usize) < l.text.chars().count()));
            }
        }
    }

    /// A configured engine's name is the user's text too: the failure notice clips it as it clips an address.
    #[test]
    fn a_web_search_failure_clips_the_engine_name() {
        use ft_actions_core::content::Context;
        use ft_actions_core::offer::{offer, Offer};
        let search = |name: &str| {
            let json = format!(r#"{{ "v": 1, "data": {{ "engines": [ {{ "name": "{name}", "template": "https://example.com/?q={{q}}", "enabled": true }} ] }} }}"#);
            let settings = ft_actions_core::settings::decode(&json).expect("valid settings");
            let Offer::Query { after, .. } = offer(&Context { attached: None, typed: "abc", window: None }, &settings) else { panic!("a query") };
            Action::Content(after.into_iter().next().expect("one web search"))
        };
        assert_eq!(action_failed_text(&search("必应"), Failure::Refused), "无法打开「用必应搜索」：系统没有可用的默认浏览器，或拒绝了打开。");
        let text = action_failed_text(&search(&"长".repeat(100)), Failure::Refused);
        let quoted = text.split(['「', '」']).nth(1).expect("a quoted name");
        assert_eq!(quoted.chars().count(), 61, "60 characters and the ellipsis: {text}");
        assert!(quoted.starts_with("用长长") && quoted.ends_with("长…"), "{text}");
    }

    /// An attached text with line breaks shows on one line, cut short; a typed target shows as typed.
    #[test]
    fn an_attached_web_search_shows_one_line() {
        assert_eq!(shown_target("first
 second	third".into(), true), "first second third");
        let long = "x".repeat(TARGET_CHARS + 5);
        let shown = shown_target(long.clone(), true);
        assert_eq!(shown.chars().count(), TARGET_CHARS + 1);
        assert!(shown.ends_with('…'));
        assert_eq!(shown_target("a  b".into(), false), "a  b", "typed text unchanged");
        assert_eq!(shown_target(long.clone(), false), long);
    }

    /// The failure notice of an action run on what was attached names its kind and engine, never a target.
    #[test]
    fn attached_failure_text_names_no_target() {
        let t = notice_text(&Notice::AttachedFailed { kind: ContentKind::WebSearch, engine: Some("必应".into()), failure: Failure::Refused });
        assert_eq!(t, "无法用必应搜索附带的文字：系统没有可用的默认浏览器，或拒绝了打开。");
        let kinds = ft_actions_core::registry::CONTENT.iter().map(|r| r.kind);
        for kind in kinds {
            for failure in [Failure::Missing, Failure::Refused, Failure::Unsaved] {
                let t = attached_failed_text(kind, None, failure);
                assert!(t.contains("附带") || t.contains(kind.row().display.s()), "{t}");
                assert!(!t.contains("「」"), "{t}");
            }
        }
        assert_eq!(status_text(Status::NoActions), "没有适用于附带内容的动作；输入名称可照常搜索");
    }

    /// The row of a typed sum.
    fn sum_row(typed: &str) -> ActionRow {
        use ft_actions_core::content::Context;
        use ft_actions_core::offer::{offer, Offer};
        let Offer::Query { after, .. } = offer(&Context { attached: None, typed, window: None }, &ActionSettings::default()) else { panic!("a query") };
        let sum = after.into_iter().find(|c| c.kind() == ContentKind::Calculate).unwrap_or_else(|| panic!("{typed:?} is a sum"));
        ActionRow { action: Action::Content(sum), section: Section::Sum, highlights: Vec::new(), matched: None }
    }

    /// 03's REQ-345: the result in groups of three, and under it the sum as typed with `=`, or `≈` when it was rounded; the
    /// bar says what Enter does (REQ-346).
    #[test]
    fn a_sum_shows_its_result_over_itself() {
        use ft_common::lang::{with, Lang};
        for (typed, result, line) in [
            ("128*1.13", "144.64", "128*1.13 ="),
            ("2026-12-31=", "1,983", "2026-12-31 ="),
            ("1234567.5-0", "1,234,567.5", "1234567.5-0 ="),
            ("0-1000", "-1,000", "0-1000 ="),
            ("（1.5万＋2,000）×３", "51,000", "（1.5万＋2,000）×３ ="),
            ("10/3", "3.33333333333333", "10/3 ≈"),
        ] {
            for lang in [Lang::Zh, Lang::En] {
                let (name, second, glyph) = with(lang, || action_text(&sum_row(typed)));
                assert_eq!((name.text.as_str(), second.text.as_str()), (result, line), "{typed}");
                assert!(name.marks.is_empty() && second.marks.is_empty());
                assert_eq!(glyph, content_glyph(ContentKind::Calculate));
            }
        }
        // Found by its name beside other text: the same two lines.
        let found = ActionRow { section: Section::Results, highlights: vec![0, 1], matched: Some("计算".into()), ..sum_row("10/3") };
        let (name, second, _) = action_text(&found);
        assert_eq!((name, second), (Marked::plain("3.33333333333333"), Marked::plain("10/3 ≈")));
        assert_eq!((with(Lang::Zh, || content_verb(ContentKind::Calculate)), with(Lang::En, || content_verb(ContentKind::Calculate))), ("复制", "Copy"));
    }

    /// 03's REQ-307, SAFE-308: each way the copy can fail is said in both languages, with neither the sum nor its result, typed
    /// or attached.
    #[test]
    fn a_sum_that_was_not_copied_is_told_without_it() {
        use ft_common::lang::{with, Lang};
        use Failure::*;
        let all = [
            Missing, Refused, Unsupported, Unsaved, DevelopmentBuild, NoFolder, SeveralTabs, NoAnswer, Gone, NotInstalled, CommandRefused, TooLong, Semicolon,
            ClipboardBusy, ClipboardEmptied, ClipboardLate, TooLate, NoWindow, Disabled, NoFocus,
        ];
        let action = sum_row("7777*3").action;
        let han = |t: &str| t.chars().any(|c| ('\u{4E00}'..='\u{9FFF}').contains(&c));
        for lang in [Lang::Zh, Lang::En] {
            let told = |failure| {
                with(lang, || {
                    let typed = notice_text(&Notice::ActionFailed { action: action.clone(), failure });
                    assert_eq!(typed, notice_text(&Notice::AttachedFailed { kind: ContentKind::Calculate, engine: None, failure }), "{failure:?}");
                    typed
                })
            };
            for failure in all {
                let t = told(failure);
                assert_eq!(han(&t), lang == Lang::Zh, "{failure:?}: {t}");
                assert!(t.contains(if lang == Lang::Zh { "计算结果" } else { "result" }), "{failure:?}: {t}");
                assert!(!t.contains(|c: char| c.is_ascii_digit() || matches!(c, '*' | '=' | '≈')), "{failure:?}: {t}");
            }
            let own = [ClipboardBusy, ClipboardEmptied, ClipboardLate, TooLate, Refused].map(told);
            assert_eq!(std::collections::HashSet::from(own.clone()).len(), own.len(), "{own:?}");
        }
    }

    /// Every way copy path or open in terminal can fail has its own notice, with none of the path in it.
    #[test]
    fn every_file_action_failure_has_its_own_notice() {
        let failures = [
            Failure::NoFolder,
            Failure::SeveralTabs,
            Failure::NoAnswer,
            Failure::Gone,
            Failure::Missing,
            Failure::NotInstalled,
            Failure::CommandRefused,
            Failure::TooLong,
            Failure::Semicolon,
            Failure::Unsupported,
            Failure::ClipboardBusy,
            Failure::ClipboardEmptied,
            Failure::ClipboardLate,
            Failure::TooLate,
            Failure::Refused,
        ];
        let texts: Vec<String> = failures.iter().map(|f| file_failed_text(ContentKind::OpenInTerminal, *f)).collect();
        let mut unique = texts.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(unique.len(), texts.len(), "{texts:?}");
        let copy = |f| file_failed_text(ContentKind::CopyPath, f);
        assert_eq!(copy(Failure::TooLate), "没有执行「复制路径」：已超时或已重新呼出。");
        assert_eq!(copy(Failure::ClipboardBusy), "剪贴板被其他程序占用，没有复制。");
        assert_eq!(copy(Failure::ClipboardLate), "复制路径没有及时完成，剪贴板可能稍后改变。");
        assert_eq!(copy(Failure::ClipboardEmptied), "复制路径没有完成，剪贴板已被清空。");
        assert_eq!(file_failed_text(ContentKind::OpenInTerminal, Failure::Semicolon), "文件夹名含有「;」，Windows Terminal 无法在此打开。");
        assert_eq!(copy(Failure::SeveralTabs), "无法复制路径：这个文件资源管理器窗口打开了多个标签页，无法识别当前是哪一个。");
        assert_eq!(
            file_failed_text(ContentKind::OpenInTerminal, Failure::SeveralTabs),
            "无法在终端打开：这个文件资源管理器窗口打开了多个标签页，无法识别当前是哪一个。"
        );
        assert_eq!(file_target(Err(Unread::NoPath)), "此位置没有文件夹路径");
        assert_eq!(file_target(Err(Unread::SeveralTabs)), "打开了多个标签页");
        assert_eq!(file_target(Err(Unread::NoAnswer)), "文件资源管理器没有响应");
        assert_eq!(file_target(Err(Unread::Gone)), "窗口已关闭");
        let long: String = "长".repeat(300);
        assert_eq!(shown_target(long, true).chars().count(), TARGET_CHARS + 1, "cut at 200, with an ellipsis");
    }

    /// Every hotkey the bad-form guard can name, over every code and modifier set: both texts stay on one line, so the
    /// notice line of the test state holds them whole (sketch 5.4).
    #[test]
    fn bad_form_texts_are_one_line() {
        for virtual_key in 0..=u16::MAX {
            for m in 0..16u8 {
                let hk = Hotkey { ctrl: m & 1 != 0, alt: m & 2 != 0, shift: m & 4 != 0, win: m & 8 != 0, virtual_key };
                for text in [launcher_bad_form_text(hk), history_bad_form_text(hk)] {
                    assert!(!text.contains(['\n', '\r', '\t']), "{text:?}");
                    assert!(text.contains(&hotkey_text(hk)));
                }
            }
        }
    }
}
