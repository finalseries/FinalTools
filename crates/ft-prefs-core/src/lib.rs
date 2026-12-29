//! The settings model of 04-preferences that needs no operating-system call (`specs/04-preferences.md`).
//!
//! - [`actionfields`]: the settings window's edits of 03's settings and why one is refused (REQ-430).
//! - [`clipfields`]: the settings window's fields for 02's settings, and the hold of a reset clipboard group.
//! - [`diagnostics`]: the text 复制诊断信息 copies, built from numbers only (REQ-436, SAFE-406).
//! - [`backup`]: the backup file, its import check, and restore defaults (REQ-433 to REQ-435).
//! - [`dnd`]: what is read about the foreground, the full-screen rule, what blocks which hotkey, and the guard that
//!   turns window events and presses into evaluations (REQ-420 to REQ-423, SAFE-408).
//! - [`fields`]: the settings window's fields for 01's settings: how each is set, read, refused and committed.
//! - [`groups`]: the four settings groups (01's, 02's, 03's and this module's), each with its file and its own
//!   decoder and encoder, and the checks that decide when a whole group starts from its defaults (REQ-408, SAFE-403).
//! - [`prefs`]: this module's own settings in `preferences.json` (spec 2.9).
//! - [`hotkey`]: the form a stored hotkey must have to be registered (REQ-414, REQ-416 ③).
//! - [`journal`]: the roll-forward journal that makes an import or a restore all or nothing (SAFE-405).
//! - [`keyname`]: the name a hotkey is shown and logged by (REQ-414).
//! - [`table`]: each hotkey slot's stored value and whether the system holds it, the one path that registers and
//!   releases (REQ-415, REQ-416, SAFE-402).
//! - [`recorder`]: the hotkey field's recorder, fed key messages (REQ-414).
//! - [`notice`]: the store's notices, and how notices placed close together are held and joined.
//! - [`linked_notice`]: a hold of notices that knows which carry the 快捷键 entry (REQ-401 ③).
//! - [`palette`]: the colours drawn for a theme mode, an accent and the system (REQ-412, REQ-413), and the contrast
//!   arithmetic; [`glass`]: the see-through ground of the windows, and the text colours that can be read over anything.
//! - [`skin`]: 外观主题 (REQ-443): the one chosen, its colours, and the ground they are drawn on.
//! - [`bindings`]: command hotkeys as plain data: which equals the summon or history hotkey (D11), which an earlier one.
//! - [`startup`]: 开机启动 (REQ-410): the Run value's text, the approval states and the test builds' fake entry.
//! - [`commands`]: the 应用与动作 page's model (REQ-424 to REQ-427); [`bulk`]: its confirm rows, 移除全部失效项's check before it
//!   removes anything and the user items' revision rule; [`wrap`]: lines for a label that cuts what it cannot break.
//!
//! A type that holds an ft-common [`Hotkey`](ft_common::summon::Hotkey) derives at most `Clone, Copy, Debug,
//! PartialEq, Eq`, the derives `Hotkey` itself has:
//!
//! ```compile_fail
//! #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
//! struct Keyed(ft_common::summon::Hotkey);
//! ```
//!
//! ```
//! #[derive(Clone, Copy, Debug, PartialEq, Eq)]
//! struct Keyed(ft_common::summon::Hotkey);
//! ```
#![forbid(unsafe_code)]

pub mod actionfields;
pub mod backup;
pub mod bindings;
pub mod bulk;
pub mod clipfields;
pub mod cliphold;
pub mod commands;
pub mod diagnostics;
pub mod dnd;
pub mod fields;
pub mod glass;
pub mod groups;
pub mod hotkey;
pub mod journal;
pub mod keyname;
pub mod linked_notice;
pub mod notice;
pub mod palette;
pub mod prefs;
pub mod recorder;
pub mod skin;
pub mod startup;
pub mod table;
pub mod wrap;
