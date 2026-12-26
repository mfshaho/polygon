//! Recover only the current executable's access to a cloaked physical input.
use polygon_probe::device::{self, Choice, Pad};
use std::{
    io::{self, Error},
    os::windows::process::CommandExt,
    process::Command,
};
const CLI: &str = r"C:\Program Files\Nefarius Software Solutions\HidHide\x64\HidHideCLI.exe";
pub(super) fn cli(args: &[&str]) -> io::Result<String> {
    let o = Command::new(CLI)
        .args(args)
        .creation_flags(0x08000000)
        .output()
        .map_err(|e| {
            Error::other(format!(
                "Cannot start HidHide CLI ({e}). Repair HidHide in Setup."
            ))
        })?;
    if !o.status.success() {
        return Err(Error::other(
            "HidHide CLI failed. Close HidHide Client and check the driver in Setup.",
        ));
    }
    String::from_utf8(o.stdout).map_err(|_| Error::other("Unsupported HidHide list encoding"))
}
pub(super) fn contains(list: &str, option: &str, value: &str) -> io::Result<bool> {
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

fn ensure(
    instances: &[&str],
    exe: &str,
    mut run: impl FnMut(&[&str]) -> io::Result<String>,
) -> io::Result<&'static str> {
    let state = run(&["--cloak-state", "--inv-state"])?;
    let has = |flag| state.lines().any(|v| v.trim() == flag);
    if has("--inv-on") {
        return Err(Error::other(
            "HidHide uses inverse mode. Review Applications in HidHide Client.",
        ));
    }
    if has("--cloak-off") {
        return Ok("Cloaking off. Enable device hiding in HidHide Client to use Hide.");
    }
    if !has("--cloak-on") || !has("--inv-off") {
        return Err(Error::other("Unknown HidHide mode. Check HidHide Client."));
    }
    let hidden = run(&["--dev-list"])?;
    let mut matched = false;
    for id in instances {
        matched |= contains(&hidden, "--dev-hide", id)?;
    }
    if !matched {
        return Ok("No connected controller is on the HidHide list.");
    }
    if contains(&run(&["--app-list"])?, "--app-reg", exe)? {
        return Ok("Polygon already has HidHide access.");
    }
    run(&["--app-reg", exe])?;
    if !contains(&run(&["--app-list"])?, "--app-reg", exe)? {
        return Err(Error::other(
            "HidHide did not retain Polygon. Add this copy under Applications.",
        ));
    }
    Ok("Added this copy of Polygon to HidHide Applications.")
}
fn check(ids: &[&str]) -> io::Result<&'static str> {
    let exe = std::env::current_exe()?;
    ensure(
        ids,
        exe.to_str()
            .ok_or(Error::other("Unsupported executable path"))?,
        cli,
    )
}
pub fn inspect() -> io::Result<&'static str> {
    let devices = device::controllers()
        .map_err(|e| Error::other(format!("USB scan failed ({e}). Reconnect your controller.")))?;
    let ids: Vec<_> = devices
        .iter()
        .filter(|c| polygon_probe::output::supported_source(c))
        .map(|c| c.instance.as_str())
        .collect();
    if ids.is_empty() {
        return Ok("Connect a supported USB controller and check again.");
    }
    check(&ids)
}
fn explain(e: Error) -> Error {
    match e.raw_os_error() {
        Some(5) => Error::other(
            "Windows denied controller access (5). Close other controller tools and retry.",
        ),
        Some(32) => {
            Error::other("Controller in use (32). Close apps with exclusive access and retry.")
        }
        Some(2 | 1167) => {
            Error::other("Controller disconnected. Reconnect the USB cable and scan again.")
        }
        _ => Error::other(format!(
            "Could not open the USB controller ({e}). Reconnect and retry."
        )),
    }
}
pub fn open(c: &Choice) -> io::Result<Pad> {
    match device::open_controller(c) {
        Err(e)
            if !cfg!(test)
                && e.raw_os_error() == Some(5)
                && polygon_probe::output::supported_source(c)
                && polygon_probe::service_state("HidHide").ok() == Some("running") =>
        {
            let status = check(&[&c.instance])
                .map_err(|e| Error::other(format!("Access denied (5).\n{e}")))?;
            device::open_controller(c)
                .map_err(|e| Error::other(format!("{status}\n{}", explain(e))))
        }
        r => r.map_err(explain),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn precise_repair_and_readback() {
        for (mode, device, registered, write) in [
            ("--cloak-on\n--inv-off", "pad", false, true),
            ("--cloak-on\n--inv-off", "pad", true, false),
            ("--cloak-on\n--inv-off", "pad2", false, false),
            ("--cloak-off\n--inv-off", "pad", false, false),
            ("--cloak-on\n--inv-on", "pad", false, false),
        ] {
            let mut writes = 0;
            let result = ensure(&["pad"], "polygon.exe", |args| {
                Ok(match args[0] {
                    "--cloak-state" => mode.into(),
                    "--dev-list" => format!("--dev-hide \"{device}\""),
                    "--app-list" if registered || writes > 0 => "--app-reg \"Polygon.exe\"".into(),
                    "--app-list" => String::new(),
                    "--app-reg" => {
                        assert_eq!(args[1], "polygon.exe");
                        writes += 1;
                        String::new()
                    }
                    _ => panic!(),
                })
            });
            assert_eq!(writes, usize::from(write));
            assert_eq!(result.is_err(), mode.contains("--inv-on"));
        }
    }
    #[test]
    fn failed_registration_is_not_success() {
        assert!(
            ensure(&["pad"], "polygon.exe", |a| Ok(match a[0] {
                "--cloak-state" => "--cloak-on\n--inv-off",
                "--dev-list" => "--dev-hide \"pad\"",
                _ => "",
            }
            .into()))
            .is_err()
        );
        assert!(
            explain(Error::from_raw_os_error(32))
                .to_string()
                .contains("exclusive")
        );
    }
}
