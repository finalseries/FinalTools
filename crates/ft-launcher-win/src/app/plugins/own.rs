//! The settings of a plug-in's own while 我的扩展 shows them (`docs/08-plugins/native.md`, section 3). They open in the
//! process the plug-in has, with its panel open or not, or in one started for them, which ends with them unless something
//! else keeps it. One plug-in's at a time. What the pages show of them is [`OwnNow`].

use super::*;
use crate::centre::plugins::{OwnNow, OwnPage};
use ft_plugin_core::settings::{Page, Value};

/// What stands in the rows' place once the person ended the plug-in, or it was left stopped.
const NOT_RUNNING: Text = Text::new("扩展没有在运行", "The extension isn’t running");

pub(super) struct Own {
    pub(super) id: String,
    /// Which time they are open.
    session: u32,
    /// The process they are open in; 0 while there is none.
    pub(super) run: u64,
    now: OwnNow,
}

/// The pages the loop made for the window: the newest waits until it is taken.
pub(super) type Sent = Mutex<Option<(u32, Arc<OwnPage>)>>;

/// The settings as a plug-in's loop has them.
#[derive(Default)]
pub(super) struct OwnLoop {
    /// Which time they are open in the process; none while they are not.
    pub(super) session: Option<u32>,
    /// The pictures of the last page, as they were sent and as they are drawn.
    pictures: Vec<(Vec<u8>, Option<Picture>)>,
}

impl OwnLoop {
    /// The page with its pictures decoded. The same picture again is not made again.
    pub(super) fn page(&mut self, page: Arc<Page>, payload: &[u8]) -> OwnPage {
        self.pictures.resize_with(page.images.len(), Default::default);
        let mut rest = payload;
        for (cache, &len) in self.pictures.iter_mut().zip(&page.images) {
            // The host checked that they are as long as the payload.
            let (part, after) = rest.split_at((len as usize).min(rest.len()));
            rest = after;
            if cache.0 != part {
                *cache = (part.to_vec(), small_picture(part, MAX_STRIP_SIDE));
            }
        }
        OwnPage::new(page, self.pictures.iter().map(|(_, p)| p.clone()).collect())
    }
}

impl Plugins {
    /// What 我的扩展 shows of the settings that are open, and whose they are.
    pub fn own_now(&self) -> Option<(String, OwnNow)> {
        self.own.as_ref().map(|o| (o.id.clone(), o.now.clone()))
    }

    /// The person looks at plug-in `id` in 我的扩展: its settings open, unless they are. With `again` they pressed the button
    /// that starts one that ended.
    pub fn open_own(&mut self, id: &str, again: bool) {
        if self.own.as_ref().is_some_and(|o| o.id == id && !(again && matches!(o.now, OwnNow::Gone(_)))) {
            return;
        }
        self.close_own();
        self.start_own(id, again);
    }

    fn start_own(&mut self, id: &str, again: bool) {
        let Some(index) = self.runtime.plugins().iter().position(|p| p.id == id && p.settings).filter(|_| !self.is_withheld(id)) else { return };
        self.sessions = self.sessions.wrapping_add(1);
        let session = self.sessions;
        let mut own = Own { id: id.to_string(), session, run: 0, now: OwnNow::Coming };
        // Before anything is saved for them.
        self.edited.entry(id.to_string()).or_default().store(u64::from(session) + 1, Ordering::Release);
        own.run = match self.background.own_process(id, session) {
            background::Process::Runs(run) => run,
            // One the person ended, or that did not come up again, is started when they say so.
            background::Process::Ended if !again => {
                own.now = OwnNow::Gone(NOT_RUNNING.to_string());
                0
            }
            // It is started again in a moment, and the settings open then.
            background::Process::Waits if !again => 0,
            _ => match self.start_for_own(index, session) {
                Some(run) => run,
                None => {
                    own.now = OwnNow::Gone(NOT_STARTED.to_string());
                    0
                }
            },
        };
        self.own = Some(own);
    }

    /// They look at it no more, or the page went. A process that had nothing but these to run for ends.
    pub fn close_own(&mut self) {
        let Some(own) = self.own.take() else { return };
        let panel = self.open.as_ref().is_some_and(|o| o.run == own.run && o.calls.is_some());
        self.leave_own(own.run, panel);
    }

    /// The person set row `row` of plug-in `id`. What comes of it is the page that comes back.
    pub fn set_own(&mut self, id: &str, row: &str, value: Value) {
        if let Some(own) = self.own.as_ref().filter(|o| o.id == id && matches!(o.now, OwnNow::Here(_))) {
            self.background.tell_one(own.run, Call::Set { id: row.to_string(), value });
        }
    }

    /// Process `run` is over: its settings say so, until the person starts it again or it is started again.
    pub(super) fn own_over(&mut self, run: u64, fault: Option<&Fault>) {
        let Some(own) = self.own.as_mut().filter(|o| run != 0 && o.run == run) else { return };
        own.run = 0;
        self.own_news = true;
        own.now = OwnNow::Gone(
            match fault {
                Some(Fault::Time) => TIMED_OUT,
                Some(Fault::Launch(_)) => NOT_STARTED,
                Some(Fault::Exited | Fault::Host(_)) => EXITED,
                Some(Fault::Cancelled) | None => NOT_RUNNING,
            }
            .to_string(),
        );
    }

    /// The plug-in was started again, after a crash or for its panel: the settings the person looks at open in the new process.
    pub(super) fn own_again(&mut self, id: &str) {
        if self.own.as_ref().is_some_and(|o| o.id == id && o.run == 0) {
            self.own = None;
            self.own_news = true;
            self.start_own(id, false);
        }
    }

    /// Takes the page the plug-in sent since the last time; whether there was one.
    pub(super) fn take_own(&mut self) -> bool {
        let Some(own) = self.own.as_mut() else { return false };
        let Some((session, page)) = self.background.own_page(own.run) else { return false };
        if session != own.session {
            return false;
        }
        own.now = OwnNow::Here(page);
        true
    }
}
