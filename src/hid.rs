use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Model {
    DualShock4,
    DualSense,
    DualSenseEdge,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Transport {
    Usb,
    Bluetooth,
}

impl Model {
    pub fn name(self) -> &'static str {
        match self {
            Self::DualShock4 => "DualShock 4",
            Self::DualSense => "DualSense",
            Self::DualSenseEdge => "DualSense Edge",
        }
    }
    pub fn sony(vid: u16, pid: u16) -> Option<Self> {
        if vid != 0x054c {
            return None;
        }
        match pid {
            0x05c4 | 0x09cc => Some(Self::DualShock4),
            0x0ce6 => Some(Self::DualSense),
            0x0df2 => Some(Self::DualSenseEdge),
            _ => None,
        }
    }
    /// Complete HID reports including report ID. No feature negotiation.
    pub fn axes(self, transport: Transport, data: &[u8]) -> Option<[u8; 4]> {
        use Transport::*;
        let offset = match (self, transport, *data.first()?, data.len()) {
            (_, Usb, 1, 64) | (_, Bluetooth, 1, 10) => 1,
            (Self::DualSense | Self::DualSenseEdge, Bluetooth, 1, 78) => 1,
            (Self::DualShock4, Bluetooth, 0x11, 78) => 3,
            (Self::DualSense | Self::DualSenseEdge, Bluetooth, 0x31, 78) => 2,
            _ => return None,
        };
        if offset > 1 && checksum(&data[..74]).to_le_bytes() != data[74..] {
            return None;
        }
        data[offset..offset + 4].try_into().ok()
    }
}
// Sony Bluetooth HID input framing includes transaction byte A1 in CRC-32.
fn checksum(data: &[u8]) -> u32 {
    let mut crc = u32::MAX;
    for b in std::iter::once(0xa1).chain(data.iter().copied()) {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = (crc >> 1) ^ ((0u32.wrapping_sub(crc & 1)) & 0xedb88320)
        }
    }
    !crc
}
#[test]
fn layouts() {
    for pid in [0x05c4, 0x09cc, 0x0ce6, 0x0df2] {
        let model = Model::sony(0x054c, pid).unwrap();
        let mut b = [0; 78];
        b[..5].copy_from_slice(&[1, 0, 127, 128, 255]);
        assert_eq!(
            model.axes(Transport::Usb, &b[..64]),
            Some([0, 127, 128, 255])
        );
        assert_eq!(
            model.axes(Transport::Bluetooth, &b[..10]),
            Some([0, 127, 128, 255])
        );
        assert_eq!(
            model.axes(Transport::Bluetooth, &b).is_some(),
            model != Model::DualShock4
        );
        let (id, i) = if model == Model::DualShock4 {
            (17, 3)
        } else {
            (49, 2)
        };
        b[0] = id;
        b[i..i + 4].copy_from_slice(&[1, 2, 3, 4]);
        let crc = checksum(&b[..74]);
        b[74..].copy_from_slice(&crc.to_le_bytes());
        assert_eq!(model.axes(Transport::Bluetooth, &b), Some([1, 2, 3, 4]));
        for end in 0..78 {
            assert!(model.axes(Transport::Bluetooth, &b[..end]).is_none())
        }
        b[3] ^= 1;
        assert!(model.axes(Transport::Bluetooth, &b).is_none());
        assert!(model.axes(Transport::Usb, &b[..64]).is_none());
    }
    assert!(Model::sony(0, 0x0ce6).is_none());
}
