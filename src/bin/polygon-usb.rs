//! Phase 7A. Only the installed, explicitly elevated executable can change a rate.
use polygon_probe::{
    device::{
        self,
        qualification::{Snapshot, Status},
    },
    profile::Profile,
    stream,
    timing::Stats,
};
use std::{
    env,
    fs::{self, OpenOptions},
    io::{self, Error, Write},
    os::windows::{fs::OpenOptionsExt, io::AsRawHandle},
    path::Path,
    process::ExitCode,
    ptr::{null, null_mut},
    time::{Duration, Instant},
};
use windows_sys::{
    Win32::{
        Devices::DeviceAndDriverInstallation::*,
        Devices::Usb::{IOCTL_USB_HUB_CYCLE_PORT, USB_CYCLE_PORT_PARAMS},
        Security::Cryptography::*,
        System::IO::DeviceIoControl,
        System::Registry::*,
        UI::{Shell::IsUserAnAdmin, WindowsAndMessaging::*},
    },
    core::w,
};
const HOME: &str = r"C:\Program Files\Polygon USB";
const DRIVER: &str = r"C:\Windows\System32\drivers\hidusbf.sys";
const HASH: &str = "81F649B34978FE9F74CE5C7C04BA24D5238FAEC6C70018F14DA9423A46E6E04D";
fn require(ok: bool, msg: &'static str) -> io::Result<()> {
    if ok { Ok(()) } else { Err(Error::other(msg)) }
}
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
fn win(code: u32) -> io::Result<()> {
    if code == 0 {
        Ok(())
    } else {
        Err(Error::from_raw_os_error(code as i32))
    }
}
fn cm(code: u32) -> io::Result<()> {
    if code == CR_SUCCESS {
        Ok(())
    } else {
        Err(Error::other(format!("Device lookup failed ({code})")))
    }
}
fn digest(bytes: &[u8]) -> io::Result<String> {
    let mut out = [0u8; 32];
    let length = u32::try_from(bytes.len()).map_err(Error::other)?;
    // SAFETY: Windows 10 SHA-256 pseudo handle, no secret, valid input and 32-byte output for this call.
    win(unsafe {
        BCryptHash(
            BCRYPT_SHA256_ALG_HANDLE,
            null(),
            0,
            bytes.as_ptr(),
            length,
            out.as_mut_ptr(),
            32,
        )
    } as u32)?;
    use std::fmt::Write;
    Ok(out.iter().fold(String::new(), |mut s, x| {
        let _ = write!(s, "{x:02X}");
        s
    }))
}
struct Key(HKEY);
impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: unique non-predefined key returned by CM or RegOpenKeyEx.
        unsafe {
            RegCloseKey(self.0);
        }
    }
}
impl Key {
    fn open(parent: &str, write: bool) -> io::Result<Self> {
        let mut node = 0;
        let mut key = null_mut();
        let rights = KEY_QUERY_VALUE | if write { KEY_SET_VALUE } else { 0 };
        // SAFETY: freshly enumerated NUL-terminated instance, writable outputs. Never create a key.
        unsafe {
            cm(CM_Locate_DevNodeW(&mut node, wide(parent).as_ptr(), 0))?;
            cm(CM_Open_DevNode_Key(
                node,
                rights,
                0,
                RegDisposition_OpenExisting,
                &mut key,
                CM_REGISTRY_SOFTWARE,
            ))?;
        }
        Ok(Self(key))
    }
    fn read(&self) -> io::Result<u32> {
        let mut value = 0u32;
        let mut size = 4;
        let mut kind = 0;
        // SAFETY: live key and sized DWORD buffer. Reject unexpected representations.
        win(unsafe {
            RegQueryValueExW(
                self.0,
                w!("bInterval"),
                null(),
                &mut kind,
                (&mut value as *mut u32).cast(),
                &mut size,
            )
        })?;
        require(
            kind == REG_DWORD && size == 4 && valid(value),
            "Unsupported or missing bInterval",
        )?;
        Ok(value)
    }
    fn set(&self, before: u32, after: u32) -> io::Result<()> {
        require(
            valid(after) && self.read()? == before,
            "Setting changed externally",
        )?;
        if before != after {
            // SAFETY: scoped key opened for set, fixed name and valid four-byte DWORD.
            unsafe {
                win(RegSetValueExW(
                    self.0,
                    w!("bInterval"),
                    0,
                    REG_DWORD,
                    after.to_le_bytes().as_ptr(),
                    4,
                ))?;
                win(RegFlushKey(self.0))?;
            }
        }
        require(self.read()? == after, "Readback failed")
    }
}
fn driver() -> io::Result<()> {
    let mut key = null_mut();
    let mut path = [0u16; 260];
    let mut size = size_of_val(&path) as u32;
    let mut kind = 0;
    // SAFETY: constant service path, read-only handle, bounded aligned output.
    unsafe {
        win(RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            w!("SYSTEM\\CurrentControlSet\\Services\\hidusbf"),
            0,
            KEY_QUERY_VALUE,
            &mut key,
        ))?;
        let service = Key(key);
        win(RegQueryValueExW(
            service.0,
            w!("ImagePath"),
            null(),
            &mut kind,
            path.as_mut_ptr().cast(),
            &mut size,
        ))?;
    }
    require(
        kind == REG_EXPAND_SZ
            && size.is_multiple_of(2)
            && String::from_utf16_lossy(&path[..size as usize / 2])
                .eq_ignore_ascii_case("\\SystemRoot\\system32\\drivers\\hidusbf.sys\0")
            && digest(&fs::read(DRIVER)?)? == HASH,
        "Unexpected HIDUSBF driver path or build",
    )
}
fn valid(v: u32) -> bool {
    matches!(v, 4..=6)
}
fn hz(v: u32) -> u32 {
    match v {
        4 => 1000,
        5 => 500,
        6 => 250,
        _ => 0,
    }
}
fn action(s: &str) -> io::Result<Option<u32>> {
    match s {
        "250" => Ok(Some(6)),
        "500" => Ok(Some(5)),
        "1000" => Ok(Some(4)),
        "restore" => Ok(None),
        _ => Err(Error::other("Unknown action")),
    }
}
struct Live {
    snapshot: Snapshot,
    id: String,
    selection: u64,
    stored: u32,
    pipe: u32,
    rate: f64,
}
fn inspect(measure: bool) -> io::Result<Live> {
    driver()?;
    let pad = device::identify_key("054C:0CE6:03")?;
    let snapshot = Snapshot::read(&pad)?;
    let e = pad.confirm()?;
    require(
        e.port == 3 && e.advertised == 6 && valid(e.pipe.into()) && pad.service == "running",
        "Expected port 3 wired DualSense with active HIDUSBF",
    )?;
    let parent = snapshot.parent_instance();
    require(
        parent
            .to_ascii_uppercase()
            .starts_with("USB\\VID_054C&PID_0CE6\\")
            && !parent.contains(['"', '*', '?']),
        "Unexpected USB parent",
    )?;
    let key = Key::open(parent, false)?;
    let stored = key.read()?;
    let rate = if measure {
        let capture =
            stream::collect(&pad, 3, Profile::default().compile().map_err(Error::other)?)?;
        let stats = Stats::measure(&capture.samples, capture.hz)?;
        require(
            stats.count >= 700 && stats.repeats == 0 && stats.jumps == 0,
            "Incomplete report sequence",
        )?;
        stats.rate()
    } else {
        0.
    };
    require(
        snapshot.compare(&Snapshot::read(&pad)?) == Status::ExistingHidusbf
            && key.read()? == stored,
        "Device or filter changed",
    )?;
    let id = digest(format!("{parent}|{}|{:?}", pad.instance, pad.choice.location).as_bytes())?;
    Ok(Live {
        snapshot,
        id,
        selection: pad.choice.selection_id(),
        stored,
        pipe: e.pipe.into(),
        rate,
    })
}
fn verified(l: &Live, v: u32) -> bool {
    l.stored == v && l.pipe == v && (l.rate / hz(v) as f64 - 1.).abs() <= 0.02
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
struct Journal {
    id: String,
    original: u32,
    before: u32,
    requested: u32,
    pending: bool,
}
impl Journal {
    fn plan(
        old: Option<Self>,
        id: &str,
        stored: u32,
        pipe: u32,
        action: Option<u32>,
    ) -> io::Result<Self> {
        require(valid(stored) && valid(pipe), "Unknown interval")?;
        let original = if let Some(j) = old {
            require(
                j.id == id && [j.original, j.before, j.requested].into_iter().all(valid),
                "Recovery belongs to another device or is invalid",
            )?;
            if j.pending {
                require(
                    (action.is_none() && [j.before, j.requested].contains(&stored))
                        || (j.requested == j.original && stored == j.original && pipe == stored),
                    "Pending change. Resolve conflicts and use Restore first.",
                )?;
            } else {
                require(
                    stored == j.requested,
                    "External change. Refusing to overwrite it.",
                )?;
            }
            j.original
        } else {
            require(action.is_some(), "No backup to restore")?;
            stored
        };
        let requested = action.unwrap_or(original);
        require(
            valid(requested) && (action.is_none() || stored == pipe),
            "Unexpected open pipe. Check HIDUSBF first.",
        )?;
        Ok(Self {
            id: id.to_owned(),
            original,
            before: stored,
            requested,
            pending: true,
        })
    }
    fn save(&self, path: &Path) -> io::Result<()> {
        let tmp = path.with_extension("tmp");
        let mut f = OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .share_mode(0)
            .open(&tmp)?;
        f.write_all(&serde_json::to_vec(self)?)?;
        f.sync_all()?;
        drop(f);
        fs::rename(tmp, path)?;
        require(
            &serde_json::from_slice::<Journal>(&fs::read(path)?)? == self,
            "Backup verification failed",
        )
    }
}
fn dialog(msg: &str, style: u32) -> i32 {
    // SAFETY: synchronous modal call with valid terminated strings, no borrowed owner.
    unsafe {
        MessageBoxW(
            null_mut(),
            wide(msg).as_ptr(),
            w!("Polygon USB · DualSense"),
            style | MB_SETFOREGROUND,
        )
    }
}
fn restart(snapshot: &Snapshot) -> io::Result<()> {
    let hub = snapshot.checked_hub()?;
    let params = USB_CYCLE_PORT_PARAMS {
        ConnectionIndex: 3,
        StatusReturned: 0,
    };
    let mut result = params;
    let mut returned = 0;
    // SAFETY: synchronous port-only request on the checked parent hub handle.
    // The SDK input and separate full-sized output stay alive through completion.
    if unsafe {
        DeviceIoControl(
            hub.as_raw_handle(),
            IOCTL_USB_HUB_CYCLE_PORT,
            (&params as *const USB_CYCLE_PORT_PARAMS).cast(),
            size_of_val(&params) as u32,
            (&mut result as *mut USB_CYCLE_PORT_PARAMS).cast(),
            size_of_val(&result) as u32,
            &mut returned,
            null_mut(),
        )
    } == 0
    {
        return Err(Error::last_os_error());
    }
    require(
        result.StatusReturned == 0,
        "USB stack rejected the port cycle",
    )
}
fn transaction(request: Option<u32>, selection: Option<u64>) -> io::Result<String> {
    let dir = Path::new(HOME);
    // SAFETY: token membership query has no pointer inputs.
    require(
        env::current_exe()? == dir.join("polygon-usb.exe") && unsafe { IsUserAnAdmin() } != 0,
        "Use the protected installation and approve UAC.",
    )?;
    let _lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .share_mode(0)
        .open(dir.join("busy"))?;
    let path = dir.join("recovery.json");
    let old = match fs::read(&path) {
        Ok(bytes) => Some(serde_json::from_slice::<Journal>(&bytes)?),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(e),
    };
    let first = inspect(request.is_some())?;
    require(
        selection == Some(first.selection) || (selection.is_none() && request.is_none()),
        "Selection changed. Scan USB again.",
    )?;
    let mut j = Journal::plan(old, &first.id, first.stored, first.pipe, request)?;
    if request.is_none() && first.stored == j.original && first.pipe == j.original {
        let current = inspect(true)?;
        require(
            current.snapshot == first.snapshot
                && current.id == j.id
                && verified(&current, j.original),
            "Original rate could not be verified",
        )?;
        fs::remove_file(path)?;
        return Ok(format!(
            "Original {:.2} Hz verified. Backup closed without restarting.",
            current.rate
        ));
    }
    if request.is_some() {
        require(
            verified(&first, first.stored),
            "Current delivery does not match the pipe",
        )?;
        if first.stored == j.requested {
            return Ok(format!(
                "Already verified at {:.2} Hz. No restart.",
                first.rate
            ));
        }
    }
    let target = hz(j.requested);
    let message = format!(
        "{} {target} Hz on your wired DualSense (054C:0CE6), port 3?\n\nCurrent setting {} Hz. Backup {} Hz.\nClose games and controller audio first. Windows will force a USB disconnect and reconnect on port 3, interrupting input and audio. A reboot may be needed.\n\nFor recovery use Restore on this port or the original HIDUSBF utility. Continue only if this is still your DualSense.",
        if request.is_none() {
            "Restore"
        } else {
            "Apply"
        },
        hz(first.stored),
        hz(j.original)
    );
    if dialog(&message, MB_YESNO | MB_DEFBUTTON2 | MB_ICONWARNING) != IDYES {
        return Ok("Cancelled before any change.".into());
    }
    let fresh = inspect(false)?;
    require(
        first.snapshot == fresh.snapshot && first.id == fresh.id && first.stored == fresh.stored,
        "Device changed during confirmation",
    )?;
    let parent = fresh.snapshot.parent_instance();
    let key = Key::open(parent, true)?;
    j.save(&path)?;
    let last = inspect(false)?;
    require(
        fresh.snapshot == last.snapshot && fresh.id == last.id,
        "Device changed before write",
    )?;
    key.set(j.before, j.requested)?;
    drop(key);
    if first.pipe != j.requested {
        restart(&last.snapshot)?;
    }
    let start = Instant::now();
    let checked = loop {
        std::thread::sleep(Duration::from_millis(500));
        match inspect(false) {
            Ok(l) if l.id != j.id => return Err(Error::other("Device changed after restart")),
            Ok(l) if l.pipe == j.requested => break inspect(true)?,
            _ if start.elapsed() >= Duration::from_secs(20) => {
                return Err(Error::other("Controller or requested pipe did not return"));
            }
            _ => {}
        }
    };
    require(
        first.snapshot.matches_after_restart(&checked.snapshot)
            && checked.id == j.id
            && verified(&checked, j.requested),
        "Verification failed. Check the controller and restore the backup.",
    )?;
    if j.requested == j.original {
        fs::remove_file(path)?
    } else {
        j.pending = false;
        j.save(&path)?
    }
    Ok(format!(
        "DualSense on port 3 verified at {:.2} Hz. Open interval {}. Gamepad and audio started. Scan USB again in Polygon.",
        checked.rate, checked.pipe
    ))
}
fn run(args: &[String]) -> io::Result<String> {
    match args {
        [s] if s == "--check" => {
            let live = inspect(true)?;
            require(verified(&live, live.stored), "Read-only rate mismatch")?;
            Ok(format!(
                "DualSense port 3, stored {}, pipe {}, {:.3} Hz. Selection {}",
                live.stored, live.pipe, live.rate, live.selection
            ))
        }
        [s] if s == "restore" => transaction(None, None),
        [s, id] => transaction(action(s)?, Some(id.parse().map_err(Error::other)?)),
        _ => Err(Error::other("Expected --check or a Polygon USB action")),
    }
}
fn main() -> ExitCode {
    let args = env::args().skip(1).collect::<Vec<_>>();
    let interactive = args.first().is_some_and(|a| action(a).is_ok());
    match run(&args) {
        Ok(s) => {
            println!("{s}");
            if interactive {
                dialog(&s, MB_OK | MB_ICONINFORMATION);
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("{e}");
            if interactive {
                dialog(
                    &format!(
                        "{e}\n\nIf interrupted, reconnect the same controller on port 3 and use Restore. If unavailable, use HIDUSBF to recover the prior setting."
                    ),
                    MB_OK | MB_ICONERROR,
                );
            }
            ExitCode::from(
                e.raw_os_error()
                    .and_then(|n| u8::try_from(n).ok())
                    .filter(|n| *n != 0)
                    .unwrap_or(1),
            )
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn allowlist() {
        for (s, v) in [("250", 6), ("500", 5), ("1000", 4)] {
            assert_eq!(action(s).unwrap(), Some(v));
            assert_eq!(hz(v).to_string(), s)
        }
        for s in ["125", "8000", "0", "DS4", "500 /force", "-1"] {
            assert!(action(s).is_err())
        }
    }
    #[test]
    fn recovery() {
        let mut first = Journal::plan(None, "a", 4, 4, Some(5)).unwrap();
        assert!(Journal::plan(Some(first.clone()), "a", 5, 4, Some(6)).is_err());
        for stored in [4, 5] {
            assert_eq!(
                Journal::plan(Some(first.clone()), "a", stored, 4, None)
                    .unwrap()
                    .requested,
                4
            )
        }
        first.pending = false;
        assert!(Journal::plan(Some(first.clone()), "a", 6, 6, None).is_err());
        assert!(Journal::plan(Some(first.clone()), "b", 5, 5, None).is_err());
        let second = Journal::plan(Some(first), "a", 5, 5, Some(6)).unwrap();
        assert_eq!(second.original, 4);
        assert_eq!(
            Journal::plan(Some(second), "a", 6, 6, None)
                .unwrap()
                .requested,
            4
        );
    }
    #[test]
    fn recovered_restart() {
        let j = Journal {
            id: "a".into(),
            original: 4,
            before: 5,
            requested: 4,
            pending: true,
        };
        assert!(Journal::plan(Some(j.clone()), "a", 4, 5, Some(6)).is_err());
        assert!(Journal::plan(Some(j.clone()), "a", 5, 5, Some(6)).is_err());
        assert!(Journal::plan(Some(j), "a", 4, 4, Some(5)).is_ok());
    }
    #[test]
    fn conflicts() {
        assert!(Journal::plan(None, "a", 4, 5, Some(6)).is_err());
        assert!(Journal::plan(None, "a", 4, 4, None).is_err());
        assert!(Journal::plan(None, "a", 4, 4, Some(3)).is_err());
        assert!(serde_json::from_slice::<Journal>(b"{}").is_err());
    }
}
