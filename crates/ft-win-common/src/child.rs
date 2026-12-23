//! Starting a program that talks over its standard input and output, and holding it: two anonymous pipes, only those
//! two handles inherited, and a job that ends it with this program. The screenshot helper is started this way.

use std::fs::File;
use std::io::{self, Write};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use std::sync::mpsc::{sync_channel, SyncSender, TrySendError};

use windows::Win32::Foundation::HANDLE;

/// The pair returned by CreateProcessW. Never reopen a PID or look up the
/// program by name. Keep the handle until the exit has been observed.
pub struct Process {
    handle: OwnedHandle,
    id: u32,
}

impl Process {
    pub fn new(handle: OwnedHandle, id: u32) -> Self {
        Self { handle, id }
    }

    pub fn id(&self) -> u32 {
        self.id
    }

    pub fn exited(&self) -> bool {
        use windows::Win32::{Foundation::WAIT_OBJECT_0, System::Threading::WaitForSingleObject};
        // SAFETY: the process handle is owned throughout this zero-time wait.
        unsafe { WaitForSingleObject(HANDLE(self.handle.as_raw_handle()), 0) == WAIT_OBJECT_0 }
    }

    /// Asks Windows to end it. It has ended once [`Process::exited`] says so.
    pub fn kill(&self) -> io::Result<()> {
        use windows::Win32::System::Threading::TerminateProcess;
        // SAFETY: exclusively the process we created, whose handle is owned.
        // https://learn.microsoft.com/en-us/windows/win32/api/processthreadsapi/nf-processthreadsapi-terminateprocess
        unsafe { TerminateProcess(HANDLE(self.handle.as_raw_handle()), 1)? };
        Ok(())
    }
}

/// A program just started, with this side's ends of its two pipes.
pub struct Started {
    pub process: Process,
    /// What it writes to its standard output.
    pub incoming: File,
    /// What it reads from its standard input.
    pub outgoing: Writer,
}

/// Starts `path`, an absolute path that is also passed as lpApplicationName: no
/// shell, PATH lookup or working-directory search. `line` is its whole command
/// line, NUL terminated. It is in `job` from its first instruction. `writer`
/// names the thread that writes to it.
pub fn start(
    path: &Path,
    mut line: Vec<u16>,
    job: Option<&OwnedHandle>,
    writer: &str,
) -> io::Result<Started> {
    use windows::{
        core::{HSTRING, PWSTR},
        Win32::System::Threading::{
            CreateProcessW, EXTENDED_STARTUPINFO_PRESENT, PROCESS_INFORMATION,
        },
    };
    // Windows stops reading either text at its first NUL: a path with one inside
    // names another program, and a line with one loses the rest of its arguments.
    let ends_first = line.iter().position(|&c| c == 0) == line.len().checked_sub(1);
    if !path.is_absolute()
        || path.as_os_str().encode_wide().any(|c| c == 0)
        || line.is_empty()
        || !ends_first
    {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let (input, outgoing) = pipe()?;
    let (incoming, output) = pipe()?;
    // Before the program: nothing below can fail once it runs, so none is left
    // running with nobody holding it.
    let outgoing = Writer::start(outgoing, writer)?;
    let process = with_startup(input, output, job, |startup| {
        let mut info = PROCESS_INFORMATION::default();
        // SAFETY: the application is an absolute path, line is mutable and NUL
        // terminated. with_startup owns the attributes and both child ends.
        // Both returned handles are immediately owned here.
        // https://learn.microsoft.com/en-us/windows/win32/api/processthreadsapi/nf-processthreadsapi-createprocessw
        unsafe {
            CreateProcessW(
                &HSTRING::from(path.as_os_str()),
                Some(PWSTR(line.as_mut_ptr())),
                None,
                None,
                true,
                EXTENDED_STARTUPINFO_PRESENT,
                None,
                None,
                &startup.StartupInfo,
                &mut info,
            )?;
            let _thread = OwnedHandle::from_raw_handle(info.hThread.0);
            Ok(Process::new(
                OwnedHandle::from_raw_handle(info.hProcess.0),
                info.dwProcessId,
            ))
        }
    })?;
    Ok(Started {
        process,
        incoming,
        outgoing,
    })
}

/// Synchronous handles suitable for std::fs::File, the read end first. Neither
/// end inherits until [`start`] marks the two it gives the child.
pub fn pipe() -> io::Result<(File, File)> {
    use windows::Win32::System::Pipes::CreatePipe;
    let (mut read, mut write) = (HANDLE::default(), HANDLE::default());
    // SAFETY: on success each of the two returned handles has one owner.
    // https://learn.microsoft.com/en-us/windows/win32/api/namedpipeapi/nf-namedpipeapi-createpipe
    unsafe {
        CreatePipe(&mut read, &mut write, None, 0)?;
        Ok((
            File::from_raw_handle(read.0),
            File::from_raw_handle(write.0),
        ))
    }
}

/// Anonymous pipe writes can block indefinitely when the peer stops reading.
/// A thread writes, so its owner's timers, incoming messages and stop are
/// independent of that backpressure. Each process has its own writer and
/// bounded queue, never reused on restart.
pub struct Writer(SyncSender<Vec<u8>>);

impl Writer {
    pub fn start(mut pipe: File, name: &str) -> io::Result<Self> {
        let (tx, rx) = sync_channel::<Vec<u8>>(8);
        std::thread::Builder::new()
            .name(name.into())
            .spawn(move || {
                for bytes in rx {
                    if pipe.write_all(&bytes).is_err() {
                        break;
                    }
                }
            })?;
        Ok(Self(tx))
    }

    /// Never waits: `WouldBlock` when the queue is full, `BrokenPipe` once the
    /// child no longer reads.
    pub fn enqueue(&self, bytes: Vec<u8>) -> io::Result<()> {
        self.0.try_send(bytes).map_err(|e| match e {
            TrySendError::Disconnected(_) => io::ErrorKind::BrokenPipe.into(),
            TrySendError::Full(_) => io::ErrorKind::WouldBlock.into(),
        })
    }
}

/// Keep the attribute storage, handle arrays and both inheritable ends alive
/// only through CreateProcessW. The job is assigned, never inherited.
/// https://learn.microsoft.com/windows/win32/api/processthreadsapi/nf-processthreadsapi-updateprocthreadattribute
fn with_startup<T>(
    input: File,
    output: File,
    job: Option<&OwnedHandle>,
    create: impl FnOnce(&windows::Win32::System::Threading::STARTUPINFOEXW) -> io::Result<T>,
) -> io::Result<T> {
    use windows::Win32::{
        Foundation::{SetHandleInformation, HANDLE_FLAG_INHERIT},
        System::Threading::{
            DeleteProcThreadAttributeList, InitializeProcThreadAttributeList,
            UpdateProcThreadAttribute, LPPROC_THREAD_ATTRIBUTE_LIST,
            PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROC_THREAD_ATTRIBUTE_JOB_LIST,
            STARTF_USESTDHANDLES, STARTUPINFOEXW, STARTUPINFOW,
        },
    };

    struct Attributes(LPPROC_THREAD_ATTRIBUTE_LIST);
    impl Drop for Attributes {
        fn drop(&mut self) {
            // SAFETY: constructed only after successful initialization.
            unsafe { DeleteProcThreadAttributeList(self.0) }
        }
    }
    let handles = [
        HANDLE(input.as_raw_handle()),
        HANDLE(output.as_raw_handle()),
    ];
    let jobs = job.map(|h| [HANDLE(h.as_raw_handle())]);
    let count = 1 + u32::from(jobs.is_some());
    let mut size = 0;
    // SAFETY: the first call just queries the required byte count.
    unsafe {
        let _ = InitializeProcThreadAttributeList(None, count, None, &mut size);
    }
    if size == 0 {
        return Err(io::Error::last_os_error());
    }
    let mut storage = vec![0usize; size.div_ceil(size_of::<usize>())];
    let list = LPPROC_THREAD_ATTRIBUTE_LIST(storage.as_mut_ptr().cast());
    // SAFETY: aligned storage of at least size bytes. The guard is dropped
    // before the backing allocation and before either array of handles.
    unsafe { InitializeProcThreadAttributeList(Some(list), count, None, &mut size)? };
    let _guard = Attributes(list);
    let add = |key: u32, values: &[HANDLE]| {
        // SAFETY: both callers pass arrays living through deletion of the list.
        unsafe {
            UpdateProcThreadAttribute(
                list,
                0,
                key as usize,
                Some(values.as_ptr().cast()),
                size_of_val(values),
                None,
                None,
            )
        }
    };
    add(PROC_THREAD_ATTRIBUTE_HANDLE_LIST, &handles)?;
    if let Some(jobs) = &jobs {
        add(PROC_THREAD_ATTRIBUTE_JOB_LIST, jobs)?;
    }
    for handle in handles {
        // SAFETY: only the two child ends, owned here until create returns.
        unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT.0, HANDLE_FLAG_INHERIT)? };
    }
    create(&STARTUPINFOEXW {
        StartupInfo: STARTUPINFOW {
            cb: size_of::<STARTUPINFOEXW>() as u32,
            dwFlags: STARTF_USESTDHANDLES,
            hStdInput: handles[0],
            hStdOutput: handles[1],
            hStdError: HANDLE::default(),
            ..Default::default()
        },
        lpAttributeList: list,
    })
}

/// A job that ends every process in it when its last handle closes: with this
/// program, however it ends.
pub fn job() -> io::Result<OwnedHandle> {
    use windows::Win32::System::JobObjects::{
        CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };
    // https://learn.microsoft.com/en-us/windows/win32/api/winnt/ns-winnt-jobobject_basic_limit_information
    // SAFETY: no name or inheritable security attributes. Transfer the one
    // handle to RAII before setting the limit, including on the failure path.
    unsafe {
        let handle = CreateJobObjectW(None, None)?;
        let owned = OwnedHandle::from_raw_handle(handle.0);
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        SetInformationJobObject(
            handle,
            JobObjectExtendedLimitInformation,
            std::ptr::from_ref(&info).cast(),
            size_of_val(&info) as u32,
        )?;
        Ok(owned)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;
    use std::time::{Duration, Instant};

    /// A program every Windows has, given a command that echoes one line.
    fn cmd(rest: &str) -> (std::path::PathBuf, Vec<u16>) {
        let path = Path::new(&std::env::var_os("SystemRoot").unwrap()).join(r"System32\cmd.exe");
        let line = format!("\"{}\" {rest}\0", path.display());
        (path, line.encode_utf16().collect())
    }

    fn wait(process: &Process) {
        let until = Instant::now() + Duration::from_secs(10);
        while !process.exited() {
            assert!(Instant::now() < until, "the process did not end");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn a_started_program_reads_and_writes_the_two_pipes() {
        // Expanded after the line is read, whatever x is in this environment.
        let (path, line) = cmd("/d /q /v:on /c set /p x=& echo got !x!");
        let mut started = start(&path, line, None, "test-writer").unwrap();
        started.outgoing.enqueue(b"hello\r\n".to_vec()).unwrap();
        let mut said = String::new();
        // Ends only because the parent kept no copy of the child's end.
        started.incoming.read_to_string(&mut said).unwrap();
        assert!(said.contains("got hello"), "{said:?}");
        wait(&started.process);
    }

    #[test]
    fn closing_the_job_or_killing_ends_a_program_that_waits() {
        let owned = job().unwrap();
        // Waits for input that never comes.
        let (path, line) = cmd("/d /q /c set /p x=");
        let held = start(&path, line.clone(), Some(&owned), "test-writer").unwrap();
        let killed = start(&path, line, None, "test-writer").unwrap();
        assert!(!held.process.exited() && !killed.process.exited());
        assert_ne!(held.process.id(), killed.process.id());
        killed.process.kill().unwrap();
        wait(&killed.process);
        assert!(!held.process.exited());
        drop(owned);
        wait(&held.process);
    }

    #[test]
    fn a_relative_path_or_a_text_windows_would_cut_short_starts_nothing() {
        let (path, line) = cmd("/c exit");
        let mut cut = path.clone().into_os_string();
        cut.push("\0.txt");
        let twice = [&line[..], &line[..]].concat();
        for (path, line) in [
            (Path::new("cmd.exe"), line.clone()),
            (Path::new(&cut), line.clone()),
            (path.as_path(), line[..line.len() - 1].to_vec()),
            (path.as_path(), twice),
            (path.as_path(), Vec::new()),
        ] {
            let error = start(path, line, None, "test-writer").err().unwrap();
            assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
        }
        let missing = Path::new(r"C:\no such folder\none.exe");
        assert!(start(missing, line, None, "test-writer").is_err());
    }

    #[test]
    fn a_blocked_writer_does_not_hold_its_owner() {
        let (_reader, writer) = pipe().unwrap();
        let writer = Writer::start(writer, "test-writer").unwrap();
        let error = (0..32)
            .find_map(|_| writer.enqueue(vec![0; 65536]).err())
            .unwrap();
        assert_eq!(error.kind(), io::ErrorKind::WouldBlock);
    }

    #[test]
    fn job_is_non_inheritable_and_kills_on_last_close() {
        use windows::Win32::{
            Foundation::{GetHandleInformation, HANDLE_FLAG_INHERIT},
            System::JobObjects::{
                JobObjectExtendedLimitInformation, QueryInformationJobObject,
                JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            },
        };
        let job = job().unwrap();
        let handle = HANDLE(job.as_raw_handle());
        let mut flags = 0;
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        // SAFETY: query the job created by this test, into matching storage.
        unsafe {
            GetHandleInformation(handle, &mut flags).unwrap();
            QueryInformationJobObject(
                Some(handle),
                JobObjectExtendedLimitInformation,
                std::ptr::from_mut(&mut info).cast(),
                size_of_val(&info) as u32,
                None,
            )
            .unwrap();
        }
        assert_eq!(flags & HANDLE_FLAG_INHERIT.0, 0);
        assert!(info
            .BasicLimitInformation
            .LimitFlags
            .contains(JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE));
        let (input, _writer) = pipe().unwrap();
        let (_reader, output) = pipe().unwrap();
        with_startup(input, output, Some(&job), |_| Ok(())).unwrap();
    }

    #[test]
    fn startup_only_marks_child_pipe_ends_inheritable() {
        use std::os::windows::io::AsRawHandle;
        use windows::Win32::{
            Foundation::{GetHandleInformation, HANDLE, HANDLE_FLAG_INHERIT},
            System::Threading::{STARTF_USESTDHANDLES, STARTUPINFOEXW},
        };
        let (input, writer) = pipe().unwrap();
        let (reader, output) = pipe().unwrap();
        let expected = [
            HANDLE(input.as_raw_handle()),
            HANDLE(output.as_raw_handle()),
        ];
        let parent = [
            HANDLE(reader.as_raw_handle()),
            HANDLE(writer.as_raw_handle()),
        ];
        with_startup(input, output, None, |startup| {
            let info = &startup.StartupInfo;
            assert_eq!(info.cb as usize, size_of::<STARTUPINFOEXW>());
            assert_eq!(info.dwFlags, STARTF_USESTDHANDLES);
            assert_eq!([info.hStdInput, info.hStdOutput], expected);
            assert!(info.hStdError.0.is_null());
            assert!(!startup.lpAttributeList.is_invalid());
            for h in expected.into_iter().chain(parent) {
                let mut flags = 0;
                // SAFETY: all four pipe ends are still open.
                unsafe { GetHandleInformation(h, &mut flags)? };
                assert_eq!(flags & HANDLE_FLAG_INHERIT.0 != 0, expected.contains(&h));
            }
            Ok(())
        })
        .unwrap();
    }
}
