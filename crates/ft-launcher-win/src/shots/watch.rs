//! Folders that are watched. Windows does not let a folder be renamed or moved while something in it is open, and a
//! watched folder is. So each is watched with an opportunistic lock on it, which asks for the folder back: it is let go
//! at once, and the other program goes on (SAFE-1502).
//!
//! The thread here only waits, so that nothing else holds that up.
//! https://learn.microsoft.com/en-us/windows/win32/fileio/opportunistic-locks

use std::collections::HashMap;
use std::fs::File;
use std::io;
use std::mem::offset_of;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

use windows::Win32::Foundation::{ERROR_IO_PENDING, HANDLE};
use windows::Win32::Storage::FileSystem::{
    ReadDirectoryChangesW, FILE_ACTION, FILE_ACTION_MODIFIED, FILE_NOTIFY_CHANGE, FILE_NOTIFY_CHANGE_ATTRIBUTES, FILE_NOTIFY_CHANGE_DIR_NAME, FILE_NOTIFY_CHANGE_FILE_NAME,
    FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_NOTIFY_CHANGE_SIZE, FILE_NOTIFY_INFORMATION,
};
use windows::Win32::System::Ioctl::{
    FSCTL_REQUEST_OPLOCK, OPLOCK_LEVEL_CACHE_HANDLE, OPLOCK_LEVEL_CACHE_READ, REQUEST_OPLOCK_CURRENT_VERSION, REQUEST_OPLOCK_INPUT_BUFFER, REQUEST_OPLOCK_INPUT_FLAG_ACK,
    REQUEST_OPLOCK_INPUT_FLAG_REQUEST, REQUEST_OPLOCK_OUTPUT_BUFFER,
};
use windows::Win32::System::Threading::INFINITE;
use windows::Win32::System::IO::{CreateIoCompletionPort, DeviceIoControl, GetQueuedCompletionStatus, PostQueuedCompletionStatus, OVERLAPPED};

pub enum Event {
    /// What was made, changed, renamed or removed, with its path from the watched folder on, and whether only its content
    /// is another.
    Names(u64, Vec<(Vec<u16>, bool)>),
    /// There was too much to tell.
    Lost(u64),
    /// It is not watched any more: it is gone, or somebody wanted it.
    Ended(u64),
}

/// What is watched for.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum For {
    /// The files in a folder, or also in all folders under it.
    Files { deep: bool },
    /// Only which folders are in it.
    Folders,
}

enum Order {
    Watch(u64, File, For, Sender<bool>),
    Leave(u64),
    End,
}

/// Ends when it is dropped.
pub struct Watcher {
    port: Arc<OwnedHandle>,
    orders: Sender<Order>,
}

/// The number of the messages that say that there is an order.
const ORDER: usize = 0;

impl Watcher {
    pub fn new(tell: impl Fn(Event) + Send + 'static) -> io::Result<Watcher> {
        // SAFETY: a new port, with one owner.
        // https://learn.microsoft.com/en-us/windows/win32/api/ioapiset/nf-ioapiset-createiocompletionport
        let port = unsafe { OwnedHandle::from_raw_handle(CreateIoCompletionPort(windows::Win32::Foundation::INVALID_HANDLE_VALUE, None, 0, 1)?.0) };
        let port = Arc::new(port);
        let (orders, rx) = channel();
        let mut waits = Waits { port: port.clone(), tell: Box::new(tell), all: HashMap::new(), ends: false };
        std::thread::Builder::new().name("shots-watch".into()).stack_size(128 << 10).spawn(move || waits.run(&rx))?;
        Ok(Watcher { port, orders })
    }

    fn order(&self, o: Order) {
        let _ = self.orders.send(o);
        // SAFETY: the port is open, and the message has no memory with it.
        let _ = unsafe { PostQueuedCompletionStatus(HANDLE(self.port.as_raw_handle()), 0, ORDER, None) };
    }

    /// Watches this folder, opened for it, from the moment this returns: everything that happens after is told. `false`
    /// when it would stand in the way of others, on drives without such locks: it is not watched then. `key` is not 0.
    pub fn watch(&self, key: u64, folder: File, what: For) -> bool {
        let (says, said) = channel();
        self.order(Order::Watch(key, folder, what, says));
        said.recv().unwrap_or(false)
    }

    /// Something about it may still be told.
    pub fn leave(&self, key: u64) {
        self.order(Order::Leave(key));
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        self.order(Order::End);
    }
}

/// How much can happen before it is asked again. A network takes no more than this at once.
const BYTES: usize = 32 << 10;

/// What Windows writes to while it is asked: it stays where it is until both questions have an answer.
struct Watch {
    /// Gone when it is not watched any more.
    folder: Option<File>,
    what: For,
    changes: OVERLAPPED,
    lock: OVERLAPPED,
    /// Aligned as the structures in it need it.
    buf: Vec<u32>,
    asks: REQUEST_OPLOCK_INPUT_BUFFER,
    broken: REQUEST_OPLOCK_OUTPUT_BUFFER,
    /// How many questions have no answer yet.
    open: u32,
    told: bool,
}

// SAFETY: the pointers in it are for Windows alone, and one thread has it.
unsafe impl Send for Watch {}

struct Waits {
    port: Arc<OwnedHandle>,
    tell: Box<dyn Fn(Event) + Send>,
    all: HashMap<u64, Box<Watch>>,
    ends: bool,
}

impl Watch {
    fn handle(&self) -> Option<HANDLE> {
        self.folder.as_ref().map(|f| HANDLE(f.as_raw_handle()))
    }

    fn filter(&self) -> (bool, FILE_NOTIFY_CHANGE) {
        match self.what {
            For::Folders => (false, FILE_NOTIFY_CHANGE_DIR_NAME),
            For::Files { deep } => {
                let content = FILE_NOTIFY_CHANGE_SIZE | FILE_NOTIFY_CHANGE_LAST_WRITE | FILE_NOTIFY_CHANGE_ATTRIBUTES;
                (deep, FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_DIR_NAME | content)
            }
        }
    }

    fn ask_changes(&mut self) -> bool {
        let Some(handle) = self.handle() else { return false };
        let (deep, filter) = self.filter();
        self.changes = OVERLAPPED::default();
        // SAFETY: the buffer and the structure are part of this boxed value, which is not dropped before the answer (see
        // `Waits::heard`). https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-readdirectorychangesw
        let asked = unsafe { ReadDirectoryChangesW(handle, self.buf.as_mut_ptr().cast(), BYTES as u32, deep, filter, None, Some(&mut self.changes), None) };
        self.open += u32::from(asked.is_ok());
        asked.is_ok()
    }

    /// The answer comes when somebody needs the folder closed, or changed something in it.
    fn ask_lock(&mut self, flag: u32) -> bool {
        let Some(handle) = self.handle() else { return false };
        self.asks = REQUEST_OPLOCK_INPUT_BUFFER {
            StructureVersion: REQUEST_OPLOCK_CURRENT_VERSION as u16,
            StructureLength: size_of::<REQUEST_OPLOCK_INPUT_BUFFER>() as u16,
            RequestedOplockLevel: OPLOCK_LEVEL_CACHE_READ | OPLOCK_LEVEL_CACHE_HANDLE,
            Flags: flag,
        };
        self.lock = OVERLAPPED::default();
        // SAFETY: as above, for the two buffers of the question.
        // https://learn.microsoft.com/en-us/windows/win32/api/winioctl/ni-winioctl-fsctl_request_oplock
        let asked = unsafe {
            let (from, to) = ((&raw const self.asks).cast(), (&raw mut self.broken).cast());
            let (from_len, to_len) = (size_of_val(&self.asks) as u32, size_of_val(&self.broken) as u32);
            DeviceIoControl(handle, FSCTL_REQUEST_OPLOCK, Some(from), from_len, Some(to), to_len, None, Some(&mut self.lock))
        };
        // Granted, it waits. An answer at once is sent to the port all the same.
        let at_once = asked.is_ok();
        let waits = asked.is_err_and(|e| e.code() == ERROR_IO_PENDING.to_hresult());
        self.open += u32::from(waits || at_once);
        waits
    }
}

impl Waits {
    fn run(&mut self, orders: &Receiver<Order>) {
        while !self.ends || self.all.values().any(|w| w.open > 0) {
            let (mut bytes, mut key, mut which) = (0, 0, std::ptr::null_mut());
            // SAFETY: the port is open and the three are this function's.
            let ok = unsafe { GetQueuedCompletionStatus(HANDLE(self.port.as_raw_handle()), &mut bytes, &mut key, &mut which, INFINITE) }.is_ok();
            if key == ORDER {
                if which.is_null() && !ok {
                    // Nothing was taken: the port itself failed.
                    return std::mem::forget(std::mem::take(&mut self.all));
                }
                while let Ok(order) = orders.try_recv() {
                    self.take(order);
                }
            } else {
                self.heard(key as u64, which, ok, bytes as usize);
            }
        }
    }

    fn take(&mut self, order: Order) {
        match order {
            Order::Watch(key, folder, what, says) => {
                let _ = says.send(self.watch(key, folder, what));
            }
            Order::Leave(key) => self.let_go(key, false),
            Order::End => {
                self.ends = true;
                for key in self.all.keys().copied().collect::<Vec<_>>() {
                    self.let_go(key, false);
                }
            }
        }
    }

    fn watch(&mut self, key: u64, folder: File, what: For) -> bool {
        // SAFETY: both handles are open.
        let bound = unsafe { CreateIoCompletionPort(HANDLE(folder.as_raw_handle()), Some(HANDLE(self.port.as_raw_handle())), key as usize, 0) };
        if bound.is_err() || self.all.contains_key(&key) {
            return false;
        }
        let mut w = Box::new(Watch {
            folder: Some(folder),
            what,
            changes: OVERLAPPED::default(),
            lock: OVERLAPPED::default(),
            buf: vec![0; BYTES / 4],
            asks: REQUEST_OPLOCK_INPUT_BUFFER::default(),
            broken: REQUEST_OPLOCK_OUTPUT_BUFFER::default(),
            open: 0,
            told: false,
        });
        let watched = w.ask_lock(REQUEST_OPLOCK_INPUT_FLAG_REQUEST) && w.ask_changes();
        self.all.insert(key, w);
        if !watched {
            self.let_go(key, false);
        }
        watched
    }

    /// Closes it, which answers what is still asked.
    fn let_go(&mut self, key: u64, tell: bool) {
        let Some(w) = self.all.get_mut(&key) else { return };
        w.folder = None;
        let news = tell && !w.told;
        w.told = true;
        if w.open == 0 {
            self.all.remove(&key);
        }
        if news {
            (self.tell)(Event::Ended(key));
        }
    }

    fn heard(&mut self, key: u64, which: *mut OVERLAPPED, ok: bool, bytes: usize) {
        let Some(w) = self.all.get_mut(&key) else { return };
        w.open -= 1;
        if w.folder.is_none() {
            return self.let_go(key, false);
        }
        if std::ptr::eq(which, &w.lock) {
            // Something in it changed: the lock goes on. Otherwise somebody waits for the folder.
            let goes_on = ok && w.broken.NewOplockLevel == 0 && w.ask_lock(REQUEST_OPLOCK_INPUT_FLAG_ACK);
            if !goes_on {
                self.let_go(key, true);
            }
            return;
        }
        if !ok {
            return self.let_go(key, true);
        }
        // SAFETY: the same memory, which nobody writes to between two questions; any bytes are numbers.
        let all: &[u8] = unsafe { std::slice::from_raw_parts(w.buf.as_ptr().cast(), BYTES) };
        let names = if bytes == 0 { None } else { names(&all[..bytes.min(BYTES)]) };
        let goes_on = w.ask_changes();
        (self.tell)(names.map_or(Event::Lost(key), |n| Event::Names(key, n)));
        if !goes_on {
            self.let_go(key, true);
        }
    }
}

fn names(mut d: &[u8]) -> Option<Vec<(Vec<u16>, bool)>> {
    type Info = FILE_NOTIFY_INFORMATION;
    let mut out: Vec<(Vec<u16>, bool)> = Vec::new();
    loop {
        let four = |at: usize| Some(u32::from_le_bytes(*d.get(at..)?.first_chunk()?));
        let next = four(offset_of!(Info, NextEntryOffset))? as usize;
        let only_content = FILE_ACTION(four(offset_of!(Info, Action))?) == FILE_ACTION_MODIFIED;
        let at = offset_of!(Info, FileName);
        let name = d.get(at..at + four(offset_of!(Info, FileNameLength))? as usize)?;
        let name: Vec<u16> = name.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
        match out.iter_mut().find(|o| o.0 == name) {
            Some(known) => known.1 &= only_content,
            None => out.push((name, only_content)),
        }
        if next == 0 {
            return Some(out);
        }
        d = d.get(next..)?;
    }
}

#[cfg(test)]
mod tests {
    use super::super::disk::{self, tests::*};
    use super::*;
    use std::path::Path;
    use std::time::{Duration, Instant};

    const SOON: Duration = Duration::from_secs(20);

    fn watcher() -> (Watcher, Receiver<Event>) {
        let (tell, told) = channel();
        (Watcher::new(move |e| drop(tell.send(e))).unwrap(), told)
    }

    fn open(path: &Path) -> File {
        disk::open_watched(&w(path)).unwrap().0
    }

    /// Waits for this name.
    fn named(told: &Receiver<Event>, key: u64, name: &str, content: bool) {
        let end = Instant::now() + SOON;
        while let Ok(e) = told.recv_timeout(end.saturating_duration_since(Instant::now())) {
            if matches!(&e, Event::Names(k, n) if *k == key && n.iter().any(|n| String::from_utf16_lossy(&n.0) == name && n.1 == content)) {
                return;
            }
        }
        panic!("{name} was not told");
    }

    fn ended(told: &Receiver<Event>, key: u64) {
        let end = Instant::now() + SOON;
        while !matches!(told.recv_timeout(end.saturating_duration_since(Instant::now())), Ok(Event::Ended(k)) if k == key) {
            assert!(Instant::now() < end, "it did not end");
        }
    }

    #[test]
    fn changes_are_told_one_after_the_other() {
        let t = Temp::new("watch");
        std::fs::create_dir(t.at("sub")).unwrap();
        let (watcher, told) = watcher();
        assert!(watcher.watch(1, open(&t.0), For::Files { deep: false }));
        assert!(watcher.watch(2, open(&t.0), For::Files { deep: true }));
        assert!(watcher.watch(3, open(&t.0), For::Folders));
        for n in 0..5 {
            std::fs::write(t.at(&format!("{n}.png")), b"x").unwrap();
            named(&told, 1, &format!("{n}.png"), false);
        }
        std::fs::write(t.at("0.png"), b"more").unwrap();
        named(&told, 1, "0.png", true);
        std::fs::write(t.at("sub").join("a.png"), b"x").unwrap();
        named(&told, 2, r"sub\a.png", false);
        std::fs::rename(t.at("sub"), t.at("other")).unwrap();
        named(&told, 3, "other", false);
        // Left, it says nothing more.
        watcher.leave(1);
        std::fs::remove_file(t.at("1.png")).unwrap();
        named(&told, 2, "1.png", false);
    }

    /// SAFE-1502: without the lock the second of these is refused.
    #[test]
    fn a_watched_folder_and_those_over_it_can_be_moved_and_deleted() {
        let t = Temp::new("moved");
        let deep = t.at("over").join("folder");
        std::fs::create_dir_all(&deep).unwrap();
        let (watcher, told) = watcher();
        assert!(watcher.watch(1, open(&deep), For::Files { deep: false }));
        // The lock goes on after changes in the folder.
        for n in 0..3 {
            std::fs::write(deep.join(format!("{n}.png")), b"x").unwrap();
            named(&told, 1, &format!("{n}.png"), false);
        }
        std::fs::rename(t.at("over"), t.at("moved")).unwrap();
        ended(&told, 1);
        let deep = t.at("moved").join("folder");
        assert!(watcher.watch(2, open(&deep), For::Files { deep: false }));
        std::fs::rename(&deep, t.at("moved").join("renamed")).unwrap();
        ended(&told, 2);
        let deep = t.at("moved").join("renamed");
        assert!(watcher.watch(3, open(&deep), For::Files { deep: true }));
        std::fs::remove_dir_all(t.at("moved")).unwrap();
        ended(&told, 3);
        assert!(!t.at("moved").exists());
    }

    #[test]
    fn too_much_at_once_is_told_too() {
        // Two entries, the second cut short, and one whole.
        let entry = |next: u32, action: u32, name: &str| {
            let name: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
            [&next.to_le_bytes()[..], &action.to_le_bytes(), &(name.len() as u32).to_le_bytes(), &name].concat()
        };
        assert!(names(&entry(16, 1, "ab")).is_none());
        let two = [entry(16, 3, "ab"), entry(0, 1, "ab")].concat();
        assert!(names(&two).unwrap() == [("ab".encode_utf16().collect(), false)]);
        let t = Temp::new("lost");
        let (tell, told) = channel();
        let (go, goes) = channel::<()>();
        // It cannot ask again while it tells.
        let watcher = Watcher::new(move |e| {
            let _ = goes.recv();
            let _ = tell.send(e);
        })
        .unwrap();
        assert!(watcher.watch(1, open(&t.0), For::Files { deep: false }));
        std::fs::write(t.at("first.png"), b"x").unwrap();
        for n in 0..600 {
            std::fs::write(t.at(&format!("{n} with a long name, so that there is no room for all of them.png")), b"x").unwrap();
        }
        drop(go);
        let end = Instant::now() + SOON;
        while !matches!(told.recv_timeout(SOON), Ok(Event::Lost(1))) {
            assert!(Instant::now() < end);
        }
    }
}
