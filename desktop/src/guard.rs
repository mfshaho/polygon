//! Runs before desktop initialization. The parent's private pipe is the lease.
use polygon_probe::device::{self, qualification::DUALSENSE};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Error, Read, Write},
    os::windows::{fs::OpenOptionsExt, process::CommandExt},
    path::Path,
    process::Command,
    time::Duration,
};
const CLI: &str = r"C:\Program Files\Nefarius Software Solutions\HidHide\x64\HidHideCLI.exe";
fn cli(args: &[&str]) -> io::Result<String> {
    let o = Command::new(CLI)
        .args(args)
        .creation_flags(0x08000000)
        .output()?;
    if !o.status.success() {
        return Err(Error::other("HidHide client failed"));
    }
    String::from_utf8(o.stdout).map_err(|_| Error::other("Unsupported HidHide list encoding"))
}
fn contains(list: &str, option: &str, value: &str) -> io::Result<bool> {
    let mut found = false;
    for line in list.lines().map(str::trim).filter(|s| !s.is_empty()) {
        let entry = line
            .strip_prefix(option)
            .and_then(|s| s.trim().strip_prefix('"'))
            .and_then(|s| s.strip_suffix('"'))
            .ok_or(Error::other("Unexpected HidHide list"))?;
        found |= entry.eq_ignore_ascii_case(value);
    }
    Ok(found)
}
#[derive(Serialize, Deserialize)]
struct Lease {
    instance: String,
    owner: String,
    own_app: bool,
    own_device: bool,
}
impl Lease {
    fn restore(&self, exe: &str) -> io::Result<()> {
        if !self
            .instance
            .to_ascii_uppercase()
            .starts_with(r"HID\VID_054C&PID_0CE6&MI_03")
            || self.instance.contains(['"', '\r', '\n'])
        {
            return Err(Error::other("Invalid recovery identity"));
        }
        if self.own_device && contains(&cli(&["--dev-list"])?, "--dev-hide", &self.instance)? {
            cli(&["--dev-unhide", &self.instance])?;
            if contains(&cli(&["--dev-list"])?, "--dev-hide", &self.instance)? {
                return Err(Error::other("Device still hidden"));
            }
        }
        if self.own_app && !exe.eq_ignore_ascii_case(&self.owner) {
            return Err(Error::other("Recover from the original Polygon path"));
        }
        if self.own_app && contains(&cli(&["--app-list"])?, "--app-reg", exe)? {
            cli(&["--app-unreg", exe])?;
            if contains(&cli(&["--app-list"])?, "--app-reg", exe)? {
                return Err(Error::other("Allow entry remains"));
            }
        }
        Ok(())
    }
    fn hide(&self, exe: &str) -> io::Result<()> {
        if self.own_app {
            cli(&["--app-reg", exe])?;
        }
        if !contains(&cli(&["--app-list"])?, "--app-reg", exe)? {
            return Err(Error::other("Polygon cannot see hidden input"));
        }
        if self.own_device {
            cli(&["--dev-hide", &self.instance])?;
        }
        if !contains(&cli(&["--dev-list"])?, "--dev-hide", &self.instance)? {
            return Err(Error::other("Hide verification failed"));
        }
        Ok(())
    }
}
fn recover(path: &Path, exe: &str) -> io::Result<()> {
    if !path.try_exists()? {
        return Ok(());
    }
    let saved: Lease = serde_json::from_slice(&fs::read(path)?)?;
    for _ in 0..3 {
        if saved.restore(exe).is_ok() {
            return fs::remove_file(path);
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    Err(Error::other("HidHide recovery pending"))
}
pub fn run(key: Option<u64>) -> io::Result<()> {
    let dir = super::storage::directory().ok_or(Error::other("No settings directory"))?;
    fs::create_dir_all(&dir)?;
    let _lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .share_mode(0)
        .open(dir.join("visibility.lock"))?;
    let exe = std::env::current_exe()?;
    let exe = exe.to_str().ok_or(Error::other("Non-Unicode path"))?;
    let path = dir.join("visibility.json");
    recover(&path, exe)?;
    let Some(key) = key else { return Ok(()) };
    let mut choices = device::controllers()?
        .into_iter()
        .filter(|c| c.target == DUALSENSE && c.selection_id() == key);
    let c = choices.next().ok_or(Error::other("Source missing"))?;
    if choices.next().is_some() || c.location.is_none() {
        return Err(Error::other("Ambiguous source"));
    }
    check_mode()?;
    let l = Lease {
        owner: exe.into(),
        own_app: !contains(&cli(&["--app-list"])?, "--app-reg", exe)?,
        own_device: !contains(&cli(&["--dev-list"])?, "--dev-hide", &c.instance)?,
        instance: c.instance,
    };
    let tmp = dir.join("visibility.tmp");
    let mut f = File::create(&tmp)?;
    f.write_all(&serde_json::to_vec(&l)?)?;
    f.sync_all()?;
    drop(f);
    fs::rename(tmp, &path)?;
    let result = (|| -> io::Result<()> {
        l.hide(exe)?;
        check_mode()?;
        if !device::controllers()?
            .iter()
            .any(|v| v.target == DUALSENSE && v.selection_id() == key && v.instance == l.instance)
        {
            return Err(Error::other("Source missing"));
        }
        io::stdout().write_all(b"OK\n")?;
        io::stdout().flush()?;
        let mut byte = [0];
        let _ = io::stdin().read(&mut byte)?;
        Ok(())
    })();
    recover(&path, exe)?;
    result
}

fn check_mode() -> io::Result<()> {
    let state = cli(&["--cloak-state", "--inv-state"])?;
    if state.lines().any(|v| v.trim() == "--cloak-on")
        && state.lines().any(|v| v.trim() == "--inv-off")
    {
        Ok(())
    } else {
        Err(Error::other("Use normal HidHide cloaking mode"))
    }
}

#[test]
fn exact_entries_only() {
    let text = "--dev-hide \"HID\\other\"\r\n--dev-hide \"HID\\Sony\"\r\n";
    assert!(contains(text, "--dev-hide", r"HID\SONY").unwrap());
    assert!(!contains(text, "--dev-hide", r"HID\Son").unwrap());
    assert!(contains("unrecognized", "--dev-hide", "x").is_err());
}
