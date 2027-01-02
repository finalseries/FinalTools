//! What Windows is asked for this module beside files: whether the text in pictures may be read now (REQ-1528), its
//! languages, its folders for screenshots, and the calendar.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::SeqCst};
use std::sync::OnceLock;

use ft_prefs_core::dnd::{fullscreen, Front, Platform};
use ft_shots_core::query::{Calendar, Day};
use ft_shots_core::Time;
use windows::core::GUID;
use windows::Win32::Foundation::{ERROR_SUCCESS, HANDLE, SYSTEMTIME};
use windows::Win32::System::Power::{
    GetSystemPowerStatus, PowerSettingRegisterNotification, DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS, POWERBROADCAST_SETTING, SYSTEM_POWER_STATUS,
};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Time::{SystemTimeToFileTime, TzSpecificLocalTimeToSystemTime};
use windows::Win32::UI::WindowsAndMessaging::DEVICE_NOTIFY_CALLBACK;

use super::disk;
use super::look::Role;
use super::Why;

/// What is going on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Calm {
    pub capture: bool,
    pub recording: bool,
    pub full_screen: bool,
    pub saver: bool,
    pub battery: bool,
}

impl Calm {
    /// Why nothing is read, if so. Of the battery only pictures from before have to wait for.
    pub fn waits(self) -> Option<Why> {
        let all = [(self.recording, Why::Recording), (self.capture, Why::Capture), (self.full_screen, Why::FullScreen), (self.saver, Why::EnergySaver)];
        all.into_iter().find(|w| w.0).map(|w| w.1)
    }
}

static CAPTURE: AtomicBool = AtomicBool::new(false);
static RECORDING: AtomicBool = AtomicBool::new(false);
static SAVER: AtomicU32 = AtomicU32::new(0);
static CHANGED: OnceLock<fn()> = OnceLock::new();

fn changed() {
    if let Some(told) = CHANGED.get() {
        told();
    }
}

/// What the screenshot extension does now.
pub fn capturing(capture: bool, recording: bool) {
    if (CAPTURE.swap(capture, SeqCst), RECORDING.swap(recording, SeqCst)) != (capture, recording) {
        changed();
    }
}

/// Energy saver, which Windows 11 has apart from the battery saver since 24H2. 0 is off. The bindings do not have it.
/// https://learn.microsoft.com/en-us/windows/win32/power/power-setting-guids
const ENERGY_SAVER: GUID = GUID::from_u128(0x550E8400_E29B_41D4_A716_446655440000);
/// GUID_ACDC_POWER_SOURCE
const POWER_SOURCE: GUID = GUID::from_u128(0x5D3E9A59_E9D5_4B00_A6BD_FF34FF516548);

unsafe extern "system" fn power(_: *const core::ffi::c_void, _: u32, setting: *const core::ffi::c_void) -> u32 {
    let setting: *const POWERBROADCAST_SETTING = setting.cast();
    // SAFETY: Windows gives the setting that changed with its data after it, for the call. The data is read only when it
    // is as long as a number. https://learn.microsoft.com/en-us/windows/win32/api/winuser/ns-winuser-powerbroadcast_setting
    unsafe {
        if !setting.is_null() && (*setting).PowerSetting == ENERGY_SAVER && (*setting).DataLength >= 4 {
            SAVER.store((&raw const (*setting).Data).cast::<u32>().read_unaligned(), SeqCst);
        }
    }
    changed();
    0
}

/// Calls `told`, on any thread, when something of [`now`] changed that Windows or the extension says. Once for the program.
pub fn listen(told: fn()) {
    if CHANGED.set(told).is_err() {
        return;
    }
    // Both stay until the program ends, and so does what they point to.
    static ASKS: DEVICE_NOTIFY = DEVICE_NOTIFY(DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS { Callback: Some(power), Context: std::ptr::null_mut() });
    for setting in [&ENERGY_SAVER, &POWER_SOURCE] {
        let mut registered = std::ptr::null_mut();
        // SAFETY: the parameters are never freed and the callback takes nothing with it.
        // https://learn.microsoft.com/en-us/windows/win32/api/powersetting/nf-powersetting-powersettingregisternotification
        let result = unsafe { PowerSettingRegisterNotification(setting, DEVICE_NOTIFY_CALLBACK, HANDLE((&raw const ASKS.0).cast_mut().cast()), &mut registered) };
        if result != ERROR_SUCCESS {
            crate::util::log(&format!("shots: Windows does not tell of its power settings ({})", result.0));
        }
    }
}

#[allow(non_camel_case_types)]
struct DEVICE_NOTIFY(DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS);
// SAFETY: it is only read, and its pointer is null.
unsafe impl Sync for DEVICE_NOTIFY {}

pub fn now() -> Calm {
    let mut power = SYSTEM_POWER_STATUS::default();
    // SAFETY: the structure is written whole. Without an answer it says neither.
    let known = unsafe { GetSystemPowerStatus(&mut power) }.is_ok();
    let mut desk = crate::guard::Desk;
    let front = desk.foreground().map(|seen| desk.front(seen));
    Calm {
        capture: CAPTURE.load(SeqCst),
        recording: RECORDING.load(SeqCst),
        full_screen: matches!(front, Some(Front::Other { geometry: Some(g), .. }) if fullscreen(&g, crate::guard::RULE)),
        // Before 24H2 it is the battery saver.
        saver: SAVER.load(SeqCst) != 0 || known && power.SystemStatusFlag == 1,
        battery: known && power.ACLineStatus == 0,
    }
}

/// The languages of Windows, in the order the person put them in.
pub fn languages() -> Vec<String> {
    use windows::System::UserProfile::GlobalizationPreferences;
    let list = GlobalizationPreferences::Languages();
    // By index: an iterator ends at one that cannot be read.
    let count = list.as_ref().ok().and_then(|l| l.Size().ok()).unwrap_or(0);
    (0..count).filter_map(|i| Some(list.as_ref().ok()?.GetAt(i).ok()?.to_string_lossy())).collect()
}

/// Where Windows puts screenshots and recordings (REQ-1503 ②).
pub fn folders() -> Vec<(Vec<u16>, Role)> {
    #[cfg(feature = "desktop-tests")]
    if let Some(it) = stand_in::folder() {
        return stand_in::places(&it);
    }
    use windows::Win32::UI::Shell::{FOLDERID_AppCaptures, FOLDERID_Screenshots, FOLDERID_Videos, SHGetKnownFolderPath, KF_FLAG_DONT_VERIFY};
    let folder = |id: &GUID| {
        // SAFETY: the shell gives a string of its own, which is taken over whole.
        let path = unsafe { SHGetKnownFolderPath(id, KF_FLAG_DONT_VERIFY, None).ok().map(|p| crate::util::take_co_string(p)) }?;
        Some(path.encode_utf16().collect::<Vec<u16>>())
    };
    let mut out: Vec<(Vec<u16>, Role)> = Vec::new();
    out.extend(folder(&FOLDERID_Screenshots).map(|p| (p, Role::Shots)));
    out.extend(folder(&FOLDERID_AppCaptures).map(|p| (p, Role::Captures)));
    if let Some(videos) = folder(&FOLDERID_Videos) {
        // Windows has no number for this one. Its name on the drive is the first, whatever Explorer shows; the others are
        // for a folder that was made with the name it shows.
        const NAMES: [&str; 5] = ["Screen Recordings", "屏幕录制", "螢幕錄製", "螢幕錄影", "屏幕錄製"];
        let all = NAMES.map(|n| disk::join(&videos, &n.encode_utf16().collect::<Vec<_>>()));
        let there: Vec<_> = all.iter().filter(|p| disk::stat(p).is_ok()).cloned().collect();
        // One that is not there yet is waited for.
        let films = if there.is_empty() { all[..1].to_vec() } else { there };
        out.extend(films.into_iter().map(|p| (p, Role::Films)));
    }
    out
}

/// Builds for desktop tests only: `FT_SHOTS_PLACES` names a folder that has all the places in it, so that a run neither
/// reads nor shows the pictures of whoever runs it. No other build knows it.
#[cfg(feature = "desktop-tests")]
pub mod stand_in {
    use std::ffi::{OsStr, OsString};
    use std::os::windows::ffi::{OsStrExt, OsStringExt};

    use super::super::look::is_under;
    use super::super::work::Choice;
    use super::*;

    /// Empty where it cannot be used: then there is no place at all, rather than the real ones.
    pub fn folder() -> Option<Vec<u16>> {
        std::env::var_os("FT_SHOTS_PLACES").map(|p| full(&p))
    }

    fn full(path: &OsStr) -> Vec<u16> {
        std::path::absolute(path).map_or(Vec::new(), |p| disk::tidy(&p.as_os_str().encode_wide().collect::<Vec<_>>()))
    }

    pub fn places(it: &[u16]) -> Vec<(Vec<u16>, Role)> {
        let all = [("Screenshots", Role::Shots), ("Screen Recordings", Role::Films), ("Captures", Role::Captures)];
        all.into_iter().filter(|_| !it.is_empty()).map(|(name, role)| (disk::join(it, &name.encode_utf16().collect::<Vec<_>>()), role)).collect()
    }

    /// The folders of the settings, of which only those in it count.
    pub fn choice(mut c: Choice) -> Choice {
        if let Some(it) = folder() {
            keep(&it, &mut c);
        }
        c
    }

    pub fn keep(it: &[u16], c: &mut Choice) {
        let it = disk::fold(it);
        let is_in = |p: &OsStr| !it.is_empty() && is_under(&disk::fold(&full(p)), &it);
        for p in [&mut c.saved, &mut c.films] {
            if !is_in(&OsString::from_wide(p)) {
                p.clear();
            }
        }
        c.search.added.retain(|p| is_in(OsStr::new(p)));
    }
}

/// The day it is on this computer.
pub fn today() -> Day {
    Clock.today()
}

/// The calendar and time zone of this computer.
pub struct Clock;

impl Calendar for Clock {
    fn today(&self) -> Day {
        // SAFETY: it only returns the time.
        let t = unsafe { GetLocalTime() };
        Day { year: t.wYear.into(), month: t.wMonth as u8, day: t.wDay as u8 }
    }

    fn start(&self, day: Day) -> Time {
        // A day begins later where the clock is put forward at midnight: Windows says no time for what is skipped.
        let hour = |hour: u16| {
            let local = SYSTEMTIME { wYear: u16::try_from(day.year).ok()?, wMonth: day.month.into(), wDay: day.day.into(), wHour: hour, ..Default::default() };
            let (mut world, mut file) = Default::default();
            // SAFETY: all of them are this function's.
            unsafe {
                TzSpecificLocalTimeToSystemTime(None, &local, &mut world).ok()?;
                SystemTimeToFileTime(&world, &mut file).ok()?;
            }
            Some(disk::millis((i64::from(file.dwHighDateTime) << 32) | i64::from(file.dwLowDateTime)))
        };
        hour(0).or_else(|| hour(1)).unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_day_is_as_long_as_the_calendar_says() {
        let today = Clock.today();
        let start = Clock.start(today);
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64;
        assert!((0..=25 * 3_600_000).contains(&(now - start)), "{}", now - start);
        let hours = (Clock.start(Day { year: 2027, month: 1, day: 1 }) - Clock.start(Day { year: 2026, month: 12, day: 31 })) / 3_600_000;
        assert_eq!(hours, 24);
        assert!(Clock.start(Day { year: 1500, month: 1, day: 1 }) <= 0, "out of what Windows knows");
    }

    #[cfg(feature = "desktop-tests")]
    #[test]
    fn only_what_is_in_the_folder_of_a_test_counts() {
        let w = |s: &str| s.encode_utf16().collect::<Vec<_>>();
        let it = w(r"C:\run");
        let places: Vec<_> = stand_in::places(&it).into_iter().map(|p| String::from_utf16_lossy(&p.0)).collect();
        assert_eq!(places, [r"C:\run\Screenshots", r"C:\run\Screen Recordings", r"C:\run\Captures"]);
        let mut c = super::super::work::Choice { saved: w(r"c:\RUN\saved"), films: w(r"C:\run\..\Users"), ..Default::default() };
        c.search.added = vec![r"C:\runs".into(), r"C:\run\added\".into(), String::new()];
        let mut none = c.clone();
        stand_in::keep(&it, &mut c);
        assert_eq!((c.saved, c.films, c.search.added), (w(r"c:\RUN\saved"), vec![], vec![r"C:\run\added\".to_string()]));
        stand_in::keep(&[], &mut none);
        assert!(stand_in::places(&[]).is_empty() && none.saved.is_empty() && none.search.added.is_empty());
    }

    #[test]
    fn what_goes_first() {
        let all = Calm { capture: true, recording: true, full_screen: true, saver: true, battery: true };
        assert_eq!(all.waits(), Some(Why::Recording));
        assert_eq!(Calm { battery: true, ..Calm::default() }.waits(), None);
        assert_eq!(Calm { saver: true, ..Calm::default() }.waits(), Some(Why::EnergySaver));
        let _ = (now(), languages());
    }
}
