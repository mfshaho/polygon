use std::{io, os::windows::ffi::OsStrExt, path::Path, ptr::null_mut};
use windows_sys::{
    Win32::{
        Foundation::*,
        System::Registry::*,
        UI::{Shell::*, WindowsAndMessaging::*},
    },
    core::w,
};
const RUN: *const u16 = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const NAME: *const u16 = w!("Polygon");

#[derive(Default, PartialEq, Debug, Clone, Copy)]
pub enum Startup {
    Off,
    Other,
    On,
    #[default]
    Unavailable,
}

fn command(exe: &Path) -> io::Result<Vec<u16>> {
    let mut v = vec![34];
    v.extend(exe.as_os_str().encode_wide());
    if !exe.is_absolute() || v[1..].iter().any(|x| matches!(x, 0 | 34)) || v.len() > 258 {
        return Err(io::Error::other("Startup path invalid or too long"));
    }
    v.extend([34, 0]);
    Ok(v)
}
fn classify(expected: &[u16], actual: Option<&[u16]>) -> Startup {
    match actual {
        None => Startup::Off,
        Some(x) if x == expected => Startup::On,
        Some([34, path @ .., 34, 0])
            if String::from_utf16(path).is_ok_and(|v| {
                let p = Path::new(&v);
                !v.contains('"')
                    && !v.chars().any(char::is_control)
                    && p.is_absolute()
                    && p.file_name()
                        .is_some_and(|n| n.eq_ignore_ascii_case("polygon.exe"))
            }) =>
        {
            Startup::Other
        }
        _ => Startup::Unavailable,
    }
}
fn read(expected: &[u16]) -> Startup {
    snapshot(expected).0
}
fn snapshot(expected: &[u16]) -> (Startup, [u16; 260]) {
    let mut buf = [0u16; 260];
    let mut len = size_of_val(&buf) as u32;
    // SAFETY: predefined per-user hive, static terminated names and writable buffer sized in bytes.
    let result = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            RUN,
            NAME,
            RRF_RT_REG_SZ,
            null_mut(),
            buf.as_mut_ptr().cast(),
            &mut len,
        )
    };
    let state = match result {
        ERROR_FILE_NOT_FOUND => classify(expected, None),
        ERROR_SUCCESS if len.is_multiple_of(2) && len <= 520 => {
            classify(expected, Some(&buf[..len as usize / 2]))
        }
        _ => Startup::Unavailable,
    };
    (state, buf)
}
pub fn startup() -> Startup {
    std::env::current_exe()
        .and_then(|p| command(&p))
        .map(|c| read(&c))
        .unwrap_or_default()
}
pub fn set_startup(enable: bool) -> io::Result<()> {
    let cmd = command(&std::env::current_exe()?)?;
    let old = snapshot(&cmd);
    if enable && old.0 == Startup::Other {
        let prompt: Vec<_> = format!(
            "Replace the Windows startup entry?\n{}\n\nUse this copy instead?\n{}",
            String::from_utf16_lossy(&old.1).trim_end_matches('\0'),
            String::from_utf16_lossy(&cmd[..cmd.len() - 1])
        )
        .encode_utf16()
        .chain([0])
        .collect();
        // SAFETY: Both terminated strings remain live until the synchronous dialog returns.
        if unsafe {
            MessageBoxW(
                null_mut(),
                prompt.as_ptr(),
                w!("Polygon startup"),
                MB_YESNO | MB_DEFBUTTON2 | MB_SETFOREGROUND,
            )
        } != IDYES
        {
            return Err(io::Error::other("Switch cancelled"));
        }
        if snapshot(&cmd) != old {
            return Err(io::Error::other("Startup changed. Retry."));
        }
        write(&cmd, true)?;
        if read(&cmd) != Startup::On {
            return Err(io::Error::other("Could not verify startup"));
        }
        return Ok(());
    }
    change(enable, || read(&cmd), |enable| write(&cmd, enable))
}
fn change(
    enable: bool,
    check: impl Fn() -> Startup,
    apply: impl FnOnce(bool) -> io::Result<()>,
) -> io::Result<()> {
    let desired = if enable { Startup::On } else { Startup::Off };
    match check() {
        Startup::Unavailable | Startup::Other => {
            return Err(io::Error::other(
                "Entry unavailable or belongs to another copy",
            ));
        }
        current if current == desired => return Ok(()),
        _ => {}
    }
    apply(enable)?;
    if check() != desired {
        return Err(io::Error::other("Sign-in change could not be verified"));
    }
    Ok(())
}
fn write(cmd: &[u16], enable: bool) -> io::Result<()> {
    // SAFETY: names and quoted command remain NUL terminated through synchronous HKCU calls.
    let result = unsafe {
        if enable {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                RUN,
                NAME,
                REG_SZ,
                cmd.as_ptr().cast(),
                size_of_val(cmd) as u32,
            )
        } else {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, NAME)
        }
    };
    if result != ERROR_SUCCESS {
        return Err(io::Error::from_raw_os_error(result as i32));
    }
    Ok(())
}

// cpui-desktop 0.4.3 creates one notification icon (ID 1) on its private tray thread.
pub(super) fn tray_window() -> HWND {
    let mut h = null_mut();
    for _ in 0..256 {
        let mut pid = 0;
        // SAFETY: handles are borrowed only. The static class name is terminated and pid is writable.
        unsafe {
            h = FindWindowExW(null_mut(), h, w!("CpuiTrayWindow"), std::ptr::null());
            if h.is_null() {
                break;
            }
            GetWindowThreadProcessId(h, &mut pid);
        }
        if pid == std::process::id() {
            return h;
        }
    }
    null_mut()
}
pub fn notify(message: &str) -> bool {
    let hwnd = tray_window();
    if hwnd.is_null() {
        return false;
    }
    let mut data = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: 1,
        uFlags: NIF_INFO | NIF_REALTIME,
        dwInfoFlags: NIIF_INFO | NIIF_NOSOUND | NIIF_RESPECT_QUIET_TIME,
        ..Default::default()
    };
    for (out, c) in data.szInfoTitle.iter_mut().zip("Polygon".encode_utf16()) {
        *out = c
    }
    for (out, c) in data.szInfo.iter_mut().zip(message.encode_utf16().take(255)) {
        *out = c
    }
    // SAFETY: the live Tray owns hwnd. Shell copies both terminated strings during the call.
    unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) != 0 }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn startup_changes_are_explicit_and_verified() {
        let state = std::cell::Cell::new(Startup::Off);
        for enable in [true, false] {
            change(
                enable,
                || state.get(),
                |on| {
                    state.set(if on { Startup::On } else { Startup::Off });
                    Ok(())
                },
            )
            .unwrap();
        }
        assert_eq!(state.get(), Startup::Off);
        assert!(change(true, || Startup::Off, |_| Ok(())).is_err());
        assert!(change(false, || Startup::Unavailable, |_| panic!()).is_err());
    }
    #[test]
    fn registration_ownership() {
        let c = command(Path::new(r"C:\My apps\日本\Polygon.exe")).unwrap();
        assert_eq!(
            String::from_utf16(&c).unwrap(),
            "\"C:\\My apps\\日本\\Polygon.exe\"\0"
        );
        let old = command(Path::new(r"C:\Old\polygon.exe")).unwrap();
        assert_eq!(classify(&c, Some(&old)), Startup::Other);
        assert!(change(false, || Startup::Other, |_| panic!()).is_err());
        assert_eq!(classify(&c, None), Startup::Off);
        assert_eq!(classify(&c, Some(&c)), Startup::On);
        assert_eq!(classify(&c, Some(&[0])), Startup::Unavailable);
        assert!(command(Path::new(&format!("C:\\{}", "x".repeat(260)))).is_err());
    }
}

// CPUI 0.4.3 does not call App::update for every WM_SIZE. Wake on transitions
// only, including when no live worker is active. No pointers to Rust objects
// cross the subclass boundary.
thread_local! {
 static WINDOW: std::cell::RefCell<Option<(HWND,cpui::Waker,bool)>>=const {std::cell::RefCell::new(None)};
}
pub fn watch_window(ui: &cpui::Ui<'_>) {
    use cpui::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    if WINDOW.with(|s| s.borrow().is_some()) {
        return;
    }
    let Ok(handle) = ui.window_handle() else {
        return;
    };
    let RawWindowHandle::Win32(win) = handle.as_raw() else {
        return;
    };
    let hwnd = win.hwnd.get() as HWND;
    // SAFETY: the frame borrows the main HWND on its owning thread. The
    // static procedure detaches on WM_NCDESTROY and owns no window resources.
    if unsafe { SetWindowSubclass(hwnd, Some(on_size), 1, 0) } != 0 {
        WINDOW.with(|s| *s.borrow_mut() = Some((hwnd, ui.waker(), false)));
    }
}
unsafe extern "system" fn on_size(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    if msg == WM_SIZE || msg == WM_NCDESTROY {
        let _ = std::panic::catch_unwind(|| {
            if msg == WM_NCDESTROY {
                // SAFETY: called for the same HWND, callback and ID during destruction.
                unsafe {
                    RemoveWindowSubclass(hwnd, Some(on_size), id);
                }
                WINDOW.with(|s| s.borrow_mut().take());
            } else {
                let wake = WINDOW.with(|s| {
                    let mut state = s.borrow_mut();
                    let (_, wake, prev) = state.as_mut()?;
                    let minimized = wp == SIZE_MINIMIZED as usize;
                    (std::mem::replace(prev, minimized) != minimized).then(|| wake.clone())
                });
                if let Some(w) = wake {
                    w.wake()
                }
            }
        });
    }
    // SAFETY: forward original parameters on the installing UI thread.
    unsafe { DefSubclassProc(hwnd, msg, wp, lp) }
}
pub fn restore() {
    let hwnd = WINDOW.with(|s| s.borrow().as_ref().map(|x| x.0));
    if let Some(hwnd) = hwnd {
        // SAFETY: same UI thread, cleared on destruction. ShowWindow returns
        // previous visibility. Release the TLS borrow before synchronous messages.
        unsafe {
            ShowWindow(hwnd, SW_RESTORE);
        }
    }
}

const HELPER: &str = r"C:\Program Files\Polygon USB\polygon-usb.exe";
pub fn usb_installed() -> bool {
    Path::new(HELPER).is_file()
}
pub fn request_usb(action: &str, selection: u64) -> String {
    if !matches!(action, "250" | "500" | "1000" | "restore") || !usb_installed() {
        return "Protected USB helper unavailable.".into();
    }
    let args: Vec<u16> = format!("{action} {selection}")
        .encode_utf16()
        .chain([0])
        .collect();
    // SAFETY: synchronous shell dispatch from a UI click. Fixed executable and working
    // directory, terminated arguments restricted to an action and numeric selection.
    let result = unsafe {
        ShellExecuteW(
            null_mut(),
            w!("runas"),
            w!("C:\\Program Files\\Polygon USB\\polygon-usb.exe"),
            args.as_ptr(),
            w!("C:\\Program Files\\Polygon USB"),
            SW_HIDE,
        )
    };
    if result as isize <= 32 {
        "Elevation cancelled or helper unavailable. Scan USB to check.".into()
    } else {
        "Check the helper result, then scan USB again.".into()
    }
}

pub fn hidhide() -> io::Result<()> {
    std::process::Command::new(
        r"C:\Program Files\Nefarius Software Solutions\HidHide\x64\HidHideClient.exe",
    )
    .current_dir(r"C:\Program Files\Nefarius Software Solutions\HidHide\x64")
    .spawn()
    .map(|_| ())
}

pub fn confirmed_rate(rate: u32, selection: u64) -> io::Result<()> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows_sys::Win32::System::Threading::{
        GetExitCodeProcess, INFINITE, WaitForSingleObject,
    };
    if !matches!(rate, 250 | 500 | 1000) || !usb_installed() {
        return Err(io::Error::other("Protected USB helper unavailable"));
    }
    let prompt:Vec<u16>=format!("This profile requests {rate} Hz on the DualSense on port 3. Open the administrator helper? Changing the rate interrupts controller input and audio.").encode_utf16().chain([0]).collect();
    // SAFETY: fixed caption and terminated prompt remain live until the dialog returns.
    if unsafe {
        MessageBoxW(
            null_mut(),
            prompt.as_ptr(),
            w!("Polygon · Profile rate"),
            MB_YESNO | MB_DEFBUTTON2 | MB_ICONWARNING | MB_SETFOREGROUND,
        )
    } != IDYES
    {
        return Err(io::Error::other("Rate change declined"));
    }
    let args: Vec<_> = format!("{rate} {selection}")
        .encode_utf16()
        .chain([0])
        .collect();
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpVerb: w!("runas"),
        lpFile: w!("C:\\Program Files\\Polygon USB\\polygon-usb.exe"),
        lpDirectory: w!("C:\\Program Files\\Polygon USB"),
        lpParameters: args.as_ptr(),
        nShow: SW_HIDE,
        ..Default::default()
    };
    // SAFETY: fixed protected binary and bounded numeric parameters stay live for synchronous
    // shell dispatch. Only the worker waits, owning the returned process handle.
    unsafe {
        if ShellExecuteExW(&mut info) == 0 {
            return Err(io::Error::last_os_error());
        }
        if info.hProcess.is_null() {
            return Err(io::Error::other("Missing USB helper process"));
        }
        let process = OwnedHandle::from_raw_handle(info.hProcess);
        let mut code = 1;
        if WaitForSingleObject(process.as_raw_handle(), INFINITE) != WAIT_OBJECT_0
            || GetExitCodeProcess(process.as_raw_handle(), &mut code) == 0
        {
            return Err(io::Error::last_os_error());
        }
        if code != 0 {
            return Err(io::Error::other(
                "Rate change was not verified. Check USB recovery.",
            ));
        }
    }
    Ok(())
}

pub fn browse(url: &str) -> io::Result<()> {
    let target: Vec<u16> = url.encode_utf16().chain([0]).collect();
    // SAFETY: terminated fixed HTTPS link valid through synchronous dispatch.
    let result = unsafe {
        ShellExecuteW(
            null_mut(),
            w!("open"),
            target.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    if result as isize <= 32 {
        Err(io::Error::other("Browser unavailable"))
    } else {
        Ok(())
    }
}

#[cfg(test)]
pub(super) fn xinput_sticks() -> [Option<[i16; 4]>; 4] {
    use windows_sys::Win32::UI::Input::XboxController::{XINPUT_STATE, XInputGetState};
    std::array::from_fn(|i| {
        let mut state = XINPUT_STATE::default();
        // SAFETY: one writable state for the synchronous call, slot in 0..4.
        if unsafe { XInputGetState(i as u32, &mut state) } != 0 {
            return None;
        }
        let p = state.Gamepad;
        Some([p.sThumbLX, p.sThumbLY, p.sThumbRX, p.sThumbRY])
    })
}

pub fn administrator_start() -> io::Result<bool> {
    // SAFETY: process membership query takes no arguments.
    if unsafe { IsUserAnAdmin() } != 0 {
        return Ok(true);
    }
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--desktop")) {
        return Err(io::Error::other("Administrator approval required"));
    }
    let exe = std::env::current_exe()?;
    let path: Vec<u16> = exe.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: fixed verb and argument, absolute NUL-terminated current executable.
    // No profile data or caller-supplied arguments cross the elevation boundary.
    let code = unsafe {
        ShellExecuteW(
            null_mut(),
            w!("runas"),
            path.as_ptr(),
            w!("--desktop"),
            w!("C:\\Windows\\System32"),
            SW_SHOWNORMAL,
        )
    };
    if code as isize <= 32 {
        // SAFETY: static terminated strings, no owner window during startup.
        unsafe {
            MessageBoxW(
                null_mut(),
                w!("Administrator access was cancelled or unavailable. Polygon has not started."),
                w!("Polygon"),
                MB_OK | MB_ICONWARNING,
            );
        }
    }
    Ok(false)
}
