//! The person at the column's foot and their page: signing in with their yohaneowo.com account ([`crate::account`])
//! and out again. The program works whole without one; nothing is asked of the site before the person signs in.

use std::cell::RefCell;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use ft_actions_win::{Outcome, System as _};
use ft_ui::centre::Person;
use ft_ui::picture::Picture;

use super::kit::{self, Event, Id, Item};
use super::Waker;
use crate::account::{self, Cancel, Kept, Site, Standing, Store, Why};
use crate::util::{log, Apartment};

pub const ID_SIGN_IN: Id = 170;
pub const ID_CANCEL: Id = 171;
pub const ID_PAGE_AGAIN: Id = 172;
pub const ID_SIGN_OUT: Id = 173;
pub const ID_SITE_SETTINGS: Id = 174;

pub mod text {
    pub const SIGNED_OUT: &str = "未登录";
    pub const LOCAL: &str = "本机使用";
    pub const NOTE: &str = "用 yohaneowo.com 的账号登录，这里会显示你的名称和头像。不登录也可以使用 FinalTools 的全部功能。";
    pub const SIGN_IN: &str = "用浏览器登录";
    pub const IN_BROWSER: &str = "请在浏览器里继续";
    pub const WAITING: &str = "等待允许";
    pub const COMES_BACK: &str = "在打开的网页上按「允许登录」，登录结果会自动回到这里。";
    pub const PAGE_AGAIN: &str = "重新打开网页";
    pub const CANCEL: &str = "取消";
    pub const SIGNED_IN: &str = "已登录";
    pub const SCOPE: &str = "已用 yohaneowo.com 账号登录。FinalTools 只读取你的名称和头像；设置、剪贴板记录和插件都留在这台电脑，不会上传。";
    pub const SITE_SETTINGS: &str = "管理账号";
    pub const SIGN_OUT: &str = "退出登录";
    pub const OFFLINE: &str = "连接不到 yohaneowo.com，请检查网络后再试。";
    pub const SITE_FAILED: &str = "yohaneowo.com 暂时无法登录，请稍后再试。";
    pub const DENIED: &str = "你在浏览器里选择了不允许，没有登录。";
    pub const EXPIRED: &str = "这次登录已过期，请重新登录。";
    pub const NO_PORT: &str = "无法在本机等待浏览器的结果，请稍后再试。";
    pub const NO_BROWSER: &str = "无法打开浏览器。";
    pub const NOT_KEPT: &str = "登录信息没有保存成功，下次启动 FinalTools 需要重新登录。";
    pub const SIGNED_OUT_THERE: &str = "这台电脑的登录已失效，请重新登录。";
    pub const NOT_TOLD: &str = "这台电脑已退出登录，但没有通知到网站。可以在网站的账号设置里登出这台电脑。";
    pub const NOT_FORGOTTEN: &str = "已退出登录，但这台电脑上的登录信息没有删除成功。";
}

/// A name or picture changed on the site, or a sign-out there, shows after this long at the latest when the window
/// is opened, and after the shorter one when the person looks at their page.
const OPENED: Duration = Duration::from_secs(60 * 60);
const LOOKED: Duration = Duration::from_secs(60);

#[derive(Default)]
enum State {
    #[default]
    Out,
    /// The person has this page of the site open.
    Waiting(Arc<Cancel>, String),
    In(Kept, Option<Picture>),
}

struct Account {
    /// `None` in a test build with no site of the test's own.
    site: Option<Site>,
    store: Store,
    state: State,
    /// Counts the sign-ins and sign-outs: news of an earlier one is dropped.
    turn: u32,
    /// Said under the buttons until the next press.
    said: Option<&'static str>,
    asked: Option<Instant>,
}

enum News {
    Read(Option<(Kept, Option<Picture>)>),
    SignedIn(Kept, Option<Picture>),
    Failed(Why),
    /// The kept sign-in, looked at again.
    Changed(Kept, Option<Picture>),
    Gone,
    Say(&'static str),
}

thread_local! {
    static ACCOUNT: RefCell<Option<Account>> = const { RefCell::new(None) };
}

/// What the threads found, for [`arrived`].
static NEWS: Mutex<Vec<(u32, News)>> = Mutex::new(Vec::new());

/// Installed once by the app, before the window is made.
pub fn install(data_dir: &Path, user_agent: String) {
    let site = Site::new(data_dir, user_agent);
    ACCOUNT.with(|a| *a.borrow_mut() = Some(Account { site, store: Store::new(data_dir), state: State::Out, turn: 0, said: None, asked: None }));
}

fn with<R>(f: impl FnOnce(&mut Account) -> R) -> Option<R> {
    ACCOUNT.with(|a| a.borrow_mut().as_mut().map(f))
}

/// Runs `work` on a thread of its own; what it tells comes to [`arrived`].
fn aside(turn: u32, work: impl FnOnce(&dyn Fn(News)) + Send + 'static) {
    let waker: Waker = super::waker();
    let tell = move |news: News| {
        NEWS.lock().unwrap_or_else(PoisonError::into_inner).push((turn, news));
        waker.account();
    };
    if let Err(e) = std::thread::Builder::new().name("account".into()).spawn(move || work(&tell)) {
        log(&format!("account: its thread did not start ({e})"));
    }
}

fn picture_of(kept: &Kept) -> Option<Picture> {
    Picture::from_sent(&kept.picture)
}

/// The window is there: what an earlier run kept is read.
pub fn start() {
    if let Some((turn, store)) = with(|a| (a.turn, a.store.clone())) {
        aside(turn, move |tell| {
            tell(News::Read(store.load().map(|k| {
                let p = picture_of(&k);
                (k, p)
            })))
        });
    }
}

/// The window opened: a sign-in is looked at again, now and then.
pub fn opened() {
    look_again(OPENED);
}

/// The person's page is shown.
pub fn enter() {
    look_again(LOOKED);
}

fn look_again(age: Duration) {
    let due = with(|a| {
        let State::In(kept, _) = &a.state else { return None };
        if a.asked.is_some_and(|t| t.elapsed() < age) {
            return None;
        }
        let work = (a.turn, a.site.clone()?, kept.clone());
        a.asked = Some(Instant::now());
        Some(work)
    });
    if let Some((turn, site, kept)) = due.flatten() {
        aside(turn, move |tell| match site.look_again(&kept) {
            Standing::Changed(k) => {
                let p = picture_of(&k);
                tell(News::Changed(k, p));
            }
            Standing::Gone => tell(News::Gone),
            Standing::Same | Standing::Unknown => {}
        });
    }
}

/// The threads found something. True when the window has something else to show.
pub fn arrived() -> bool {
    let news = std::mem::take(&mut *NEWS.lock().unwrap_or_else(PoisonError::into_inner));
    let mut unwanted = Vec::new();
    let any = !news.is_empty();
    with(|a| {
        for (turn, news) in news {
            if turn != a.turn {
                // Allowed just as the person took it back.
                if let (News::SignedIn(kept, _), Some(site)) = (news, &a.site) {
                    unwanted.push((site.clone(), kept));
                }
                continue;
            }
            match news {
                News::Read(kept) => {
                    if let Some((k, p)) = kept {
                        a.state = State::In(k, p);
                    }
                }
                News::SignedIn(k, p) => {
                    a.said = keep(&a.store, &k);
                    a.asked = Some(Instant::now());
                    a.state = State::In(k, p);
                }
                News::Failed(why) => {
                    a.state = State::Out;
                    a.said = match why {
                        Why::Offline => Some(text::OFFLINE),
                        Why::Site => Some(text::SITE_FAILED),
                        Why::Denied => Some(text::DENIED),
                        Why::Expired => Some(text::EXPIRED),
                        Why::Cancelled => None,
                    };
                }
                News::Changed(k, p) => {
                    a.said = keep(&a.store, &k);
                    a.state = State::In(k, p);
                }
                News::Gone => {
                    log("account: the site no longer knows this sign-in");
                    a.said = Some(forget(&a.store).unwrap_or(text::SIGNED_OUT_THERE));
                    a.state = State::Out;
                }
                News::Say(said) => a.said = Some(said),
            }
        }
    });
    for (site, kept) in unwanted {
        aside(0, move |_| {
            kept.sign_out(&site);
        });
    }
    any
}

fn keep(store: &Store, kept: &Kept) -> Option<&'static str> {
    store.save(kept).err().map(|e| {
        log(&format!("account: the sign-in was not saved ({e})"));
        text::NOT_KEPT
    })
}

fn forget(store: &Store) -> Option<&'static str> {
    store.forget().err().map(|e| {
        log(&format!("account: the kept sign-in was not deleted ({e})"));
        text::NOT_FORGOTTEN
    })
}

/// Opens `address`, made by [`Site`], in the person's browser.
fn browse(turn: u32, address: String) {
    aside(turn, move |tell| {
        let _com = Apartment::enter();
        if !matches!(open(&address), Outcome::Done) {
            tell(News::Say(text::NO_BROWSER));
        }
    });
}

#[cfg(not(feature = "desktop-tests"))]
fn open(address: &str) -> Outcome {
    ft_actions_win::Shell.open_address(address)
}

/// A test build opens no browser: the address is in its log for the test to read.
#[cfg(feature = "desktop-tests")]
fn open(address: &str) -> Outcome {
    log(&format!("account: would open {address}"));
    ft_actions_win::Recorder::default().open_address(address)
}

pub fn person(selected: bool) -> Person {
    let at = |name: &str, note: &str, picture: Option<Picture>| Person { name: name.to_string(), note: note.to_string(), picture, selected };
    with(|a| match &a.state {
        State::Out => at(text::SIGNED_OUT, text::LOCAL, None),
        State::Waiting(..) => at(text::SIGNED_OUT, text::WAITING, None),
        State::In(kept, picture) => at(&kept.profile.name, text::SIGNED_IN, picture.clone()),
    })
    .unwrap_or_else(|| at(text::SIGNED_OUT, text::LOCAL, None))
}

pub fn items(out: &mut Vec<Item>) {
    with(|a| {
        match &a.state {
            State::Out => {
                out.push(kit::heading(text::SIGNED_OUT));
                out.push(kit::note(text::NOTE));
                out.push(kit::buttons([kit::button_if(ID_SIGN_IN, text::SIGN_IN, a.site.is_some())]));
            }
            State::Waiting(..) => {
                out.push(kit::heading(text::IN_BROWSER));
                out.push(kit::note(text::COMES_BACK));
                out.push(kit::buttons([kit::button(ID_PAGE_AGAIN, text::PAGE_AGAIN), kit::button(ID_CANCEL, text::CANCEL)]));
            }
            State::In(kept, _) => {
                out.push(kit::heading(&kept.profile.name));
                out.push(kit::note(text::SCOPE));
                out.push(kit::buttons([kit::button(ID_SITE_SETTINGS, text::SITE_SETTINGS), kit::button(ID_SIGN_OUT, text::SIGN_OUT)]));
            }
        }
        out.push(kit::warn(a.said.unwrap_or_default()));
    });
}

pub fn event(event: &Event) {
    let Event::Click(id) = event else { return };
    match *id {
        ID_SIGN_IN => sign_in(),
        ID_CANCEL => {
            with(|a| {
                if let State::Waiting(cancel, _) = std::mem::take(&mut a.state) {
                    cancel.cancel();
                }
                a.turn += 1;
                a.said = None;
            });
        }
        ID_PAGE_AGAIN => {
            let page = with(|a| match &a.state {
                State::Waiting(_, page) => Some((a.turn, page.clone())),
                _ => None,
            });
            if let Some((turn, page)) = page.flatten() {
                browse(turn, page);
            }
        }
        ID_SITE_SETTINGS => {
            if let Some((turn, page)) = with(|a| a.site.as_ref().map(|s| (a.turn, s.settings_page()))).flatten() {
                browse(turn, page);
            }
        }
        ID_SIGN_OUT => sign_out(),
        _ => {}
    }
}

fn sign_in() {
    let begun = with(|a| {
        let (State::Out, Some(site)) = (&a.state, a.site.clone()) else { return None };
        a.turn += 1;
        let door = match site.open_door(&account::device()) {
            Ok(door) => door,
            Err(e) => {
                log(&format!("account: no port to wait at ({e})"));
                a.said = Some(text::NO_PORT);
                return None;
            }
        };
        let cancel = Arc::new(Cancel::default());
        a.said = None;
        a.state = State::Waiting(cancel.clone(), door.page.clone());
        Some((a.turn, site, cancel, door))
    });
    if let Some((turn, site, cancel, door)) = begun.flatten() {
        browse(turn, door.page.clone());
        aside(turn, move |tell| match site.sign_in(&door, &cancel) {
            Ok(kept) => {
                let picture = picture_of(&kept);
                tell(News::SignedIn(kept, picture));
            }
            Err(why) => tell(News::Failed(why)),
        });
    }
}

/// Out here at once, whatever the site answers.
fn sign_out() {
    let left = with(|a| {
        let State::In(kept, _) = std::mem::take(&mut a.state) else { return None };
        a.turn += 1;
        a.said = forget(&a.store);
        Some((a.turn, a.site.clone()?, kept))
    });
    if let Some((turn, site, kept)) = left.flatten() {
        aside(turn, move |tell| {
            if !kept.sign_out(&site) {
                tell(News::Say(text::NOT_TOLD));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// On a thread of its own, with an account of its own in a folder that is not there; `NEWS` is given in by hand.
    fn alone(test: impl FnOnce() + Send + 'static) {
        static ONE: Mutex<()> = Mutex::new(());
        let _one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
        std::thread::spawn(|| {
            let dir = std::env::temp_dir().join(format!("ft-account-page-{}", std::process::id()));
            let store = Store::new(&dir);
            ACCOUNT.with(|a| *a.borrow_mut() = Some(Account { site: None, store, state: State::Out, turn: 0, said: None, asked: None }));
            test();
        })
        .join()
        .unwrap();
    }

    fn hear(turn: u32, news: News) {
        NEWS.lock().unwrap().push((turn, news));
        assert!(arrived());
    }

    fn shown() -> Vec<Item> {
        let mut all = Vec::new();
        items(&mut all);
        all
    }

    fn waiting() -> Arc<Cancel> {
        let cancel = Arc::new(Cancel::default());
        with(|a| {
            a.turn += 1;
            a.state = State::Waiting(cancel.clone(), "http://127.0.0.1:1/".into());
        });
        cancel
    }

    #[test]
    fn a_sign_in_waits_for_the_browser_then_shows_the_person() {
        alone(|| {
            assert_eq!(person(false).name, text::SIGNED_OUT);
            waiting();
            assert!(shown().contains(&kit::heading(text::IN_BROWSER)));
            assert_eq!(person(false).note, text::WAITING);
            hear(1, News::SignedIn(account::kept_for_tests("夜羽"), None));
            assert_eq!((person(false).name.as_str(), person(false).note.as_str()), ("夜羽", text::SIGNED_IN));
            // The folder is not there, so nothing could be saved, and that is said.
            assert!(shown().contains(&kit::warn(text::NOT_KEPT)));
            hear(1, News::Gone);
            assert_eq!(person(false).name, text::SIGNED_OUT);
            assert!(shown().contains(&kit::warn(text::SIGNED_OUT_THERE)));
        });
    }

    #[test]
    fn a_sign_in_taken_back_stays_out() {
        alone(|| {
            let cancel = waiting();
            event(&Event::Click(ID_CANCEL));
            assert!(cancel.cancelled());
            hear(1, News::SignedIn(account::kept_for_tests("夜羽"), None));
            hear(1, News::Failed(Why::Denied));
            assert_eq!(person(false).name, text::SIGNED_OUT);
            assert!(!shown().contains(&kit::warn(text::DENIED)));
        });
    }

    #[test]
    fn a_failure_is_said_and_can_be_tried_again() {
        alone(|| {
            waiting();
            hear(1, News::Failed(Why::Offline));
            let all = shown();
            assert!(all.contains(&kit::warn(text::OFFLINE)), "{all:?}");
            assert!(all.contains(&kit::buttons([kit::button_if(ID_SIGN_IN, text::SIGN_IN, false)])), "off without a site: {all:?}");
        });
    }

    #[test]
    fn signing_out_is_at_once() {
        alone(|| {
            hear(0, News::Read(Some((account::kept_for_tests("夜羽"), None))));
            assert_eq!(person(true).name, "夜羽");
            event(&Event::Click(ID_SIGN_OUT));
            assert_eq!(person(true).name, text::SIGNED_OUT);
            // What an earlier look found comes too late.
            hear(0, News::Changed(account::kept_for_tests("夜羽"), None));
            assert_eq!(person(true).name, text::SIGNED_OUT);
        });
    }
}
