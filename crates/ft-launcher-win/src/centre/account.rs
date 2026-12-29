//! The person at the column's foot and their page: signing in with their yohaneowo.com account ([`crate::account`])
//! and out again. The program works whole without one; nothing is asked of the site before the person signs in.

use std::cell::RefCell;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use ft_actions_win::Outcome;
use ft_common::lang::Text;
use ft_ui::centre::Person;
use ft_ui::picture::Picture;

use super::kit::{self, Event, Id, Item};
use super::{open_address, Waker};
use crate::account::{self, Cancel, Kept, Site, Standing, Store, Why};
use crate::util::log;

pub const ID_SIGN_IN: Id = 170;
pub const ID_CANCEL: Id = 171;
pub const ID_PAGE_AGAIN: Id = 172;
pub const ID_SIGN_OUT: Id = 173;
pub const ID_SITE_SETTINGS: Id = 174;

pub mod text {
    use ft_common::lang::Text;

    pub const SIGNED_OUT: Text = Text::new("未登录", "Not Signed In");
    pub const LOCAL: Text = Text::new("本机使用", "On This PC");
    pub const NOTE: Text = Text::new("用 yohaneowo.com 的账号登录，这里会显示你的名称和头像。不登录也可以使用 FinalTools 的全部功能。", "Sign in with a yohaneowo.com account to show your name and picture here. You can use everything in FinalTools without signing in.");
    pub const SIGN_IN: Text = Text::new("用浏览器登录", "Sign In with Browser");
    pub const IN_BROWSER: Text = Text::new("请在浏览器里继续", "Continue in Your Browser");
    pub const WAITING: Text = Text::new("等待允许", "Waiting for Approval");
    pub const COMES_BACK: Text = Text::new("在打开的网页上按「允许登录」，登录结果会自动回到这里。", "Allow the sign-in on the page that opened. FinalTools continues automatically.");
    pub const PAGE_AGAIN: Text = Text::new("重新打开网页", "Reopen Page");
    pub const CANCEL: Text = Text::new("取消", "Cancel");
    pub const SIGNED_IN: Text = Text::new("已登录", "Signed In");
    pub const SCOPE: Text = Text::new("已用 yohaneowo.com 账号登录。这个版本只读取你的名称和头像；设置、剪贴板记录和扩展都留在这台电脑。", "Signed in with your yohaneowo.com account. This version only reads your name and picture. Your settings, clipboard history, and extensions stay on this PC.");
    pub const SITE_SETTINGS: Text = Text::new("管理账号", "Manage Account");
    pub const SIGN_OUT: Text = Text::new("退出登录", "Sign Out");
    pub const OFFLINE: Text = Text::new("连接不到 yohaneowo.com，请检查网络后再试。", "Couldn’t connect to yohaneowo.com. Check your network connection and try again.");
    pub const SITE_FAILED: Text = Text::new("yohaneowo.com 暂时无法登录，请稍后再试。", "You can’t sign in to yohaneowo.com right now. Try again later.");
    pub const DENIED: Text = Text::new("你在浏览器里选择了不允许，没有登录。", "You didn’t allow the sign-in in your browser, so you’re not signed in.");
    pub const EXPIRED: Text = Text::new("这次登录已过期，请重新登录。", "This sign-in has expired. Sign in again.");
    pub const NO_PORT: Text = Text::new("无法在本机等待浏览器的结果，请稍后再试。", "FinalTools couldn’t receive the result from your browser. Try again later.");
    pub const NO_BROWSER: Text = Text::new("无法打开浏览器。", "Your browser couldn’t be opened.");
    pub const NOT_KEPT: Text = Text::new("登录信息没有保存成功，下次启动 FinalTools 需要重新登录。", "Your sign-in couldn’t be saved. You’ll need to sign in again the next time FinalTools opens.");
    pub const SIGNED_OUT_THERE: Text = Text::new("这台电脑的登录已失效，请重新登录。", "You’re no longer signed in on this PC. Sign in again.");
    pub const NOT_TOLD: Text = Text::new("这台电脑已退出登录，但没有通知到网站。可以在网站的账号设置里登出这台电脑。", "You’re signed out on this PC, but the website couldn’t be notified. To finish, sign out this PC in your account settings on the website.");
    pub const NOT_FORGOTTEN: Text = Text::new("已退出登录，但这台电脑上的登录信息没有删除成功。", "You’re signed out, but the sign-in information on this PC couldn’t be deleted.");
    pub const NEITHER: Text = Text::new("已退出登录，但这台电脑上的登录信息没有删除成功，也没有通知到网站。可以在网站的账号设置里登出这台电脑。", "You’re signed out, but the sign-in information on this PC couldn’t be deleted and the website couldn’t be notified. To finish, sign out this PC in your account settings on the website.");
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
    said: Option<Text>,
    asked: Option<Instant>,
    /// What an earlier run kept is being read: until then it is not known whether the person is signed in.
    reading: bool,
    /// It could not be begun: the window's next opening tries again.
    unread: bool,
    /// A look asked for meanwhile, by the age it allows.
    look: Option<Duration>,
    /// Counts the tries at the browser, and the sign-ins that ended: only the last one's failure is said.
    tries: u32,
}

impl Account {
    fn new(site: Option<Site>, store: Store) -> Account {
        Account { site, store, state: State::Out, turn: 0, said: None, asked: None, reading: false, unread: false, look: None, tries: 0 }
    }

    /// The site was not told of the sign-out; a file that could not be deleted is still said.
    fn not_told(&mut self) {
        self.said = Some(if self.said == Some(text::NOT_FORGOTTEN) { text::NEITHER } else { text::NOT_TOLD });
    }

    fn tries_the_browser(&mut self) -> u32 {
        self.tries += 1;
        self.said = self.said.filter(|t| *t != text::NO_BROWSER);
        self.tries
    }

    fn can_sign_in(&self) -> bool {
        self.site.is_some() && !self.reading
    }
}

enum News {
    Read(Option<(Kept, Option<Picture>)>),
    SignedIn(Kept, Option<Picture>),
    Failed(Why),
    /// The kept sign-in, looked at again.
    Changed(Kept, Option<Picture>),
    Gone,
    NotTold,
    NoBrowser(u32),
}

thread_local! {
    static ACCOUNT: RefCell<Option<Account>> = const { RefCell::new(None) };
}

/// How often, and how far apart, a thread tries to tell the window of its news while the window's queue is full.
const TELLS: u32 = 50;
const TELL_AGAIN: Duration = Duration::from_millis(200);

/// What the threads found, for [`arrived`].
static NEWS: Mutex<Vec<(u32, News)>> = Mutex::new(Vec::new());

/// Installed once by the app, before the window is made.
pub fn install(data_dir: &Path, user_agent: String) {
    let site = Site::new(data_dir, user_agent);
    ACCOUNT.with(|a| *a.borrow_mut() = Some(Account::new(site, Store::new(data_dir))));
}

fn with<R>(f: impl FnOnce(&mut Account) -> R) -> Option<R> {
    ACCOUNT.with(|a| a.borrow_mut().as_mut().map(f))
}

/// Runs `work` on a thread of its own; what it tells comes to [`arrived`]. False when there is no thread for it.
fn aside(turn: u32, work: impl FnOnce(&dyn Fn(News)) + Send + 'static) -> bool {
    let waker: Waker = super::waker();
    let tell = move |news: News| {
        NEWS.lock().unwrap_or_else(PoisonError::into_inner).push((turn, news));
        if !heard(&waker) {
            log("account: the window was not told of news; it is taken when the window opens next");
        }
    };
    let started = std::thread::Builder::new().name("account".into()).spawn(move || work(&tell));
    if let Err(e) = &started {
        log(&format!("account: its thread did not start ({e})"));
    }
    started.is_ok()
}

/// Tells the window that there is news, again while its queue is full. Without a window there is nobody to tell.
fn heard(waker: &Waker) -> bool {
    waker.0 == 0
        || (0..TELLS).any(|n| {
            if n > 0 {
                std::thread::sleep(TELL_AGAIN);
            }
            waker.account()
        })
}

fn picture_of(kept: &Kept) -> Option<Picture> {
    Picture::from_sent(&kept.picture)
}

/// The window is there: what an earlier run kept is read.
pub fn start() {
    let read = with(|a| {
        a.reading = true;
        (a.turn, a.store.clone())
    });
    if let Some((turn, store)) = read {
        let started = aside(turn, move |tell| {
            tell(News::Read(store.load().map(|k| {
                let p = picture_of(&k);
                (k, p)
            })))
        });
        with(|a| a.unread = !started);
    }
}

/// The window opened: a sign-in is looked at again, now and then.
pub fn opened() {
    // What the window could not be told of.
    arrived();
    if with(|a| a.unread) == Some(true) {
        start();
    }
    look_again(OPENED);
}

/// The person's page is shown.
pub fn enter() {
    look_again(LOOKED);
}

fn look_again(age: Duration) {
    let due = with(|a| {
        if a.reading {
            a.look = Some(a.look.map_or(age, |l| l.min(age)));
            return None;
        }
        let State::In(kept, _) = &a.state else { return None };
        if a.asked.is_some_and(|t| t.elapsed() < age) {
            return None;
        }
        let work = (a.turn, a.site.clone()?, kept.clone(), a.asked);
        a.asked = Some(Instant::now());
        Some(work)
    });
    if let Some((turn, site, kept, before)) = due.flatten() {
        let started = aside(turn, move |tell| match site.look_again(&kept) {
            Standing::Changed(k) => {
                let p = picture_of(&k);
                tell(News::Changed(k, p));
            }
            Standing::Gone => tell(News::Gone),
            Standing::Same | Standing::Unknown => {}
        });
        if !started {
            with(|a| a.asked = before);
        }
    }
}

/// The threads found something. True when the window has something else to show.
pub fn arrived() -> bool {
    let news = std::mem::take(&mut *NEWS.lock().unwrap_or_else(PoisonError::into_inner));
    let mut unwanted = Vec::new();
    let mut look = None;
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
                    a.reading = false;
                    look = a.look.take();
                    if let Some((k, p)) = kept {
                        a.state = State::In(k, p);
                    }
                }
                News::SignedIn(k, p) => {
                    a.tries += 1;
                    a.said = keep(&a.store, &k);
                    a.asked = Some(Instant::now());
                    a.state = State::In(k, p);
                }
                News::Failed(why) => {
                    a.tries += 1;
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
                News::NotTold => a.not_told(),
                News::NoBrowser(n) if n == a.tries => a.said = Some(text::NO_BROWSER),
                News::NoBrowser(_) => {}
            }
        }
    });
    if let Some(age) = look {
        look_again(age);
    }
    for (site, kept) in unwanted {
        aside(0, move |_| {
            kept.sign_out(&site);
        });
    }
    any
}

fn keep(store: &Store, kept: &Kept) -> Option<Text> {
    store.save(kept).err().map(|e| {
        log(&format!("account: the sign-in was not saved ({e})"));
        text::NOT_KEPT
    })
}

fn forget(store: &Store) -> Option<Text> {
    store.forget().err().map(|e| {
        log(&format!("account: the kept sign-in was not deleted ({e})"));
        text::NOT_FORGOTTEN
    })
}

/// Opens `address`, made by [`Site`], in the person's browser. That an earlier try did not is no longer said.
fn browse(turn: u32, address: String) {
    let Some(n) = with(Account::tries_the_browser) else { return };
    let started = aside(turn, move |tell| {
        if !matches!(open_address("account", &address), Outcome::Done) {
            tell(News::NoBrowser(n));
        }
    });
    if !started {
        with(|a| a.said = Some(text::NO_BROWSER));
    }
}

pub fn person(selected: bool) -> Person {
    let at = |name: &str, note: &str, picture: Option<Picture>| Person { name: name.to_string(), note: note.to_string(), picture, selected };
    with(|a| match &a.state {
        State::Out => at(text::SIGNED_OUT.s(), text::LOCAL.s(), None),
        State::Waiting(..) => at(text::SIGNED_OUT.s(), text::WAITING.s(), None),
        State::In(kept, picture) => at(&kept.profile.name, text::SIGNED_IN.s(), picture.clone()),
    })
    .unwrap_or_else(|| at(text::SIGNED_OUT.s(), text::LOCAL.s(), None))
}

pub fn items(out: &mut Vec<Item>) {
    with(|a| {
        match &a.state {
            State::Out => {
                out.push(kit::heading(text::SIGNED_OUT.s()));
                out.push(kit::note(text::NOTE.s()));
                out.push(kit::buttons([kit::button_if(ID_SIGN_IN, text::SIGN_IN.s(), a.can_sign_in())]));
            }
            State::Waiting(..) => {
                out.push(kit::heading(text::IN_BROWSER.s()));
                out.push(kit::note(text::COMES_BACK.s()));
                out.push(kit::buttons([kit::button(ID_PAGE_AGAIN, text::PAGE_AGAIN.s()), kit::button(ID_CANCEL, text::CANCEL.s())]));
            }
            State::In(kept, _) => {
                out.push(kit::heading(&kept.profile.name));
                out.push(kit::note(text::SCOPE.s()));
                out.push(kit::buttons([kit::button(ID_SITE_SETTINGS, text::SITE_SETTINGS.s()), kit::button(ID_SIGN_OUT, text::SIGN_OUT.s())]));
            }
        }
        out.push(kit::warn(a.said.map_or("", |t| t.s())));
    });
}

pub fn event(event: &Event) {
    let Event::Click(id) = event else { return };
    match *id {
        ID_SIGN_IN => sign_in(),
        ID_CANCEL => {
            with(|a| {
                // The sign-in may have come in just before this press was heard.
                let State::Waiting(cancel, _) = &a.state else { return };
                cancel.cancel();
                a.state = State::Out;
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
        if !a.can_sign_in() {
            return None;
        }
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
        let page = door.page.clone();
        let waits = aside(turn, move |tell| match site.sign_in(&door, &cancel) {
            Ok(kept) => {
                let picture = picture_of(&kept);
                tell(News::SignedIn(kept, picture));
            }
            Err(why) => tell(News::Failed(why)),
        });
        if waits {
            browse(turn, page);
        } else {
            with(|a| {
                a.state = State::Out;
                a.said = Some(text::NO_PORT);
            });
        }
    }
}

/// Out here at once, whatever the site answers.
fn sign_out() {
    let left = with(|a| {
        if !matches!(a.state, State::In(..)) {
            return None;
        }
        let State::In(kept, _) = std::mem::take(&mut a.state) else { return None };
        a.turn += 1;
        a.said = forget(&a.store);
        Some((a.turn, a.site.clone()?, kept))
    });
    if let Some((turn, site, kept)) = left.flatten() {
        let started = aside(turn, move |tell| {
            let told = kept.sign_out(&site);
            log(if told { "account: the site was told of the sign-out" } else { "account: the site was not told of the sign-out" });
            if !told {
                tell(News::NotTold);
            }
        });
        if !started {
            with(Account::not_told);
        }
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
            ACCOUNT.with(|a| *a.borrow_mut() = Some(Account::new(None, store)));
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
            assert!(shown().contains(&kit::heading(text::IN_BROWSER.s())));
            assert_eq!(person(false).note, text::WAITING);
            hear(1, News::SignedIn(account::kept_for_tests("夜羽"), None));
            assert_eq!((person(false).name.as_str(), person(false).note.as_str()), ("夜羽", text::SIGNED_IN.s()));
            // The folder is not there, so nothing could be saved, and that is said.
            assert!(shown().contains(&kit::warn(text::NOT_KEPT.s())));
            hear(1, News::Gone);
            assert_eq!(person(false).name, text::SIGNED_OUT);
            assert!(shown().contains(&kit::warn(text::SIGNED_OUT_THERE.s())));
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
            assert!(!shown().contains(&kit::warn(text::DENIED.s())));
        });
    }

    /// The press was on its way as the sign-in came in: the person is signed in, here and in the file.
    #[test]
    fn a_cancel_that_comes_too_late_changes_nothing() {
        alone(|| {
            waiting();
            hear(1, News::SignedIn(account::kept_for_tests("夜羽"), None));
            event(&Event::Click(ID_CANCEL));
            assert_eq!(person(false).name, "夜羽");
            assert_eq!(with(|a| a.turn), Some(1));
        });
    }

    /// Until what was kept is read nobody can sign in over it, and a look asked for meanwhile is made after.
    #[test]
    fn nothing_is_begun_before_what_was_kept_is_read() {
        alone(|| {
            with(|a| {
                a.site = Site::for_tests();
                a.reading = true;
            });
            let button = |on| kit::buttons([kit::button_if(ID_SIGN_IN, text::SIGN_IN.s(), on)]);
            assert!(shown().contains(&button(false)));
            event(&Event::Click(ID_SIGN_IN));
            assert_eq!((person(false).note.as_str(), with(|a| a.turn)), (text::LOCAL.s(), Some(0)));
            opened();
            enter();
            assert_eq!(with(|a| (a.look, a.asked.is_some())), Some((Some(LOOKED), false)));
            hear(0, News::Read(Some((account::kept_for_tests("夜羽"), None))));
            assert_eq!(with(|a| (a.look, a.asked.is_some())), Some((None, true)), "looked at now");
            with(|a| a.state = State::Out);
            assert!(shown().contains(&button(true)));
        });
    }

    #[test]
    fn a_failure_is_said_and_can_be_tried_again() {
        alone(|| {
            waiting();
            hear(1, News::Failed(Why::Offline));
            let all = shown();
            assert!(all.contains(&kit::warn(text::OFFLINE.s())), "{all:?}");
            assert!(all.contains(&kit::buttons([kit::button_if(ID_SIGN_IN, text::SIGN_IN.s(), false)])), "off without a site: {all:?}");
        });
    }

    #[test]
    fn another_try_at_the_browser_takes_back_that_it_did_not_open() {
        alone(|| {
            waiting();
            let no_browser = || shown().contains(&kit::warn(text::NO_BROWSER.s()));
            let first = with(Account::tries_the_browser).unwrap();
            hear(1, News::NoBrowser(first));
            assert!(no_browser());
            let second = with(Account::tries_the_browser).unwrap();
            assert!(!no_browser());
            hear(1, News::NoBrowser(first));
            assert!(!no_browser(), "the first one's failure comes late");
            // Nor does it hide what the sign-in said of itself.
            hear(1, News::SignedIn(account::kept_for_tests("夜羽"), None));
            hear(1, News::NoBrowser(second));
            assert!(shown().contains(&kit::warn(text::NOT_KEPT.s())));
        });
    }

    /// Neither here nor there: the person hears of both, not that this computer is signed out.
    #[test]
    fn a_file_that_stays_is_said_though_the_site_was_not_told_either() {
        alone(|| {
            hear(0, News::NotTold);
            assert!(shown().contains(&kit::warn(text::NOT_TOLD.s())));
            with(|a| a.said = Some(text::NOT_FORGOTTEN));
            // Whatever the language is by then: it is shown in that one.
            ft_common::lang::with(ft_common::lang::Lang::En, || {
                assert!(shown().contains(&kit::warn(text::NOT_FORGOTTEN.both()[1])));
                hear(0, News::NotTold);
            });
            assert!(shown().contains(&kit::warn(text::NEITHER.s())));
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
