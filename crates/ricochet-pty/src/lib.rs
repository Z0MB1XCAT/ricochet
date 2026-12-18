//! Hosts a shell inside a Windows pseudoconsole (ConPTY).
//!
//! Uses the pinned `conpty.dll` + `OpenConsole.exe` pair when both files sit in
//! the given directory, and the copy built into Windows otherwise.

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString, c_void};
use std::fs::File;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, IntoRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::Arc;
use std::time::Duration;

use windows_sys::Win32::Foundation::{HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows_sys::Win32::System::Console::{COORD, SetConsoleCtrlHandler};
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
use windows_sys::Win32::System::Pipes::CreatePipe;
use windows_sys::Win32::System::Threading::{
    CREATE_UNICODE_ENVIRONMENT, CreateProcessW, DeleteProcThreadAttributeList,
    EXTENDED_STARTUPINFO_PRESENT, GetExitCodeProcess, GetProcessId, INFINITE,
    InitializeProcThreadAttributeList, PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE, PROCESS_INFORMATION,
    STARTF_USESTDHANDLES, STARTUPINFOEXW, TerminateProcess, UpdateProcThreadAttribute,
    WaitForSingleObject,
};

type Hpcon = *mut c_void;
type CreateFn = unsafe extern "system" fn(COORD, HANDLE, HANDLE, u32, *mut Hpcon) -> i32;
type ResizeFn = unsafe extern "system" fn(Hpcon, COORD) -> i32;
type ReleaseFn = unsafe extern "system" fn(Hpcon) -> i32;
type PackFn = unsafe extern "system" fn(HANDLE, HANDLE, HANDLE, *mut Hpcon) -> i32;
type CloseFn = unsafe extern "system" fn(Hpcon);

/// The set of pseudoconsole functions in use.
pub struct Backend {
    create: CreateFn,
    resize: ResizeFn,
    release: Option<ReleaseFn>,
    /// Only in the bundled copy.
    pack: Option<PackFn>,
    close: CloseFn,
    bundled: bool,
}

impl Backend {
    /// Loads the bundled pair from `dir` if both halves are there, else Windows' own copy.
    ///
    /// Both files are required: `conpty.dll` silently uses the inbox host when
    /// `OpenConsole.exe` is missing, which would mix mismatched versions.
    pub fn load(dir: Option<&Path>) -> io::Result<Arc<Self>> {
        if let Some(dir) = dir {
            let dll = dir.join("conpty.dll");
            if dir.is_absolute() && dll.is_file() && dir.join("OpenConsole.exe").is_file() {
                let path = wide(dll.as_os_str());
                // SAFETY: `path` is a NUL-terminated absolute path.
                let module = unsafe { LoadLibraryW(path.as_ptr()) };
                if !module.is_null() {
                    // SAFETY: the module is loaded and is never freed.
                    if let Some(backend) = unsafe { Self::from_module(module, "Conpty", true) } {
                        return Ok(Arc::new(backend));
                    }
                }
            }
        }
        let name = wide(OsStr::new("kernel32.dll"));
        // SAFETY: kernel32 is always loaded and is never freed.
        unsafe { Self::from_module(GetModuleHandleW(name.as_ptr()), "", false) }
            .map(Arc::new)
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::Unsupported,
                    "this version of Windows has no pseudoconsole support",
                )
            })
    }

    /// Whether the bundled ConPTY is in use.
    pub fn is_bundled(&self) -> bool {
        self.bundled
    }

    /// # Safety
    /// `module` must be a loaded module that stays loaded for the life of the process.
    unsafe fn from_module(module: *mut c_void, prefix: &str, bundled: bool) -> Option<Self> {
        let find = |name: &str| {
            let name = format!("{prefix}{name}\0");
            // SAFETY: `name` is NUL-terminated and `module` is loaded.
            unsafe { GetProcAddress(module, name.as_ptr()) }
        };
        #[allow(clippy::missing_transmute_annotations, reason = "the target types are named")]
        // SAFETY: these are the documented signatures of the exports.
        unsafe {
            Some(Self {
                create: std::mem::transmute::<_, CreateFn>(find("CreatePseudoConsole")?),
                resize: std::mem::transmute::<_, ResizeFn>(find("ResizePseudoConsole")?),
                close: std::mem::transmute::<_, CloseFn>(find("ClosePseudoConsole")?),
                release: find("ReleasePseudoConsole")
                    .map(|f| std::mem::transmute::<_, ReleaseFn>(f)),
                pack: find("PackPseudoConsole").map(|f| std::mem::transmute::<_, PackFn>(f)),
                bundled,
            })
        }
    }
}

/// What to run and how.
#[derive(Debug, Clone)]
pub struct Command {
    /// Full command line, already quoted.
    pub command_line: OsString,
    pub cwd: Option<PathBuf>,
    /// Variables added to, or replacing, the inherited environment.
    pub env: Vec<(OsString, OsString)>,
    pub cols: u16,
    pub rows: u16,
}

/// A console program that is already running, handed over by Windows.
pub struct Running {
    pub input: File,
    pub output: File,
    pub signal: OwnedHandle,
    pub reference: OwnedHandle,
    /// The console host.
    pub server: OwnedHandle,
    /// The program.
    pub client: OwnedHandle,
}

/// A running shell. Dropping it closes the console and ends the programs in it.
///
/// Windows programs started from the shell (an editor, a browser) are not
/// attached to the console and keep running, as in other terminals.
pub struct Pty {
    backend: Arc<Backend>,
    console: Hpcon,
    input: Option<File>,
    output: Option<File>,
    process: OwnedHandle,
    pid: u32,
}

// SAFETY: the pseudoconsole handle may be used from any thread; it is only
// mutated through `&mut self` or on drop.
unsafe impl Send for Pty {}

impl Pty {
    pub fn spawn(backend: &Arc<Backend>, command: &Command) -> io::Result<Self> {
        // A program started with Ctrl+C ignored passes that on to its children,
        // where it would leave Ctrl+C dead in every shell. Harmless if it fails.
        // SAFETY: a null handler changes only that setting.
        unsafe { SetConsoleCtrlHandler(None, 0) };
        let (host_in, input) = pipe(0)?;
        let (output, host_out) = pipe(128 * 1024)?;
        let mut console: Hpcon = null_mut();
        // SAFETY: both handles are valid, and `console` is a valid out pointer.
        hresult(unsafe {
            (backend.create)(
                size(command.cols, command.rows),
                host_in.as_raw_handle(),
                host_out.as_raw_handle(),
                0,
                &mut console,
            )
        })?;
        // The host has its own copies. Ours must close or end-of-output never arrives.
        drop((host_in, host_out));

        match start_process(console, command) {
            Ok((process, pid)) => {
                if let Some(release) = backend.release {
                    // Lets the output end by itself once the last program exits.
                    // Failure only loses that nicety.
                    // SAFETY: `console` is live.
                    unsafe { release(console) };
                }
                Ok(Self {
                    backend: backend.clone(),
                    console,
                    input: Some(File::from(input)),
                    output: Some(File::from(output)),
                    process,
                    pid,
                })
            }
            Err(error) => {
                // Close our reading end first, or closing the console can block.
                drop(output);
                // SAFETY: `console` is live and is not used again.
                unsafe { (backend.close)(console) };
                Err(error)
            }
        }
    }

    /// Takes over a console that Windows handed to this terminal.
    pub fn attach(backend: &Arc<Backend>, running: Running) -> io::Result<Self> {
        let pack = backend.pack.ok_or(io::ErrorKind::Unsupported)?;
        let mut console: Hpcon = null_mut();
        // SAFETY: all three handles are live, and `console` is a valid out pointer.
        hresult(unsafe {
            pack(
                running.server.as_raw_handle(),
                running.reference.as_raw_handle(),
                running.signal.as_raw_handle(),
                &mut console,
            )
        })?;
        // The console owns them now and closes them itself.
        let _ = running.server.into_raw_handle();
        let _ = running.reference.into_raw_handle();
        let _ = running.signal.into_raw_handle();
        if let Some(release) = backend.release {
            // SAFETY: `console` is live.
            unsafe { release(console) };
        }
        // SAFETY: `client` is a live process handle. Failure gives 0.
        let pid = unsafe { GetProcessId(running.client.as_raw_handle()) };
        Ok(Self {
            backend: backend.clone(),
            console,
            input: Some(running.input),
            output: Some(running.output),
            process: running.client,
            pid,
        })
    }

    /// Takes the output stream. It must be read on its own thread until it
    /// ends, or dropped: an unread stream can block the console from closing.
    pub fn take_output(&mut self) -> Option<File> {
        self.output.take()
    }

    /// Another handle for writing keyboard input.
    pub fn input(&self) -> io::Result<File> {
        self.input.as_ref().expect("input is open until drop").try_clone()
    }

    pub fn resize(&self, cols: u16, rows: u16) -> io::Result<()> {
        // SAFETY: `console` is live.
        hresult(unsafe { (self.backend.resize)(self.console, size(cols, rows)) })
    }

    /// Whether the output ends once the last program exits.
    pub fn output_ends(&self) -> bool {
        self.backend.release.is_some()
    }

    pub fn pid(&self) -> u32 {
        self.pid
    }

    /// Waits for the shell to exit. `Ok(None)` means it is still running.
    pub fn wait(&self, timeout: Option<Duration>) -> io::Result<Option<u32>> {
        let ms = timeout.map_or(INFINITE, |t| t.as_millis().min(u128::from(INFINITE - 1)) as u32);
        let handle = self.process.as_raw_handle();
        // SAFETY: `process` is a valid process handle.
        match unsafe { WaitForSingleObject(handle, ms) } {
            WAIT_OBJECT_0 => {
                let mut code = 0;
                // SAFETY: as above, and `code` is a valid out pointer.
                win32(unsafe { GetExitCodeProcess(handle, &mut code) })?;
                Ok(Some(code))
            }
            WAIT_TIMEOUT => Ok(None),
            _ => Err(io::Error::last_os_error()),
        }
    }

    /// Ends the shell immediately.
    pub fn kill(&self) -> io::Result<()> {
        // SAFETY: `process` is a valid process handle.
        win32(unsafe { TerminateProcess(self.process.as_raw_handle(), 1) })
    }
}

impl Drop for Pty {
    fn drop(&mut self) {
        self.output.take();
        // SAFETY: `console` is live and is never used again.
        unsafe { (self.backend.close)(self.console) };
    }
}

fn start_process(console: Hpcon, command: &Command) -> io::Result<(OwnedHandle, u32)> {
    let mut bytes = 0;
    // SAFETY: the documented way to ask for the required size.
    unsafe { InitializeProcThreadAttributeList(null_mut(), 1, 0, &mut bytes) };
    // usize elements give the list the alignment it needs.
    let mut storage = vec![0usize; bytes.div_ceil(size_of::<usize>())];
    let list = storage.as_mut_ptr().cast::<c_void>();
    // SAFETY: `storage` is at least `bytes` long and outlives the list.
    win32(unsafe { InitializeProcThreadAttributeList(list, 1, 0, &mut bytes) })?;

    let mut startup = STARTUPINFOEXW::default();
    startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
    // Null standard handles stop a redirected parent from leaking its own in.
    startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    startup.lpAttributeList = list;

    let mut line = wide(&command.command_line);
    let env = environment_block(&command.env);
    let cwd = command.cwd.as_ref().map(|p| wide(p.as_os_str()));
    let mut info = PROCESS_INFORMATION::default();
    // SAFETY: the list is initialised; every pointer outlives the calls; `line`
    // is mutable as CreateProcessW requires.
    let result = unsafe {
        win32(UpdateProcThreadAttribute(
            list,
            0,
            PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize,
            console,
            size_of::<Hpcon>(),
            null_mut(),
            null(),
        ))
        .and_then(|()| {
            win32(CreateProcessW(
                null(),
                line.as_mut_ptr(),
                null(),
                null(),
                0,
                EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT,
                env.as_ptr().cast(),
                cwd.as_ref().map_or(null(), |c| c.as_ptr()),
                &startup.StartupInfo,
                &mut info,
            ))
        })
    };
    // SAFETY: initialised above and not used afterwards.
    unsafe { DeleteProcThreadAttributeList(list) };
    result?;
    // SAFETY: CreateProcessW succeeded, so we own both handles.
    unsafe {
        drop(OwnedHandle::from_raw_handle(info.hThread));
        Ok((OwnedHandle::from_raw_handle(info.hProcess), info.dwProcessId))
    }
}

/// The inherited environment plus `extra`, in the layout CreateProcessW wants.
fn environment_block(extra: &[(OsString, OsString)]) -> Vec<u16> {
    // Names are case-insensitive, so key on the upper-case form.
    let vars: BTreeMap<OsString, (OsString, OsString)> = std::env::vars_os()
        .chain(extra.iter().cloned())
        .map(|(name, value)| (name.to_ascii_uppercase(), (name, value)))
        .collect();
    let mut block = Vec::new();
    for (name, value) in vars.into_values() {
        block.extend(name.encode_wide());
        block.push(u16::from(b'='));
        block.extend(value.encode_wide());
        block.push(0);
    }
    block.push(0);
    block
}

fn pipe(buffer: u32) -> io::Result<(OwnedHandle, OwnedHandle)> {
    let (mut read, mut write) = (null_mut(), null_mut());
    // SAFETY: valid out pointers; null attributes make the handles non-inheritable.
    win32(unsafe { CreatePipe(&mut read, &mut write, null(), buffer) })?;
    // SAFETY: CreatePipe succeeded, so we own both handles.
    Ok(unsafe { (OwnedHandle::from_raw_handle(read), OwnedHandle::from_raw_handle(write)) })
}

fn size(cols: u16, rows: u16) -> COORD {
    let clamp = |n: u16| n.clamp(1, i16::MAX as u16) as i16;
    COORD { X: clamp(cols), Y: clamp(rows) }
}

fn wide(text: &OsStr) -> Vec<u16> {
    text.encode_wide().chain([0]).collect()
}

fn win32(ok: i32) -> io::Result<()> {
    if ok == 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
}

fn hresult(code: i32) -> io::Result<()> {
    if code < 0 { Err(io::Error::from_raw_os_error(code)) } else { Ok(()) }
}
