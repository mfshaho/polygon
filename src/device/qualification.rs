//! Device-scoped Windows evidence. No authorization tokens or PnP changes.
use super::*;

pub const DUALSENSE: Target = Target {
    vid: 0x054c,
    pid: 0x0ce6,
    mi: 3,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Unknown,
    Changed,
    ExistingHidusbf,
    OtherFilters,
    Unfiltered,
}
impl Status {
    pub fn description(self) -> &'static str {
        match self {
            Self::Unknown => {
                "Cannot confirm the selected DualSense, its audio function or filter state."
            }
            Self::Changed => {
                "USB configuration changed during capture. Discard this result and rescan."
            }
            Self::ExistingHidusbf => {
                "Gamepad and audio started. HIDUSBF is registered on the shared USB parent."
            }
            Self::OtherFilters => {
                "Gamepad and audio started. Existing device filters prevent a safe change."
            }
            Self::Unfiltered => "Gamepad and audio started. No qualified rate driver is available.",
        }
    }
}

#[derive(PartialEq, Eq)]
struct Node {
    instance: String,
    service: Vec<String>,
    lower: Vec<String>,
    upper: Vec<String>,
}
impl Node {
    fn read(node: u32) -> io::Result<Self> {
        let (mut status, mut problem) = (0, 0);
        // SAFETY: borrowed local devnode and writable DWORD outputs for this call.
        let code = unsafe { CM_Get_DevNode_Status(&mut status, &mut problem, node, 0) };
        if code != CR_SUCCESS || status & (DN_STARTED | DN_HAS_PROBLEM) != DN_STARTED {
            return Err(Error::other("Device function missing or unhealthy"));
        }
        Ok(Self {
            instance: id(node)?,
            service: drivers::property(node, CM_DRP_SERVICE)?,
            lower: drivers::property(node, CM_DRP_LOWERFILTERS)?,
            upper: drivers::property(node, CM_DRP_UPPERFILTERS)?,
        })
    }
    fn uses(&self, name: &str) -> bool {
        matches!(self.service.as_slice(),[s] if s.eq_ignore_ascii_case(name))
    }
}

fn functions(usb: u32, hid: u32) -> io::Result<u32> {
    let mut node = 0;
    // SAFETY: CM only fills the output devnode, no ownership is transferred.
    let mut result = unsafe { CM_Get_Child(&mut node, usb, 0) };
    let mut audio = None;
    let mut gamepad = false;
    // Only the two known functions are allowed. Bound traversal during removal.
    for _ in 0..2 {
        if result != CR_SUCCESS || parent(node)? != usb {
            return Err(Error::other("Missing USB sibling"));
        }
        if node == hid && !gamepad {
            gamepad = true
        } else if audio.is_none() && id(node)?.starts_with("USB\\VID_054C&PID_0CE6&MI_00\\") {
            audio = Some(node)
        } else {
            return Err(Error::other("Unknown composite function"));
        }
        let previous = node;
        // SAFETY: previous is a copied devnode, node is a separate output.
        result = unsafe { CM_Get_Sibling(&mut node, previous, 0) };
    }
    if !gamepad || result != CR_NO_SUCH_DEVNODE {
        return Err(Error::other("Ambiguous USB topology"));
    }
    audio.ok_or(Error::other("Audio function unavailable"))
}

// Private identifiers and filter order are compared in memory only.
#[derive(PartialEq, Eq)]
pub struct Snapshot {
    nodes: [Node; 4],
    location: String,
    endpoint: Evidence,
}
impl Snapshot {
    pub fn parent_instance(&self) -> &str {
        &self.nodes[0].instance
    }

    /// Resolve the verified parent hub, then check port ownership on the returned handle.
    pub fn checked_hub(&self) -> io::Result<OwnedHandle> {
        if self.endpoint.port != 3 || self.compare(self) != Status::ExistingHidusbf {
            return Err(Error::other("Port outside test scope"));
        }
        let e = selected("054C:0CE6:03")?;
        if id(e.usb)? != self.parent_instance()
            || id(e.iface.node)? != self.nodes[3].instance
            || inspect(e.usb, e.target)? != self.endpoint
        {
            return Err(Error::other("Controller changed before restart"));
        }
        let hub = parent(e.usb)?;
        let iface = list(&GUID_DEVINTERFACE_USB_HUB)?
            .into_iter()
            .find(|i| i.node == hub)
            .ok_or(Error::other("USB hub disappeared"))?;
        let keys = drivers::property(e.usb, CM_DRP_DRIVER)?;
        let [driver] = keys.as_slice() else {
            return Err(Error::other("Ambiguous driver key"));
        };
        let handle = open(&iface, GENERIC_WRITE, 0)?;
        check_owner(&handle, self.endpoint.port, driver)?;
        Ok(handle)
    }

    pub fn matches_after_restart(&self, other: &Self) -> bool {
        self.nodes == other.nodes
            && self.location == other.location
            && Evidence {
                pipe: other.endpoint.pipe,
                ..self.endpoint
            } == other.endpoint
    }
    pub fn read(pad: &Pad) -> io::Result<Self> {
        let c = &pad.choice;
        if c.target != DUALSENSE || c.model != Model::DualSense {
            return Err(Error::other("DualSense only"));
        }
        let location = c.location.clone().ok_or(Error::other("No USB location"))?;
        let endpoint = pad.evidence.ok_or(Error::other("Missing USB evidence"))?;
        if !endpoint.is_dualsense_layout(c.target) {
            return Err(Error::other("Unsupported endpoint"));
        }
        let e = exact(c)?;
        if e.usb != pad.usb_node || e.mi == e.usb {
            return Err(Error::other("Parent changed"));
        }
        let audio = functions(e.usb, e.mi)?;
        let nodes = [
            Node::read(e.usb)?,
            Node::read(e.mi)?,
            Node::read(audio)?,
            Node::read(e.iface.node)?,
        ];
        if !nodes[0].uses("usbccgp")
            || !nodes[1].uses("HidUsb")
            || !nodes[2].uses("usbaudio")
            || nodes[3].instance != pad.instance
            || !c.matches(&e)
            || inspect(e.usb, e.target)? != endpoint
        {
            return Err(Error::other("Unexpected controller stack"));
        }
        Ok(Self {
            nodes,
            location,
            endpoint,
        })
    }
    pub fn compare(&self, other: &Self) -> Status {
        if self != other {
            return Status::Changed;
        }
        let [parent, rest @ ..] = &self.nodes;
        if !parent.upper.is_empty()
            || rest
                .iter()
                .any(|n| !n.lower.is_empty() || !n.upper.is_empty())
        {
            return Status::OtherFilters;
        }
        match parent.lower.as_slice() {
            [] => Status::Unfiltered,
            [s] if s.eq_ignore_ascii_case("hidusbf") => Status::ExistingHidusbf,
            _ => Status::OtherFilters,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> Snapshot {
        let mut nodes = std::array::from_fn(|i| Node {
            instance: i.to_string(),
            service: vec![],
            lower: vec![],
            upper: vec![],
        });
        nodes[0].lower.push("HIDUSBF".into());
        Snapshot {
            nodes,
            location: "test".into(),
            endpoint: Evidence {
                port: 3,
                speed: usb::Speed::High,
                config: 1,
                address: 0x84,
                packet: 64,
                advertised: 6,
                pipe: 4,
            },
        }
    }
    #[test]
    fn detect_changes() {
        let first = fixture();
        assert_eq!(first.compare(&fixture()), Status::ExistingHidusbf);
        let mut second = fixture();
        second.nodes[2].instance.push('x');
        assert_eq!(first.compare(&second), Status::Changed);
        let mut second = fixture();
        second.location.push('x');
        assert_eq!(first.compare(&second), Status::Changed);
        let mut second = fixture();
        second.endpoint.pipe = 6;
        assert_eq!(first.compare(&second), Status::Changed);
        let mut second = fixture();
        second.nodes[0].lower.clear();
        assert_eq!(first.compare(&second), Status::Changed);
        assert_eq!(second.compare(&second), Status::Unfiltered);
        second.nodes[1].upper.push("another".into());
        assert_eq!(second.compare(&second), Status::OtherFilters);
    }
    #[test]
    fn reject_unrelated_devices() {
        let e = fixture().endpoint;
        for pid in [0x05c4, 0x09cc, 0x0df2] {
            assert!(!e.is_dualsense_layout(Target { pid, ..DUALSENSE }));
        }
        assert!(!Evidence { address: 0x83, ..e }.is_dualsense_layout(DUALSENSE));
    }
}
