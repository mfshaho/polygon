//! Runs before desktop initialization. The parent's private pipe is the lease.
use super::access::{cli, contains};
use polygon_probe::{device, hid::Model, output::supported_source};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Error, Read, Write},
    os::windows::fs::OpenOptionsExt,
    path::Path,
    time::Duration,
};
#[derive(Serialize, Deserialize)]
struct Lease {
    #[serde(default)]
    key: Option<u64>,
    instance: String,
    owner: String,
    own_app: bool,
    own_device: bool,
}
impl Lease {
    fn restore(&self, exe: &str) -> io::Result<()> {
        if !valid_instance(&self.instance) || !exe.eq_ignore_ascii_case(&self.owner) {
            return Err(Error::other("Invalid recovery identity"));
        }
        if self.own_device && contains(&cli(&["--dev-list"])?, "--dev-hide", &self.instance)? {
            cli(&["--dev-unhide", &self.instance])?;
            if contains(&cli(&["--dev-list"])?, "--dev-hide", &self.instance)? {
                return Err(Error::other("Device still hidden"));
            }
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
fn valid_instance(id: &str) -> bool {
    let upper = id.to_ascii_uppercase();
    let Some((interface, instance)) = upper.strip_prefix("HID\\").and_then(|v| v.split_once('\\'))
    else {
        return false;
    };
    !instance.is_empty()
        && instance
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'&')
        && matches!(
            interface,
            "VID_054C&PID_0CE6&MI_03" | "VID_054C&PID_09CC&MI_03" | "VID_054C&PID_05C4&MI_03"
        )
}
fn exclusive(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .share_mode(0)
        .open(path)
}
fn lock(dir: &Path) -> io::Result<File> {
    for _ in 0..200 {
        match exclusive(&dir.join("visibility.lock")) {
            Err(e) if e.raw_os_error() == Some(32) => std::thread::sleep(Duration::from_millis(40)),
            other => return other,
        }
    }
    Err(Error::other("Visibility transaction busy"))
}
fn hold(dir: &Path, key: u64) -> io::Result<File> {
    exclusive(&dir.join(format!("visibility-{key:016x}.lock")))
}
fn save(path: &Path, leases: &[Lease]) -> io::Result<()> {
    if leases.is_empty() {
        return fs::remove_file(path);
    }
    let tmp = path.with_extension("tmp");
    let mut f = File::create(&tmp)?;
    f.write_all(&serde_json::to_vec(leases)?)?;
    f.sync_all()?;
    drop(f);
    fs::rename(tmp, path)
}
// The transaction lock protects both changes to the lists and ownership transfers.
// Per-source lock handles survive between transactions and close on process death.
fn recover(path: &Path, exe: &str) -> io::Result<Vec<Lease>> {
    if !path.try_exists()? {
        return Ok(vec![]);
    }
    let bytes = fs::read(path)?;
    let mut entries: Vec<Lease> = serde_json::from_slice(&bytes)
        .or_else(|_| serde_json::from_slice::<Lease>(&bytes).map(|v| vec![v]))?;
    let dir = path.parent().ok_or(Error::other("Invalid journal path"))?;
    let mut i = 0;
    while i < entries.len() {
        if let Some(key) = entries[i].key {
            match hold(dir, key) {
                Err(e) if e.raw_os_error() == Some(32) => {
                    i += 1;
                    continue;
                }
                Err(e) => return Err(e),
                Ok(_) => {}
            }
        }
        let mut expired = entries.remove(i);
        if !entries.is_empty() {
            expired.own_app = false;
        }
        let mut restored = false;
        for _ in 0..3 {
            if expired.restore(exe).is_ok() {
                restored = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        if !restored {
            return Err(Error::other("HidHide recovery pending"));
        }
        save(path, &entries)?;
    }
    Ok(entries)
}
pub fn run(key: Option<u64>) -> io::Result<()> {
    let dir = super::storage::directory().ok_or(Error::other("No settings directory"))?;
    fs::create_dir_all(&dir)?;
    let exe = std::env::current_exe()?;
    let exe = exe.to_str().ok_or(Error::other("Non-Unicode path"))?;
    let path = dir.join("visibility.json");
    let transaction = lock(&dir)?;
    let mut entries = recover(&path, exe)?;
    let Some(key) = key else { return Ok(()) };
    let mut choices = device::controllers()?.into_iter().filter(|c| {
        supported_source(c)
            && matches!(c.model, Model::DualSense | Model::DualShock4)
            && c.selection_id() == key
    });
    let c = choices.next().ok_or(Error::other("Source missing"))?;
    if choices.next().is_some()
        || c.location.is_none()
        || !valid_instance(&c.instance)
        || entries
            .iter()
            .any(|l| l.instance == c.instance || !l.owner.eq_ignore_ascii_case(exe))
    {
        return Err(Error::other("Ambiguous source"));
    }
    let lifetime = hold(&dir, key)?;
    check_mode()?;
    let registered = contains(&cli(&["--app-list"])?, "--app-reg", exe)?;
    let own_app = entries.first().map_or(!registered, |l| l.own_app);
    let lease = Lease {
        key: Some(key),
        owner: exe.into(),
        own_app,
        own_device: !contains(&cli(&["--dev-list"])?, "--dev-hide", &c.instance)?,
        instance: c.instance,
    };
    entries.push(lease);
    save(&path, &entries)?;
    let start = (|| -> io::Result<()> {
        let l = entries.last().ok_or(Error::other("Missing lease"))?;
        if !registered {
            cli(&["--app-reg", exe])?;
        }
        l.hide(exe)?;
        check_mode()?;
        if !device::controllers()?
            .iter()
            .any(|v| supported_source(v) && v.selection_id() == key && v.instance == l.instance)
        {
            return Err(Error::other("Source missing"));
        }
        io::stdout().write_all(b"OK\n")?;
        io::stdout().flush()
    })();
    drop(transaction);
    if start.is_ok() {
        let mut byte = [0];
        let _ = io::stdin().read(&mut byte);
    }
    let _transaction = lock(&dir)?;
    drop(lifetime);
    recover(&path, exe)?;
    start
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
#[test]
fn journal_scope() {
    assert!(valid_instance(r"HID\VID_054C&PID_09CC&MI_03\8&0&1"));
    assert!(valid_instance(r"HID\VID_054C&PID_05C4&MI_03\1&2"));
    assert!(!valid_instance(r"HID\VID_054C&PID_09CC&MI_01\8&0&1"));
    assert!(!valid_instance(r"HID\VID_054C&PID_09CC&MI_03\other\extra"));
    let dir = std::env::temp_dir().join(format!("polygon-lease-test-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("visibility.json");
    let entries = [1, 2].map(|n| Lease {
        key: Some(n),
        instance: format!("HID\\VID_054C&PID_09CC&MI_03\\8&0&{n}"),
        owner: "fixture".into(),
        own_app: false,
        own_device: false,
    });
    save(&path, &entries).unwrap();
    let held = hold(&dir, 2).unwrap();
    let remaining = recover(&path, "fixture").unwrap();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].key, Some(2));
    drop(held);
    assert!(recover(&path, "fixture").unwrap().is_empty());
    for n in [1, 2] {
        fs::remove_file(dir.join(format!("visibility-{n:016x}.lock"))).unwrap();
    }
    fs::remove_dir(dir).unwrap();
}
