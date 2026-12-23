//! What a plug-in is written with (`docs/08-plugins/native.md`, section 3). It is a Windows program whose `main` is [`run`]
//! with a type that implements [`Plugin`]: this crate reads what FinalTools says, hands it over one message at a time, and
//! gives the way back, [`Host`], or [`Remote`] for a thread. Beside that the program is the author's own: its threads, its
//! windows, its files.
//!
//! In a test there is no FinalTools. [`deliver`] hands a message over and [`sent`] gives what came back.

use std::cell::RefCell;
use std::ops::Deref;
#[cfg(windows)]
use std::sync::Arc;

use ft_plugin_core::protocol::{FileId, FromPlugin, Level, RequestId, ToPlugin};
use ft_plugin_core::ui::Tree;
use ft_plugin_core::wire;

pub use ft_plugin_core as core;

#[cfg(windows)]
mod process;
#[cfg(windows)]
pub use process::{outlive, run};

/// What a plug-in does with each message. One instance lives as long as the process, through every `Open` and `Close` of
/// its panel.
pub trait Plugin: Default {
    /// `payload` is the frame's payload: the record with an `Open` that has one, a file's bytes after a `Read`, an HTTP
    /// body after an `Http`, empty otherwise.
    fn handle(&mut self, message: ToPlugin, payload: &[u8], host: &mut Host);

    /// The person changed the theme. For a plug-in with a window of its own; a panel's colours are the host's.
    fn theme(&mut self, _dark: bool, _host: &mut Host) {}

    /// The process ends when this returns, and soon in any case.
    fn quit(&mut self, _host: &mut Host) {}
}

/// The plug-in's way back to the host while it handles a message: everything a [`Remote`] does.
#[derive(Debug, Default)]
pub struct Host {
    remote: Remote,
}

impl Host {
    /// The way back for a thread of the plug-in's own, good as long as the process. What it sends with no panel open is
    /// dropped, but for a notice.
    pub fn remote(&self) -> Remote {
        self.remote.clone()
    }
}

impl Deref for Host {
    type Target = Remote;

    fn deref(&self) -> &Remote {
        &self.remote
    }
}

/// The way back to the host: every method that sends, sends one frame.
#[derive(Clone, Debug, Default)]
pub struct Remote {
    /// None in a test.
    #[cfg(windows)]
    link: Option<Arc<process::Link>>,
}

impl Remote {
    pub fn send(&self, message: &FromPlugin, payload: &[u8]) {
        let frame = wire::encode(message, payload);
        #[cfg(windows)]
        if let Some(link) = &self.link {
            return link.send(&frame);
        }
        OUTBOX.with(|o| o.borrow_mut().push(frame));
    }

    /// The whole interface, replacing the one before.
    pub fn ui(&self, tree: Tree) {
        self.send(&FromPlugin::Ui { tree }, &[]);
    }

    pub fn notify(&self, text: &str, level: Level) {
        self.send(&FromPlugin::Notify { text: text.to_string(), level }, &[]);
    }

    /// 打开所在文件夹 for a file this plug-in wrote, by the number `Written` gave. Only while handling an event, once
    /// for each: the host passes over any other.
    pub fn reveal(&self, file: FileId) {
        self.send(&FromPlugin::Reveal { file }, &[]);
    }

    /// Keeps `record` for this plug-in's next `Open`, replacing the one before; empty forgets it. Answered with
    /// `Failed` when `Open` carried no `record`.
    pub fn save(&self, request: RequestId, record: &[u8]) {
        self.send(&FromPlugin::Save { request }, record);
    }

    pub fn close(&self) {
        self.send(&FromPlugin::Close, &[]);
    }
}

/// What the host told the plug-in.
#[cfg(windows)]
impl Remote {
    /// The plug-in's own folder, for a database or a cache. The host makes it, and removes it with the plug-in. Empty in
    /// a test.
    pub fn data_dir(&self) -> &std::path::Path {
        self.link.as_ref().map_or(std::path::Path::new(""), |l| l.data_dir())
    }

    /// Whether the person's theme is the dark one.
    pub fn dark(&self) -> bool {
        self.link.as_ref().is_some_and(|l| l.dark())
    }

    /// The host has said that the process is to end: a long piece of work may stop here.
    pub fn quitting(&self) -> bool {
        self.link.as_ref().is_some_and(|l| l.quitting())
    }
}

thread_local! {
    /// The frames sent in a test.
    static OUTBOX: RefCell<Vec<Vec<u8>>> = const { RefCell::new(Vec::new()) };
}

/// In a test: the frames sent since the last call, decoded, in order. Panics on a frame the host would refuse.
pub fn sent() -> Vec<(FromPlugin, Vec<u8>)> {
    OUTBOX.with(|o| {
        o.borrow_mut()
            .drain(..)
            .map(|f| {
                let (m, p) = wire::from_plugin(&f).expect("a frame the host can read");
                (m, p.to_vec())
            })
            .collect()
    })
}

/// In a test: one message to a plug-in, as the host would deliver it; the answers are in [`sent`].
pub fn deliver<P: Plugin>(plugin: &mut P, message: ToPlugin, payload: &[u8]) {
    plugin.handle(message, payload, &mut Host::default());
}

#[cfg(test)]
mod tests {
    use super::*;
    use ft_plugin_core::ui::{Kind, Node};

    #[derive(Default)]
    struct Counter {
        seen: u32,
    }

    impl Plugin for Counter {
        fn handle(&mut self, message: ToPlugin, payload: &[u8], host: &mut Host) {
            self.seen += 1;
            if let ToPlugin::Close = message {
                host.close();
            } else {
                host.ui(Tree { root: Node { id: format!("n{}-{}", self.seen, payload.len()), kind: Kind::Divider } });
            }
        }
    }

    #[test]
    fn what_a_test_delivers_is_answered_into_sent() {
        let mut plugin = Counter::default();
        deliver(&mut plugin, ToPlugin::Input { text: "hi".into() }, &[]);
        deliver(&mut plugin, ToPlugin::Close, &[]);
        let out = sent();
        assert_eq!(out.len(), 2);
        assert_eq!(out[1].0, FromPlugin::Close);
    }
}
