//! The action table: names (REQ-308), confirm steps (REQ-311) and stable ids (REQ-305).

use ft_actions_core::registry::{Builtin, ContentKind, Named, CONTENT, NAMED};
use ft_common::lang::{with, Lang};

type Words = &'static [&'static str];

/// Each named action with its display name, then names it must be found by: the spec's Simplified Chinese
/// and English names, then Traditional Chinese ones.
const NAMES: [(Named, &str, Words, Words, Words); 18] = [
    (Named::Lock, "锁屏", &["锁屏", "锁定屏幕"], &["Lock Screen"], &["鎖屏", "鎖定螢幕"]),
    (Named::Sleep, "睡眠", &["睡眠"], &["Sleep"], &["睡眠"]),
    (Named::SignOut, "注销", &["注销", "退出登录"], &["Sign Out", "Log Off", "Log Out", "Logout"], &["登出", "退出登入"]),
    (Named::Restart, "重启", &["重启", "重新启动"], &["Restart", "Reboot"], &["重新啟動"]),
    (Named::ShutDown, "关机", &["关机", "关闭电脑"], &["Shutdown", "Power Off"], &["關機", "關閉電腦"]),
    (Named::ClearUsageHistory, "清空使用历史", &["清空使用历史"], &["Clear History"], &["清空使用紀錄", "清空使用歷史"]),
    (Named::WindowInfo, "窗口信息", &["窗口信息"], &["Window Info"], &["視窗資訊"]),
    (Named::ClipboardHistory, "剪贴板历史", &["剪贴板历史"], &["Clipboard History"], &["剪貼簿歷史"]),
    (Named::Screenshot, "截图", &["截图", "截屏"], &["Screenshot"], &["截圖"]),
    (Named::ColorPicker, "取色", &["取色", "屏幕取色"], &["Color Picker", "Eyedropper"], &["取色", "螢幕取色"]),
    (Named::NoSummonAdd, "加入不呼出名单", &["加入不呼出名单"], &["Add to Do-Not-Summon List"], &["加入不呼出名單"]),
    (Named::Notes, "笔记", &["笔记", "备忘录"], &["Notes"], &["筆記", "備忘錄"]),
    (Named::NewNote, "新建笔记", &["新建笔记"], &["New Note"], &["新增筆記"]),
    (Named::MyPlugins, "我的扩展", &["我的扩展", "我的插件", "插件", "扩展"], &["My Extensions", "My Plug-ins", "Plugin", "Extension", "Add-on"], &["外掛", "擴充功能"]),
    (Named::AlwaysOnTop, "窗口置顶", &["窗口置顶", "置顶", "取消置顶"], &["Always on Top"], &["視窗置頂", "置頂", "取消置頂"]),
    (Named::UnpinAll, "取消全部置顶", &["取消全部置顶"], &["Unpin All Windows"], &["取消全部置頂"]),
    (Named::Quit, "退出 FinalTools", &["退出", "退出 FinalTools"], &["Quit", "Exit"], &["退出"]),
    (Named::Settings, "FinalTools 设置", &["设置", "偏好设置"], &["Settings", "Preferences"], &["設定", "偏好設定", "設置", "偏好設置"]),
];

#[test]
fn req_308_every_named_action_has_simplified_english_and_traditional_names() {
    assert_eq!(NAMED.len(), NAMES.len());
    for (action, display, simplified, english, traditional) in NAMES {
        let row = action.row();
        assert_eq!(row.action, action);
        assert_eq!(row.display, display, "{action:?}");
        for (lang, shown) in [(Lang::Zh, display), (Lang::En, row.display.both()[1])] {
            let names: Vec<_> = with(lang, || row.lookup().collect());
            assert_eq!(names[0], shown, "{action:?}: the display name is the first lookup name");
            assert_eq!(names.len(), row.names.len(), "{action:?}: the others stay");
            assert!(row.names.iter().all(|n| names.contains(n)), "{action:?}");
        }
        for groups in [simplified, english, traditional] {
            assert!(!groups.is_empty());
            for name in groups {
                assert!(row.names.contains(name), "{action:?} is not found by {name}");
            }
        }
    }
}

#[test]
fn req_311_the_actions_that_confirm_first() {
    let confirming: Vec<Named> = NAMED.iter().filter(|r| r.confirm).map(|r| r.action).collect();
    assert_eq!(confirming, [Named::SignOut, Named::Restart, Named::ShutDown, Named::ClearUsageHistory]);
}

#[test]
fn req_305_ids_are_stable_and_name_one_action_each() {
    let named_ids = [
        (Named::Lock, "lock"),
        (Named::Sleep, "sleep"),
        (Named::SignOut, "sign-out"),
        (Named::Restart, "restart"),
        (Named::ShutDown, "shut-down"),
        (Named::ClearUsageHistory, "clear-usage-history"),
        (Named::WindowInfo, "window-info"),
        (Named::ClipboardHistory, "clipboard-history"),
        (Named::Screenshot, "screenshot"),
        (Named::ColorPicker, "color-picker"),
        (Named::Notes, "notes"),
        (Named::NewNote, "new-note"),
        (Named::MyPlugins, "my-plugins"),
        (Named::AlwaysOnTop, "always-on-top"),
        (Named::UnpinAll, "unpin-all"),
    ];
    for (action, id) in named_ids {
        assert_eq!(action.row().id, id);
        assert_eq!(Named::from_id(id), Some(action));
        assert_eq!(Builtin::from_id(id), Some(Builtin::Named(action)));
        assert_eq!(Builtin::from(action).id(), id);
    }
    let content_ids = [
        (ContentKind::Calculate, "calculate"),
        (ContentKind::OpenUrl, "open-url"),
        (ContentKind::GoToPath, "go-to-path"),
        (ContentKind::WebSearch, "web-search"),
        (ContentKind::CopyPath, "copy-path"),
        (ContentKind::OpenInTerminal, "open-in-terminal"),
        (ContentKind::SaveAsNote, "save-as-note"),
    ];
    for (kind, id) in content_ids {
        assert_eq!(kind.row().id, id);
        assert_eq!(Builtin::from_id(id), Some(Builtin::Content(kind)));
        assert_eq!(Named::from_id(id), None, "a content action is never a named one");
    }
    assert_eq!(CONTENT.len(), content_ids.len());
    assert_eq!(Builtin::from_id("teleport"), None);
}
