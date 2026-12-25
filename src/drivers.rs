//! Device-specific configuration properties and query-only SCM access.
use std::{
    io::{self, Error},
    ptr::null,
};
use windows_sys::Win32::{
    Devices::DeviceAndDriverInstallation::*, Foundation::ERROR_SERVICE_DOES_NOT_EXIST,
    System::Services::*,
};

pub fn property(node: u32, key: u32) -> io::Result<Vec<String>> {
    let mut data = [0u16; 4096];
    let mut bytes = size_of_val(&data) as u32;
    let mut kind = 0;
    // SAFETY: writable aligned buffer, byte count supplied in/out. Only CM reads.
    let code = unsafe {
        CM_Get_DevNode_Registry_PropertyW(
            node,
            key,
            &mut kind,
            data.as_mut_ptr().cast(),
            &mut bytes,
            0,
        )
    };
    if code == CR_NO_SUCH_VALUE {
        return Ok(Vec::new());
    }
    if code != CR_SUCCESS {
        return Err(Error::other(format!("CM status {code}")));
    }
    let words = data
        .get(..bytes as usize / 2)
        .ok_or(Error::other("property too large"))?;
    let multi = matches!(
        key,
        CM_DRP_LOWERFILTERS | CM_DRP_UPPERFILTERS | CM_DRP_LOCATION_PATHS
    );
    // REG_SZ=1 and REG_MULTI_SZ=7.
    if !bytes.is_multiple_of(2)
        || (multi && (kind != 7 || !words.ends_with(&[0, 0])))
        || (!multi && (kind != 1 || !words.ends_with(&[0])))
    {
        return Err(Error::other("unexpected property representation"));
    }
    words
        .split(|v| *v == 0)
        .filter(|v| !v.is_empty())
        .map(|s| String::from_utf16(s).map_err(Error::other))
        .collect()
}

struct Service(SC_HANDLE);
impl Drop for Service {
    fn drop(&mut self) {
        // SAFETY: unique handle from OpenServiceW or OpenSCManagerW.
        unsafe {
            CloseServiceHandle(self.0);
        }
    }
}
pub(crate) fn status() -> io::Result<&'static str> {
    service_state("hidusbf")
}
pub fn service_state(name: &str) -> io::Result<&'static str> {
    if name.contains('\0') {
        return Err(Error::other("invalid service name"));
    }
    let name: Vec<u16> = name.encode_utf16().chain([0]).collect();
    // SAFETY: local SCM, fixed NUL-terminated service name, query rights only.
    // Both valid handles are RAII-owned. Output buffer is one status record.
    unsafe {
        let manager = OpenSCManagerW(null(), null(), SC_MANAGER_CONNECT);
        if manager.is_null() {
            return Err(Error::last_os_error());
        }
        let manager = Service(manager);
        let handle = OpenServiceW(manager.0, name.as_ptr(), SERVICE_QUERY_STATUS);
        if handle.is_null() {
            let e = Error::last_os_error();
            if e.raw_os_error() == Some(ERROR_SERVICE_DOES_NOT_EXIST as i32) {
                return Ok("absent");
            }
            return Err(e);
        }
        let handle = Service(handle);
        let mut info = SERVICE_STATUS_PROCESS::default();
        let mut needed = 0;
        if QueryServiceStatusEx(
            handle.0,
            SC_STATUS_PROCESS_INFO,
            (&mut info as *mut SERVICE_STATUS_PROCESS).cast(),
            size_of_val(&info) as u32,
            &mut needed,
        ) == 0
        {
            return Err(Error::last_os_error());
        }
        Ok(match info.dwCurrentState {
            SERVICE_RUNNING => "running",
            SERVICE_STOPPED => "stopped",
            SERVICE_PAUSED => "paused",
            _ => "transitioning",
        })
    }
}

pub(crate) fn names(node: u32, key: u32) -> String {
    match property(node, key) {
        Ok(v) if v.is_empty() => "none".into(),
        Ok(v) => v.join(", ").escape_default().to_string(),
        Err(e) => format!("unknown ({e})"),
    }
}
pub fn describe(usb: u32, mi: u32, hid: u32) {
    for (name, node) in [
        ("USB parent", usb),
        ("USB interface", mi),
        ("HID collection", hid),
    ] {
        println!(
            "{name}: service={} lower={} upper={}",
            names(node, CM_DRP_SERVICE),
            names(node, CM_DRP_LOWERFILTERS),
            names(node, CM_DRP_UPPERFILTERS)
        );
    }
    match status() {
        Ok(s) => println!("hidusbf service (system-wide): {s}"),
        Err(e) => println!("hidusbf service: unknown ({e})"),
    }
    println!("Device filter registration and service state do not establish an active override.");
}
