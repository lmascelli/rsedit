//! The pty of Windows: a ConPTY, whose functions are looked up at run time,
//! and a program started on it suspended, put in a Job Object that takes its
//! whole tree with it, and let go.
//!
//! Design: `doc/architettura-editor.typ, <term-pty>`.
use crate::host::local::{Spec, Variables};
use crate::host::process::Process;
use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString, c_void};
use std::fs::File;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::ExitStatusExt;
use std::process::ExitStatus;
use std::ptr::{null, null_mut};
use std::sync::{Arc, Mutex, OnceLock};
use windows_sys::Win32::Foundation::{HANDLE, S_OK, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows_sys::Win32::System::Console::{COORD, HPCON};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject, TerminateJobObject,
};
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows_sys::Win32::System::Pipes::CreatePipe;
use windows_sys::Win32::System::Threading::{
    CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessW,
    DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT, GetExitCodeProcess, INFINITE,
    InitializeProcThreadAttributeList, PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE, PROCESS_INFORMATION,
    ResumeThread, STARTF_USESTDHANDLES, STARTUPINFOEXW, TerminateProcess,
    UpdateProcThreadAttribute, WaitForSingleObject,
};

/// The functions of ConPTY, which `kernel32` has from Windows 10 1809 on.
struct Functions {
    create: unsafe extern "system" fn(COORD, HANDLE, HANDLE, u32, *mut HPCON) -> i32,
    resize: unsafe extern "system" fn(HPCON, COORD) -> i32,
    close: unsafe extern "system" fn(HPCON),
}

/// Returns the functions of ConPTY, looked up once: linked, they would keep
/// the editor from starting on an older Windows, where there are none.
fn functions() -> std::io::Result<&'static Functions> {
    static FUNCTIONS: OnceLock<Option<Functions>> = OnceLock::new();
    FUNCTIONS
        .get_or_init(|| {
            let kernel32 = wide(OsStr::new("kernel32.dll"));
            // SAFETY: `kernel32` is in every process, and each function, if
            // there, has the type its field gives it.
            unsafe {
                let module = GetModuleHandleW(kernel32.as_ptr());
                if module.is_null() {
                    return None;
                }
                let create = GetProcAddress(module, c"CreatePseudoConsole".as_ptr().cast())?;
                let resize = GetProcAddress(module, c"ResizePseudoConsole".as_ptr().cast())?;
                let close = GetProcAddress(module, c"ClosePseudoConsole".as_ptr().cast())?;
                Some(Functions {
                    create: std::mem::transmute(create),
                    resize: std::mem::transmute(resize),
                    close: std::mem::transmute(close),
                })
            }
        })
        .as_ref()
        .ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "this Windows has no ConPTY, which came with Windows 10 1809",
            )
        })
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Returns the error Windows keeps for the last call that failed.
fn last_error() -> std::io::Error {
    std::io::Error::last_os_error()
}

/// Returns TEXT as Windows takes it: UTF-16, ended by a NUL.
fn wide(text: &OsStr) -> Vec<u16> {
    text.encode_wide().chain([0]).collect()
}

/// A pseudoconsole, closed once: by the end of its program, or by its pty
/// closing first. Closing waits for what it has written to be read, which
/// the editor's reader does meanwhile: so it is never closed on a thread
/// the reader may be waiting for.
struct Console {
    handle: Mutex<Option<HPCON>>,
    /// The size last asked for, if one has been since it was opened: taken
    /// only with `handle`, after it.
    size: Mutex<Option<COORD>>,
    functions: &'static Functions,
}

/// When the size last asked for is told again, each wait counted from the
/// one before, starting when the program does: the ConPTY of Windows 10 and
/// Server 2022 forgets a resize that comes while the program is still
/// connecting to it, as the editor's first frame does. Told to a console of
/// that size already, it changes nothing.
const RESIZE_AGAIN: [u32; 3] = [250, 750, 2000];

impl Console {
    fn close(&self) {
        let handle = lock(&self.handle).take();
        if let Some(handle) = handle {
            // SAFETY: the handle was open, and is not used again.
            unsafe { (self.functions.close)(handle) };
        }
    }

    /// Makes it SIZE, and remembers it to tell again.
    fn resize(&self, size: COORD) -> std::io::Result<()> {
        let handle = lock(&self.handle);
        let Some(handle) = *handle else {
            return Ok(());
        };
        *lock(&self.size) = Some(size);
        // SAFETY: the handle is open while its lock is held.
        let resized = unsafe { (self.functions.resize)(handle, size) };
        if resized != S_OK {
            return Err(std::io::Error::from_raw_os_error(resized));
        }
        Ok(())
    }

    /// Tells again the size last asked for, if one has been.
    fn resize_again(&self) {
        let handle = lock(&self.handle);
        let size = *lock(&self.size);
        if let (Some(handle), Some(size)) = (*handle, size) {
            // SAFETY: the handle is open while its lock is held. A failure
            // was said when the size was first asked for.
            unsafe { (self.functions.resize)(handle, size) };
        }
    }
}

/// The editor's side of a ConPTY: the pipe it writes the input to, the pipe
/// it reads the output from.
pub(super) struct Pty {
    console: Arc<Console>,
    input: File,
    output: File,
    started: bool,
}

/// Returns the reading and the writing end of a new pipe, which no process
/// inherits.
fn pipe() -> std::io::Result<(File, File)> {
    let mut reading = null_mut();
    let mut writing = null_mut();
    // SAFETY: both ends are new, and each file the only owner of its own.
    unsafe {
        if CreatePipe(&mut reading, &mut writing, null(), 0) == 0 {
            return Err(last_error());
        }
        Ok((File::from_raw_handle(reading), File::from_raw_handle(writing)))
    }
}

/// Returns the size of COLUMNS by ROWS cells.
fn size(columns: u16, rows: u16) -> COORD {
    COORD {
        X: columns.min(i16::MAX as u16) as i16,
        Y: rows.min(i16::MAX as u16) as i16,
    }
}

impl Pty {
    pub(super) fn open(columns: u16, rows: u16) -> std::io::Result<Pty> {
        let functions = functions()?;
        let (program_input, input) = pipe()?;
        let (output, program_output) = pipe()?;
        let mut handle: HPCON = 0;
        // SAFETY: the pipes are open, and HANDLE is written by the call.
        let created = unsafe {
            (functions.create)(
                size(columns, rows),
                program_input.as_raw_handle(),
                program_output.as_raw_handle(),
                0,
                &mut handle,
            )
        };
        if created != S_OK {
            return Err(std::io::Error::from_raw_os_error(created));
        }
        // The pseudoconsole has its own copies of the program's ends: once
        // the editor has closed its own, the end of the pseudoconsole is the
        // end of the output.
        drop((program_input, program_output));
        Ok(Pty {
            console: Arc::new(Console {
                handle: Mutex::new(Some(handle)),
                size: Mutex::new(None),
                functions,
            }),
            input,
            output,
            started: false,
        })
    }

    pub(super) fn spawn(&mut self, spec: &Spec) -> std::io::Result<Process> {
        let handle = (*lock(&self.console.handle)).filter(|_| !self.started);
        let handle = handle.ok_or_else(super::taken)?;
        self.started = true;
        let job = start(spec, handle)?;
        // ConPTY outlives its program: the end of the output comes when the
        // pseudoconsole is closed, which this thread does once the program
        // has ended. Before, it tells the size again: see `RESIZE_AGAIN`.
        let process = job.process.try_clone()?;
        let console = Arc::clone(&self.console);
        std::thread::Builder::new()
            .name("pty end".into())
            .spawn(move || {
                // SAFETY: the handle is open until the thread lets it go.
                let wait = |milliseconds| unsafe {
                    WaitForSingleObject(process.as_raw_handle(), milliseconds)
                };
                for milliseconds in RESIZE_AGAIN {
                    if wait(milliseconds) != WAIT_TIMEOUT {
                        break;
                    }
                    console.resize_again();
                }
                wait(INFINITE);
                console.close();
            })?;
        Ok(Process::Job(Arc::new(Mutex::new(Some(job)))))
    }

    pub(super) fn output(&self) -> std::io::Result<File> {
        self.output.try_clone()
    }

    pub(super) fn input(&self) -> std::io::Result<File> {
        self.input.try_clone()
    }

    pub(super) fn resize(&self, columns: u16, rows: u16) -> std::io::Result<()> {
        self.console.resize(size(columns, rows))
    }
}

impl Drop for Pty {
    fn drop(&mut self) {
        // On a thread of its own: see `Console`. Without one, the
        // pseudoconsole stays open rather than risk waiting for ever.
        let console = Arc::clone(&self.console);
        let _ = std::thread::Builder::new()
            .name("pty close".into())
            .spawn(move || console.close());
    }
}

/// A program on a pty of Windows, which is not a `Child` of the standard
/// library: its process, and the Job Object it is in with all it starts.
/// Closing the job, once the program has been waited for or when the editor
/// ends, ends whatever is left of its tree.
pub(crate) struct Job {
    process: OwnedHandle,
    job: OwnedHandle,
}

impl Job {
    /// Ends the program and its whole tree at once, with the code 1.
    pub(crate) fn kill(&mut self) -> std::io::Result<()> {
        // SAFETY: the job is open.
        if unsafe { TerminateJobObject(self.job.as_raw_handle(), 1) } == 0 {
            return Err(last_error());
        }
        Ok(())
    }

    /// Returns how the program ended, or `None` while it runs.
    pub(crate) fn try_wait(&mut self) -> std::io::Result<Option<ExitStatus>> {
        let process = self.process.as_raw_handle();
        // SAFETY: the process is open, and CODE is written by the call.
        match unsafe { WaitForSingleObject(process, 0) } {
            WAIT_OBJECT_0 => {
                let mut code = 0;
                if unsafe { GetExitCodeProcess(process, &mut code) } == 0 {
                    return Err(last_error());
                }
                Ok(Some(ExitStatus::from_raw(code)))
            }
            WAIT_TIMEOUT => Ok(None),
            _ => Err(last_error()),
        }
    }
}

/// Returns a new Job Object that ends all its processes when it is closed.
fn new_job() -> std::io::Result<OwnedHandle> {
    // SAFETY: the job is new, and the handle its only owner; LIMITS is plain
    // data, which lives through the call.
    unsafe {
        let job = CreateJobObjectW(null(), null());
        if job.is_null() {
            return Err(last_error());
        }
        let job = OwnedHandle::from_raw_handle(job);
        let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let set = SetInformationJobObject(
            job.as_raw_handle(),
            JobObjectExtendedLimitInformation,
            (&raw const limits).cast(),
            size_of_val(&limits) as u32,
        );
        if set == 0 {
            return Err(last_error());
        }
        Ok(job)
    }
}

/// The attributes of a process to create, deleted with this.
struct Attributes(Vec<usize>);

impl Attributes {
    /// Returns a list that gives the process the pseudoconsole CONSOLE.
    fn of(console: HPCON) -> std::io::Result<Attributes> {
        let mut bytes = 0;
        // SAFETY: the first call only says how big the list is; the second
        // makes it in memory that big, aligned for its pointers; the
        // attribute is the handle itself, as ConPTY takes it.
        unsafe {
            InitializeProcThreadAttributeList(null_mut(), 1, 0, &mut bytes);
            let mut list = Attributes(vec![0; bytes.div_ceil(size_of::<usize>())]);
            if InitializeProcThreadAttributeList(list.pointer(), 1, 0, &mut bytes) == 0 {
                list.0.clear();
                return Err(last_error());
            }
            let updated = UpdateProcThreadAttribute(
                list.pointer(),
                0,
                PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize,
                console as *const c_void,
                size_of::<HPCON>(),
                null_mut(),
                null(),
            );
            if updated == 0 {
                return Err(last_error());
            }
            Ok(list)
        }
    }

    fn pointer(&mut self) -> *mut c_void {
        self.0.as_mut_ptr().cast()
    }
}

impl Drop for Attributes {
    fn drop(&mut self) {
        if !self.0.is_empty() {
            // SAFETY: the list was made, and is not used again.
            unsafe { DeleteProcThreadAttributeList(self.pointer()) };
        }
    }
}

/// Starts SPEC on the pseudoconsole CONSOLE, in a job of its own.
fn start(spec: &Spec, console: HPCON) -> std::io::Result<Job> {
    let mut line = command_line(spec);
    let environment = environment(&spec.variables);
    let directory = wide(OsStr::new(&spec.directory));
    let job = new_job()?;
    let mut attributes = Attributes::of(console)?;
    // SAFETY: plain data; then every pointer lives through the call.
    let mut startup: STARTUPINFOEXW = unsafe { std::mem::zeroed() };
    startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
    // No standard handles, and none inherited: the program's are the
    // pseudoconsole's, never the editor's.
    startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    startup.lpAttributeList = attributes.pointer();
    let mut created: PROCESS_INFORMATION = unsafe { std::mem::zeroed() };
    let ok = unsafe {
        CreateProcessW(
            null(),
            line.as_mut_ptr(),
            null(),
            null(),
            0,
            EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT | CREATE_SUSPENDED,
            environment.as_ptr().cast(),
            directory.as_ptr(),
            &startup.StartupInfo,
            &mut created,
        )
    };
    if ok == 0 {
        return Err(last_error());
    }
    // SAFETY: both handles are new, and each the only owner of its own.
    let (process, thread) = unsafe {
        (
            OwnedHandle::from_raw_handle(created.hProcess),
            OwnedHandle::from_raw_handle(created.hThread),
        )
    };
    // In the job before it runs, so that nothing it starts is outside.
    if unsafe { AssignProcessToJobObject(job.as_raw_handle(), process.as_raw_handle()) } == 0 {
        let why = last_error();
        unsafe { TerminateProcess(process.as_raw_handle(), 1) };
        return Err(why);
    }
    let job = Job { process, job };
    if unsafe { ResumeThread(thread.as_raw_handle()) } == u32::MAX {
        // Dropping the job ends it.
        return Err(last_error());
    }
    Ok(job)
}

/// Returns the command line of SPEC, which `CommandLineToArgvW` reads back
/// into its program and its arguments, ended by a NUL.
fn command_line(spec: &Spec) -> Vec<u16> {
    let mut line = String::new();
    // The first word has rules of its own: quotes, but no escapes.
    if spec.program.contains([' ', '\t']) {
        line.push('"');
        line.push_str(&spec.program);
        line.push('"');
    } else {
        line.push_str(&spec.program);
    }
    for argument in &spec.arguments {
        line.push(' ');
        quote(argument, &mut line);
    }
    wide(OsStr::new(&line))
}

/// Adds ARGUMENT to LINE as one word: between quotes if it has spaces or
/// quotes, with each quote escaped, and the backslashes before a quote, or
/// before the closing one, doubled.
fn quote(argument: &str, line: &mut String) {
    if !argument.is_empty() && !argument.contains([' ', '\t', '\n', '\u{b}', '"']) {
        line.push_str(argument);
        return;
    }
    line.push('"');
    let mut backslashes = 0;
    for c in argument.chars() {
        match c {
            '\\' => backslashes += 1,
            '"' => {
                line.extend(std::iter::repeat_n('\\', 2 * backslashes + 1));
                line.push('"');
                backslashes = 0;
            }
            _ => {
                line.extend(std::iter::repeat_n('\\', backslashes));
                line.push(c);
                backslashes = 0;
            }
        }
    }
    line.extend(std::iter::repeat_n('\\', 2 * backslashes));
    line.push('"');
}

/// Returns the environment of the editor with VARIABLES over it, as the
/// block `CreateProcessW` takes: `name=value`, each ended by a NUL, and a NUL
/// after the last. Windows takes a name in any case as the same, and wants
/// the block in their order.
fn environment(variables: &Variables) -> Vec<u16> {
    let key = |name: &OsStr| name.to_string_lossy().to_uppercase();
    let mut all: BTreeMap<String, (OsString, OsString)> = std::env::vars_os()
        .map(|(name, value)| (key(&name), (name, value)))
        .collect();
    for (name, value) in variables {
        match value {
            Some(value) => all.insert(key(name.as_ref()), (name.into(), value.into())),
            None => all.remove(&key(name.as_ref())),
        };
    }
    let mut block = Vec::new();
    for (name, value) in all.values() {
        block.extend(name.encode_wide());
        block.push(u16::from(b'='));
        block.extend(value.encode_wide());
        block.push(0);
    }
    if block.is_empty() {
        block.push(0);
    }
    block.push(0);
    block
}

/// Whether WHY is the end of the pseudoconsole: its pipe broken.
pub(super) fn is_hangup(why: &std::io::Error) -> bool {
    why.kind() == std::io::ErrorKind::BrokenPipe
}
