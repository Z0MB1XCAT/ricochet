//! Windows features outside drawing and consoles: dialogs, menus, opening
//! things, and being the default terminal.

mod handoff;

use windows::Win32::Foundation::{COLORREF, HWND, POINT};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::UI::Controls::Dialogs::{CC_FULLOPEN, CC_RGBINIT, CHOOSECOLORW, ChooseColorW};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, Result, w};

pub use handoff::{Handoff, listen};

/// Shows an error box. `hwnd` is the window it belongs to, or 0.
pub fn show_error(hwnd: isize, text: &str) {
    message(hwnd, text, MB_OK | MB_ICONERROR);
}

/// Asks a question. Returns whether the answer was OK.
pub fn confirm(hwnd: isize, text: &str) -> bool {
    message(hwnd, text, MB_OKCANCEL | MB_ICONWARNING) == IDOK
}

fn message(hwnd: isize, text: &str, style: MESSAGEBOX_STYLE) -> MESSAGEBOX_RESULT {
    let owner = (hwnd != 0).then_some(HWND(hwnd as *mut _));
    // SAFETY: the strings outlive the call; a stale window only makes it fail.
    unsafe { MessageBoxW(owner, &HSTRING::from(text), w!("Ricochet"), style) }
}

/// Opens a web address in the default browser. Anything else is refused,
/// because Windows would run a program or file given the same way.
pub fn open_web(url: &str) {
    if url.starts_with("https://") || url.starts_with("http://") {
        execute(&HSTRING::from(url), None);
    }
}

/// Opens a text file in Notepad.
pub fn edit_text(path: &std::path::Path) {
    execute(&HSTRING::from("notepad.exe"), Some(&format!("\"{}\"", path.display())));
}

fn execute(target: &HSTRING, arguments: Option<&str>) {
    let arguments = arguments.map(HSTRING::from);
    let arguments = arguments.as_ref().map_or(PCWSTR::null(), |a| PCWSTR(a.as_ptr()));
    // SAFETY: the strings outlive the call.
    unsafe { ShellExecuteW(None, w!("open"), target, arguments, None, SW_SHOWNORMAL) };
}

/// `T` is what choosing an item returns.
pub enum MenuItem<T> {
    Action { text: String, checked: bool, value: T },
    Submenu { text: String, items: Vec<MenuItem<T>> },
    Separator,
}

/// Shows a menu at a position inside the window and waits for a choice.
pub fn show_menu<T: Copy>(hwnd: isize, x: i32, y: i32, items: &[MenuItem<T>]) -> Option<T> {
    let hwnd = HWND(hwnd as *mut _);
    let mut values = Vec::new();
    let menu = build_menu(items, &mut values).ok()?;
    let mut at = POINT { x, y };
    // SAFETY: the menu is live until destroyed here, which includes its submenus.
    let chosen = unsafe {
        let _ = ClientToScreen(hwnd, &mut at);
        let flags = TPM_RETURNCMD | TPM_NONOTIFY | TPM_LEFTALIGN | TPM_TOPALIGN;
        let chosen = TrackPopupMenu(menu, flags, at.x, at.y, None, hwnd, None);
        let _ = DestroyMenu(menu);
        chosen.0 as usize
    };
    // Zero means nothing was chosen, so numbers start at one.
    values.get(chosen.checked_sub(1)?).copied()
}

fn build_menu<T: Copy>(items: &[MenuItem<T>], values: &mut Vec<T>) -> Result<HMENU> {
    // SAFETY: the strings outlive their calls. A submenu belongs to its parent once added.
    unsafe {
        let menu = CreatePopupMenu()?;
        for item in items {
            match item {
                MenuItem::Separator => AppendMenuW(menu, MF_SEPARATOR, 0, None)?,
                MenuItem::Action { text, checked, value } => {
                    values.push(*value);
                    let flags = if *checked { MF_STRING | MF_CHECKED } else { MF_STRING };
                    AppendMenuW(menu, flags, values.len(), &HSTRING::from(text))?;
                }
                MenuItem::Submenu { text, items } => {
                    let inner = build_menu(items, values)?;
                    AppendMenuW(menu, MF_POPUP, inner.0 as usize, &HSTRING::from(text))?;
                }
            }
        }
        Ok(menu)
    }
}

/// Lets a colour be picked, starting from `rgb`.
pub fn pick_color(hwnd: isize, rgb: u32) -> Option<u32> {
    // Windows orders the parts the other way round.
    let swap = |c: u32| (c & 0xff) << 16 | c & 0xff00 | c >> 16 & 0xff;
    let mut custom = [COLORREF(0x00ff_ffff); 16];
    custom[0] = COLORREF(swap(rgb));
    let mut dialog = CHOOSECOLORW {
        lStructSize: size_of::<CHOOSECOLORW>() as u32,
        hwndOwner: HWND(hwnd as *mut _),
        rgbResult: COLORREF(swap(rgb)),
        lpCustColors: custom.as_mut_ptr(),
        Flags: CC_RGBINIT | CC_FULLOPEN,
        ..Default::default()
    };
    // SAFETY: the structure is filled in and `custom` outlives the call.
    unsafe { ChooseColorW(&mut dialog) }.as_bool().then(|| swap(dialog.rgbResult.0))
}
