use std::{
    io::{self, Error},
    mem::{offset_of, size_of},
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    ptr::{null, null_mut},
};
use windows_sys::{
    Win32::{
        Devices::{DeviceAndDriverInstallation::*, HumanInterfaceDevice::*, Usb::*},
        Foundation::*,
        Storage::FileSystem::*,
        System::IO::DeviceIoControl,
    },
    core::GUID,
};

pub mod qualification;
struct Set(HDEVINFO);
impl Drop for Set {
    fn drop(&mut self) {
        // SAFETY: sole owner of a successful SetupDiGetClassDevsW result.
        unsafe {
            SetupDiDestroyDeviceInfoList(self.0);
        }
    }
}
struct Interface {
    node: u32,
    path: Vec<u16>,
}
fn list(class: &GUID) -> io::Result<Vec<Interface>> {
    // SAFETY: structures have SDK sizes, detail buffer aligned to 8 and bounded.
    unsafe {
        let raw = SetupDiGetClassDevsW(
            class,
            null(),
            null_mut(),
            DIGCF_DEVICEINTERFACE | DIGCF_PRESENT,
        );
        if raw == -1 {
            return Err(Error::last_os_error());
        }
        let set = Set(raw);
        let mut out = Vec::new();
        for index in 0.. {
            let mut iface = SP_DEVICE_INTERFACE_DATA {
                cbSize: size_of::<SP_DEVICE_INTERFACE_DATA>() as _,
                ..Default::default()
            };
            if SetupDiEnumDeviceInterfaces(set.0, null(), class, index, &mut iface) == 0 {
                if GetLastError() == ERROR_NO_MORE_ITEMS {
                    break;
                }
                return Err(Error::last_os_error());
            }
            let mut dev = SP_DEVINFO_DATA {
                cbSize: size_of::<SP_DEVINFO_DATA>() as _,
                ..Default::default()
            };
            let mut buf = [0u64; 1024];
            let detail = buf.as_mut_ptr().cast::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>();
            (*detail).cbSize = size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as _;
            if SetupDiGetDeviceInterfaceDetailW(set.0, &iface, detail, 8192, null_mut(), &mut dev)
                == 0
            {
                return Err(Error::last_os_error());
            }
            let units = std::slice::from_raw_parts(buf.as_ptr().cast::<u16>(), 4096);
            let start = offset_of!(SP_DEVICE_INTERFACE_DETAIL_DATA_W, DevicePath) / 2;
            let end = units[start..]
                .iter()
                .position(|c| *c == 0)
                .ok_or(Error::other("path length"))?;
            out.push(Interface {
                node: dev.DevInst,
                path: units[start..=start + end].to_vec(),
            });
        }
        Ok(out)
    }
}
fn parent(node: u32) -> io::Result<u32> {
    let mut p = 0;
    // SAFETY: CM writes one DEVINST.
    if unsafe { CM_Get_Parent(&mut p, node, 0) } != CR_SUCCESS {
        return Err(Error::other("missing parent"));
    }
    Ok(p)
}
fn id(node: u32) -> io::Result<String> {
    let mut buf = [0; 256];
    // SAFETY: buffer length in wide characters.
    if unsafe { CM_Get_Device_IDW(node, buf.as_mut_ptr(), 256, 0) } != CR_SUCCESS {
        return Err(Error::other("missing id"));
    }
    Ok(String::from_utf16_lossy(&buf)
        .trim_end_matches(char::from(0))
        .to_ascii_uppercase())
}
fn open(iface: &Interface, access: u32, flags: u32) -> io::Result<OwnedHandle> {
    // SAFETY: path is NUL terminated, only valid handles transfer ownership.
    unsafe {
        let h = CreateFileW(
            iface.path.as_ptr(),
            access,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            null(),
            OPEN_EXISTING,
            flags,
            null_mut(),
        );
        if h == INVALID_HANDLE_VALUE {
            return Err(Error::last_os_error());
        }
        Ok(OwnedHandle::from_raw_handle(h))
    }
}
fn stable_key(node: u32, pid: u16) -> Option<String> {
    let mut bits = 0u32;
    let mut len = 4;
    // SAFETY: CM_DRP_CAPABILITIES writes at most the supplied DWORD.
    let ret = unsafe {
        CM_Get_DevNode_Registry_PropertyW(
            node,
            CM_DRP_CAPABILITIES,
            null_mut(),
            (&mut bits as *mut u32).cast(),
            &mut len,
            0,
        )
    };
    if ret != CR_SUCCESS || len != 4 || bits & CM_DEVCAP_UNIQUEID == 0 {
        return None;
    }
    let full = id(node).ok()?;
    let short = full.trim_end_matches('\0').rsplit('\\').next()?;
    if short.is_empty() || short.contains('&') {
        return None;
    }
    Some(format!("usb-054c-{pid:04x}-{short}"))
}

use crate::hid::Model;
use crate::{
    drivers,
    usb::{self, Evidence, Target},
};
struct Entry {
    iface: Interface,
    mi: u32,
    usb: u32,
    target: Target,
}
fn ids(s: &str) -> Option<(u16, u16)> {
    let mut parts = s.split('\\').nth(1)?.split('&');
    let vid = parts.next()?.strip_prefix("VID_")?;
    let pid = parts.next()?.strip_prefix("PID_")?;
    if vid.len() != 4 || pid.len() != 4 {
        return None;
    }
    Some((
        u16::from_str_radix(vid, 16).ok()?,
        u16::from_str_radix(pid, 16).ok()?,
    ))
}
fn resolve(iface: Interface) -> Option<Entry> {
    let collection = id(iface.node).ok()?;
    let mi = parent(iface.node).ok()?;
    let function = id(mi).ok()?;
    if !function.starts_with("USB\\") {
        return None;
    }
    let (vid, pid) = ids(&function)?;
    if ids(&collection) != Some((vid, pid)) {
        return None;
    }
    let prefix = format!("USB\\VID_{vid:04X}&PID_{pid:04X}");
    let body = function.split('\\').nth(1)?;
    let (usb, number) = if let Some(hex) = body.split('&').find_map(|s| s.strip_prefix("MI_")) {
        let number = u8::from_str_radix(hex, 16).ok()?;
        let p = parent(mi).ok()?;
        if !id(p).ok()?.starts_with(&format!("{prefix}\\"))
            || !function.starts_with(&format!("{prefix}&MI_{number:02X}\\"))
        {
            return None;
        }
        (p, number)
    } else {
        if !function.starts_with(&format!("{prefix}\\")) {
            return None;
        }
        (mi, 0)
    };
    Some(Entry {
        iface,
        mi,
        usb,
        target: Target {
            vid,
            pid,
            mi: number,
        },
    })
}
fn collections() -> io::Result<Vec<Entry>> {
    let mut guid = GUID::default();
    // SAFETY: writable class GUID.
    unsafe { HidD_GetHidGuid(&mut guid) };
    Ok(list(&guid)?.into_iter().filter_map(resolve).collect())
}
fn label(t: Target) -> String {
    format!("{:04X}:{:04X}:{:02X}", t.vid, t.pid, t.mi)
}
pub fn inventory() -> io::Result<()> {
    let rows = inventory_rows()?;
    println!("USB-backed HID collections: {} (metadata only)", rows.len());
    for s in rows {
        println!("{s}")
    }
    Ok(())
}
pub fn inventory_rows() -> io::Result<Vec<String>> {
    let entries = collections()?;
    let mut rows = Vec::new();
    for e in entries {
        let t = e.target;
        let name = drivers::property(e.iface.node, CM_DRP_DEVICEDESC)
            .ok()
            .and_then(|v| v.into_iter().next())
            .unwrap_or_else(|| "unknown".to_owned());
        let model = Model::sony(t.vid, t.pid).map_or_else(|| "".to_owned(), |m| format!(" {m:?}"));
        rows.push(format!("{}{} {}", label(t), model, name.escape_debug()));
    }
    Ok(rows)
}
fn selected(key: &str) -> io::Result<Entry> {
    let mut entries = collections()?
        .into_iter()
        .filter(|e| label(e.target).eq_ignore_ascii_case(key));
    let entry = entries
        .next()
        .ok_or(Error::other("USB HID selection absent; check --usb"))?;
    if entries.next().is_some() {
        return Err(Error::other("ambiguous USB HID selection"));
    }
    if Model::sony(entry.target.vid, entry.target.pid).is_none() {
        return Err(Error::other(
            "endpoint inspection limited to known PlayStation models",
        ));
    }
    Ok(entry)
}
fn evidence(entry: &Entry) -> io::Result<Evidence> {
    drivers::describe(entry.usb, entry.mi, entry.iface.node);
    let e = inspect(entry.usb, entry.target)?;
    e.display();
    Ok(e)
}
pub fn details(key: &str) -> io::Result<()> {
    let entry = selected(key)?;
    evidence(&entry)?;
    Ok(())
}
#[derive(Clone, PartialEq, Eq)]
pub struct Choice {
    pub instance: String,
    pub location: Option<String>,
    pub model: Model,
    pub target: Target,
}
impl Choice {
    /// Only a stale selection check. The helper independently identifies the device.
    pub fn selection_id(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::hash::DefaultHasher::new();
        (&self.instance, &self.location).hash(&mut h);
        h.finish()
    }
    pub fn title(&self) -> String {
        let path = self.location.as_deref().unwrap_or("Location unavailable");
        format!(
            "{}  /  {:04X}  /  {}",
            self.model.name(),
            self.target.pid,
            path
        )
    }
    fn matches(&self, e: &Entry) -> bool {
        self.target == e.target
            && id(e.iface.node).as_ref().ok() == Some(&self.instance)
            && location(e.usb) == self.location
    }
}
fn location(node: u32) -> Option<String> {
    drivers::property(node, CM_DRP_LOCATION_PATHS)
        .ok()?
        .into_iter()
        .find(|s| s.contains("#USB("))
}
fn choice(entry: &Entry) -> Option<Choice> {
    let target = entry.target;
    // Polygon's standalone virtual DualSense must never become a capture source.
    if target.pid == 0x0ce6 && target.mi != 3 {
        return None;
    }
    let model = Model::sony(target.vid, target.pid)?;
    let instance = id(entry.iface.node).ok()?;
    if !instance.starts_with("HID\\") || ids(&instance) != Some((target.vid, target.pid)) {
        return None;
    }
    Some(Choice {
        target,
        model,
        instance,
        location: location(entry.usb),
    })
}
pub fn controllers() -> io::Result<Vec<Choice>> {
    let mut list: Vec<_> = collections()?.iter().filter_map(choice).collect();
    list.sort_by_key(Choice::title);
    Ok(list)
}
pub struct Pad {
    pub choice: Choice,
    pub pad: OwnedHandle,
    pub instance: String,
    pub key: Option<String>,
    pub evidence: Option<Evidence>,
    pub lower_filters: String,
    pub service: String,
    usb_node: u32,
}
impl Pad {
    pub fn confirm(&self) -> io::Result<Evidence> {
        let e = self
            .evidence
            .ok_or(Error::other("initial endpoint evidence unavailable"))?;
        let current = exact(&self.choice)?;
        if current.usb != self.usb_node
            || id(current.iface.node)? != self.instance
            || inspect(current.usb, current.target)? != e
        {
            return Err(Error::other(
                "device or endpoint changed during measurement; comparison discarded",
            ));
        }
        Ok(e)
    }
}
fn exact(candidate: &Choice) -> io::Result<Entry> {
    let mut entries = collections()?.into_iter().filter(|e| candidate.matches(e));
    let e = entries
        .next()
        .ok_or(Error::other("Controller changed. Scan USB again."))?;
    if entries.next().is_some() || choice(&e).as_ref() != Some(candidate) {
        return Err(Error::other("Ambiguous USB controller"));
    }
    Ok(e)
}
pub fn identify_key(key: &str) -> io::Result<Pad> {
    let entry = selected(key)?;
    open_controller(&choice(&entry).ok_or(Error::other("Invalid controller"))?)
}
pub fn identify() -> io::Result<Pad> {
    let choices = controllers()?;
    match choices.as_slice() {
        [c] => open_controller(c),
        [] => Err(Error::other("No supported USB controller detected")),
        _ => Err(Error::other(
            "Multiple controllers. Select a USB port in Polygon.",
        )),
    }
}
pub fn open_controller(c: &Choice) -> io::Result<Pad> {
    let entry = exact(c)?;
    let instance = c.instance.clone();
    let pad = open(&entry.iface, GENERIC_READ, FILE_FLAG_OVERLAPPED)?;
    let mut caps = HIDP_CAPS::default();
    let mut data = 0;
    // SAFETY: handle stays open, preparsed data freed once after parsing.
    unsafe {
        if !HidD_GetPreparsedData(pad.as_raw_handle(), &mut data) {
            return Err(Error::last_os_error());
        }
        let status = HidP_GetCaps(data, &mut caps);
        HidD_FreePreparsedData(data);
        if status != HIDP_STATUS_SUCCESS {
            return Err(Error::other("HID caps failed"));
        }
    }
    if (caps.UsagePage, caps.Usage, caps.InputReportByteLength) != (1, 5, 64) {
        return Err(Error::other("unexpected collection"));
    }
    println!(
        "{} USB {} | gamepad usage 1:5 | 64 B",
        label(c.target),
        c.model.name()
    );
    let evidence = evidence(&entry)
        .inspect_err(|e| eprintln!("USB evidence unavailable: {e}"))
        .ok();
    if id(entry.iface.node)? != instance {
        return Err(Error::other("stale collection"));
    }
    let key = stable_key(entry.usb, c.target.pid);
    println!("Unique USB identity available: {}", key.is_some());
    Ok(Pad {
        choice: c.clone(),
        pad,
        instance,
        key,
        evidence,
        usb_node: entry.usb,
        lower_filters: drivers::names(entry.usb, CM_DRP_LOWERFILTERS),
        service: drivers::status().unwrap_or("unknown").to_owned(),
    })
}

fn query<'a>(file: &OwnedHandle, code: u32, buf: &'a mut [u8]) -> io::Result<&'a [u8]> {
    let p = buf.as_mut_ptr().cast();
    let n = buf.len() as u32;
    let mut len = 0;
    // SAFETY: synchronous buffered query, same initialized slice for in/out.
    if unsafe { DeviceIoControl(file.as_raw_handle(), code, p, n, p, n, &mut len, null_mut()) } == 0
    {
        return Err(Error::last_os_error());
    }
    buf.get(..len as usize)
        .ok_or(Error::other("oversized hub response"))
}
fn check_owner(file: &OwnedHandle, port: u32, driver: &str) -> io::Result<()> {
    let mut buf = [0u8; 4096];
    buf[..4].copy_from_slice(&port.to_le_bytes());
    let b = query(file, IOCTL_USB_GET_NODE_CONNECTION_DRIVERKEY_NAME, &mut buf)?;
    if b.len() < 10 || b[..4] != port.to_le_bytes() {
        return Err(Error::other("driver key response"));
    }
    let end = u32::from_le_bytes(b[4..8].try_into().unwrap()) as usize;
    if end < 10 || end > b.len() || !end.is_multiple_of(2) {
        return Err(Error::other("driver key length"));
    }
    let units: Vec<u16> = b[8..end]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|v| u16::from_le_bytes([v[0], v[1]]))
        .collect();
    if units.last() != Some(&0)
        || !String::from_utf16_lossy(&units)
            .trim_end_matches('\0')
            .eq_ignore_ascii_case(driver)
    {
        return Err(Error::other("hub port owner mismatch"));
    }
    Ok(())
}
fn inspect(node: u32, target: Target) -> io::Result<Evidence> {
    let hub = parent(node)?;
    let iface = list(&GUID_DEVINTERFACE_USB_HUB)?
        .into_iter()
        .find(|i| i.node == hub)
        .ok_or(Error::other("hub missing"))?;
    let mut port = 0u32;
    let mut size = 4;
    // SAFETY: writable DWORD with byte count supplied to CM.
    let code = unsafe {
        CM_Get_DevNode_Registry_PropertyW(
            node,
            CM_DRP_ADDRESS,
            null_mut(),
            (&mut port as *mut u32).cast(),
            &mut size,
            0,
        )
    };
    if code != CR_SUCCESS || size != 4 || !(1..=255).contains(&port) {
        return Err(Error::other("port unavailable"));
    }
    let keys = drivers::property(node, CM_DRP_DRIVER)?;
    let [driver] = keys.as_slice() else {
        return Err(Error::other("no unique device driver key"));
    };
    let file = open(&iface, 0, 0)?;
    check_owner(&file, port, driver)?;
    let mut buf = [0u8; 4096];
    buf[..4].copy_from_slice(&port.to_le_bytes());
    let info = query(
        &file,
        IOCTL_USB_GET_NODE_CONNECTION_INFORMATION_EX,
        &mut buf,
    )?;
    // Standard device-to-host GET_DESCRIPTOR for configuration index zero.
    let mut req = [0u8; 4108];
    req[..4].copy_from_slice(&port.to_le_bytes());
    req[4..12].copy_from_slice(&[0x80, 6, 0, 2, 0, 0, 0, 16]);
    let response = query(
        &file,
        IOCTL_USB_GET_DESCRIPTOR_FROM_NODE_CONNECTION,
        &mut req,
    )?;
    let config = response
        .get(12..)
        .ok_or(Error::other("configuration length"))?;
    check_owner(&file, port, driver)?;
    usb::inspect(info, config, port, target)
}
#[test]
fn parse_vid_pid() {
    assert_eq!(
        ids(r"USB\VID_054C&PID_0CE6&MI_03\dummy"),
        Some((0x054c, 0x0ce6))
    );
    assert!(ids(r"HID\VID_054C&PID_0CE60").is_none())
}

#[cfg(test)]
pub(crate) fn polygon_virtual(write: bool) -> io::Result<OwnedHandle> {
    for entry in collections()? {
        if entry.target
            != (Target {
                vid: 0x054c,
                pid: 0x0ce6,
                mi: 0,
            })
        {
            continue;
        }
        let h = open(
            &entry.iface,
            GENERIC_READ | if write { GENERIC_WRITE } else { 0 },
            FILE_FLAG_OVERLAPPED,
        )?;
        let mut name = [0u16; 128];
        // SAFETY: valid HID handle and bounded wide output buffer.
        if unsafe {
            HidD_GetProductString(
                h.as_raw_handle(),
                name.as_mut_ptr().cast(),
                size_of_val(&name) as u32,
            )
        } && String::from_utf16_lossy(&name).trim_end_matches('\0') == "Polygon DualSense"
        {
            return Ok(h);
        }
    }
    Err(Error::other("Virtual collection absent"))
}

pub(crate) fn feedback_handle(pad: &Pad) -> io::Result<OwnedHandle> {
    if pad.choice.target != qualification::DUALSENSE || pad.confirm()?.port != 3 {
        return Err(Error::other("Feedback requires port 3 DualSense"));
    }
    let e = exact(&pad.choice)?;
    let h = open(&e.iface, GENERIC_WRITE, FILE_FLAG_OVERLAPPED)?;
    if id(e.iface.node)? != pad.instance || e.usb != pad.usb_node {
        return Err(Error::other("Feedback target changed"));
    }
    Ok(h)
}

/// Locate only the composite test target, never the physical MI_03 source.
pub fn virtual_audio_choice() -> io::Result<Choice> {
    let target = Target {
        vid: 0x054c,
        pid: 0x0ce6,
        mi: 2,
    };
    let mut entries = collections()?.into_iter().filter(|e| e.target == target);
    let e = entries.next().ok_or(Error::other("Virtual HID missing"))?;
    if entries.next().is_some() {
        return Err(Error::other("Multiple virtual targets"));
    }
    let file = open(&e.iface, 0, 0)?;
    let mut name = [0u16; 128];
    // SAFETY: collection is open, sized buffer valid until the synchronous call returns.
    if !unsafe {
        HidD_GetProductString(
            file.as_raw_handle(),
            name.as_mut_ptr().cast(),
            size_of_val(&name) as u32,
        )
    } || String::from_utf16_lossy(&name).trim_end_matches('\0') != "Polygon DualSense"
    {
        return Err(Error::other("Virtual product mismatch"));
    }
    Ok(Choice {
        target,
        model: Model::DualSense,
        instance: id(e.iface.node)?,
        location: location(e.usb),
    })
}
