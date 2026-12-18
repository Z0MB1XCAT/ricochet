//! Being the default terminal.
//!
//! When a console program starts without a terminal, Windows asks the default
//! one to show it. It starts `ricochet.exe -Embedding`, then calls the
//! interface below, which Windows Terminal defines and registers. So this needs
//! Windows Terminal installed, as it is on Windows 11. If anything here fails,
//! Windows shows the program in the classic console instead.

use std::ffi::c_void;
use std::fs::File;
use std::os::windows::io::{FromRawHandle, OwnedHandle};
use std::sync::Mutex;
use std::sync::mpsc::{self, Receiver, Sender};

use windows::Win32::Foundation::{
    CLASS_E_NOAGGREGATION, DUPLICATE_SAME_ACCESS, DuplicateHandle, E_FAIL, E_POINTER, HANDLE, S_OK,
};
use windows::Win32::System::Com::{
    CLSCTX_LOCAL_SERVER, COINIT_MULTITHREADED, CoInitializeEx, CoRegisterClassObject,
    IClassFactory, IClassFactory_Impl, REGCLS_SINGLEUSE,
};
use windows::Win32::System::Pipes::CreatePipe;
use windows::Win32::System::Threading::GetCurrentProcess;
use windows::core::{
    BOOL, GUID, HRESULT, IUnknown, Interface, PCWSTR, Ref, Result, implement, interface,
};

/// Must match `scripts/install.ps1`.
const CLASS: GUID = GUID::from_u128(0x7b0c3e52_9d4f_4e0b_a6a1_52c0c1e7a9d3);

/// A running console program to show.
pub struct Handoff {
    pub title: Option<String>,
    /// For writing keyboard input.
    pub input: File,
    /// For reading output.
    pub output: File,
    pub signal: OwnedHandle,
    pub reference: OwnedHandle,
    /// The console host.
    pub server: OwnedHandle,
    /// The program itself.
    pub client: OwnedHandle,
}

/// The start of Windows Terminal's TERMINAL_STARTUP_INFO. The rest is not used.
#[repr(C)]
pub struct StartupInfo {
    pub title: *const u16,
}

use definition::*;

/// Named and laid out as Windows Terminal defines it.
#[allow(non_snake_case, clippy::too_many_arguments)]
mod definition {
    use super::*;

    #[interface("6f23da90-15c5-4203-9db0-64e73f1b1b00")]
    pub unsafe trait ITerminalHandoff3: IUnknown {
        unsafe fn EstablishPtyHandoff(
            &self,
            input: *mut HANDLE,
            output: *mut HANDLE,
            signal: HANDLE,
            reference: HANDLE,
            server: HANDLE,
            client: HANDLE,
            info: *const StartupInfo,
        ) -> HRESULT;
    }
}

#[implement(ITerminalHandoff3)]
struct Terminal(Mutex<Option<Sender<Handoff>>>);

impl ITerminalHandoff3_Impl for Terminal_Impl {
    unsafe fn EstablishPtyHandoff(
        &self,
        input: *mut HANDLE,
        output: *mut HANDLE,
        signal: HANDLE,
        reference: HANDLE,
        server: HANDLE,
        client: HANDLE,
        info: *const StartupInfo,
    ) -> HRESULT {
        if input.is_null() || output.is_null() {
            return E_POINTER;
        }
        let sender = self.0.lock().ok().and_then(|mut s| s.take());
        let Some(sender) = sender else { return E_FAIL };
        // SAFETY: COM passes valid handles and pointers for the length of the call.
        // Ours are duplicated because COM closes the originals afterwards.
        let result: Result<()> = unsafe {
            (|| {
                let title = info.as_ref().filter(|i| !i.title.is_null());
                let title = title.and_then(|i| PCWSTR(i.title).to_string().ok());
                let (signal, reference) = (duplicate(signal)?, duplicate(reference)?);
                let (server, client) = (duplicate(server)?, duplicate(client)?);
                let (host_in, our_in) = pipe(0)?;
                let (our_out, host_out) = pipe(128 * 1024)?;
                let handoff = Handoff {
                    title,
                    input: File::from(our_in),
                    output: File::from(our_out),
                    signal,
                    reference,
                    server,
                    client,
                };
                sender.send(handoff).map_err(|_| E_FAIL)?;
                // COM takes over both of these.
                *input = HANDLE(into_raw(host_in));
                *output = HANDLE(into_raw(host_out));
                Ok(())
            })()
        };
        result.map_or_else(|e| e.code(), |()| S_OK)
    }
}

#[implement(IClassFactory)]
struct Factory(Mutex<Option<Sender<Handoff>>>);

impl IClassFactory_Impl for Factory_Impl {
    fn CreateInstance(
        &self,
        outer: Ref<IUnknown>,
        iid: *const GUID,
        object: *mut *mut c_void,
    ) -> Result<()> {
        if !outer.is_null() {
            return Err(CLASS_E_NOAGGREGATION.into());
        }
        let sender = self.0.lock().ok().and_then(|mut s| s.take());
        let terminal: ITerminalHandoff3 = Terminal(Mutex::new(sender)).into();
        // SAFETY: COM passes a valid interface id and out pointer.
        unsafe { terminal.query(iid, object).ok() }
    }

    fn LockServer(&self, _: BOOL) -> Result<()> {
        Ok(())
    }
}

/// Starts waiting for Windows to hand over one console program.
pub fn listen() -> Result<Receiver<Handoff>> {
    let (sender, receiver) = mpsc::channel();
    let (ready_tx, ready) = mpsc::channel();
    std::thread::spawn(move || {
        let factory: IClassFactory = Factory(Mutex::new(Some(sender))).into();
        // SAFETY: plain COM calls. Windows starts one process per program, hence single use.
        let registered = unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok().and_then(|()| {
                CoRegisterClassObject(&CLASS, &factory, CLSCTX_LOCAL_SERVER, REGCLS_SINGLEUSE)
            })
        };
        let _ = ready_tx.send(registered.map(|_| ()));
        // COM keeps working only while a thread that joined it is alive.
        loop {
            std::thread::park();
        }
    });
    ready.recv().unwrap_or_else(|_| Err(E_FAIL.into()))?;
    Ok(receiver)
}

unsafe fn duplicate(handle: HANDLE) -> Result<OwnedHandle> {
    let mut copy = HANDLE::default();
    // SAFETY: the caller passes a live handle; we own the copy.
    unsafe {
        let me = GetCurrentProcess();
        DuplicateHandle(me, handle, me, &mut copy, 0, false, DUPLICATE_SAME_ACCESS)?;
        Ok(OwnedHandle::from_raw_handle(copy.0))
    }
}

/// A pipe, as its reading and writing ends.
fn pipe(buffer: u32) -> Result<(OwnedHandle, OwnedHandle)> {
    let (mut read, mut write) = (HANDLE::default(), HANDLE::default());
    // SAFETY: valid out pointers; we own both handles on success.
    unsafe {
        CreatePipe(&mut read, &mut write, None, buffer)?;
        Ok((OwnedHandle::from_raw_handle(read.0), OwnedHandle::from_raw_handle(write.0)))
    }
}

fn into_raw(handle: OwnedHandle) -> *mut c_void {
    std::os::windows::io::IntoRawHandle::into_raw_handle(handle)
}
