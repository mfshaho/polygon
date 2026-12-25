//! USB 2 interrupt endpoint evidence. No device control surface.
use std::{
    io::{self, Error},
    mem::{offset_of, size_of},
};
use windows_sys::Win32::Devices::Usb::{
    DeviceConnected, USB_NODE_CONNECTION_INFORMATION_EX as Info, USB_PIPE_INFO,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Speed {
    Low,
    Full,
    High,
}
impl Speed {
    /// Windows interrupt scheduling buckets, in microseconds.
    pub fn period(self, b: u8) -> Option<u32> {
        if b == 0 {
            return None;
        }
        Some(match self {
            Self::Low => match b {
                1..=15 => 8000,
                16..=35 => 16000,
                _ => 32000,
            },
            Self::Full => 1000 * (1u32 << b.ilog2().min(5)),
            Self::High if b <= 16 => 125 * (1u32 << (b - 1).min(5)),
            Self::High => return None,
        })
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Endpoint {
    address: u8,
    packet: u16,
    interval: u8,
}
fn endpoint(b: &[u8], speed: Speed) -> io::Result<Endpoint> {
    if b.len() < 7
        || b[0] != 7
        || b[1] != 5
        || b[2] & 0xf0 != 0x80
        || b[2] & 15 == 0
        || b[3] & 3 != 3
        || speed.period(b[6]).is_none()
    {
        return Err(Error::other("invalid interrupt IN descriptor"));
    }
    let packet = u16::from_le_bytes([b[4], b[5]]);
    let max = match speed {
        Speed::Low => 8,
        Speed::Full => 64,
        Speed::High => 1024,
    };
    if !(1..=max).contains(&packet) {
        return Err(Error::other("invalid or unsupported packet size"));
    }
    Ok(Endpoint {
        address: b[2],
        packet,
        interval: b[6],
    })
}
fn configured(b: &[u8], active: u8, mi: u8, speed: Speed) -> io::Result<Endpoint> {
    if b.len() < 9
        || b[..2] != [9, 2]
        || b[5] != active
        || active == 0
        || b[4] == 0
        || usize::from(u16::from_le_bytes([b[2], b[3]])) != b.len()
    {
        return Err(Error::other("configuration mismatch"));
    }
    let mut rest = &b[9..];
    let mut selected = false;
    let mut seen = false;
    let mut remaining = 0u8;
    let mut result = None;
    while !rest.is_empty() {
        let n = usize::from(rest[0]);
        if n < 2 || n > rest.len() {
            return Err(Error::other("descriptor bounds"));
        }
        let (item, tail) = rest.split_at(n);
        match item[1] {
            4 if n >= 9 => {
                if remaining != 0 {
                    return Err(Error::other("missing endpoints"));
                }
                remaining = item[4];
                selected = item[2] == mi;
                if selected {
                    // Hub information does not identify the selected alternate.
                    if seen || item[3] != 0 || item[5] != 3 {
                        return Err(Error::other("ambiguous or non-HID interface"));
                    }
                    seen = true;
                }
            }
            5 if n >= 7 => {
                remaining = remaining
                    .checked_sub(1)
                    .ok_or(Error::other("extra endpoint"))?;
                if selected
                    && item[2] & 128 != 0
                    && item[3] & 3 == 3
                    && result.replace(endpoint(item, speed)?).is_some()
                {
                    return Err(Error::other("ambiguous endpoint"));
                }
            }
            2 | 4 | 5 => return Err(Error::other("unexpected descriptor")),
            _ => {}
        }
        rest = tail;
    }
    if remaining != 0 {
        return Err(Error::other("incomplete endpoint list"));
    }
    result.ok_or(Error::other("no matching interrupt IN"))
}
fn word(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes(b[i..i + 4].try_into().unwrap())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Target {
    pub vid: u16,
    pub pid: u16,
    pub mi: u8,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Evidence {
    pub port: u32,
    pub speed: Speed,
    pub config: u8,
    pub address: u8,
    pub packet: u16,
    pub advertised: u8,
    pub pipe: u8,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RateCheck {
    Unsupported,
    OutsideTarget,
    Disagreement,
    Consistent,
}

impl Evidence {
    pub fn is_dualsense_layout(self, target: Target) -> bool {
        !(target
            != (Target {
                vid: 0x054c,
                pid: 0x0ce6,
                mi: 3,
            })
            || self.config != 1
            || self.address != 0x84
            || self.packet != 64
            || self.speed != Speed::High
            || !(1..=255).contains(&self.port)
            || self.speed.period(self.advertised).is_none()
            || self.speed.period(self.pipe).is_none())
    }
    /// Compare the observed wired DualSense layout. Never authorizes a write.
    pub fn dualsense_1khz(self, target: Target, reports_hz: f64) -> RateCheck {
        if !self.is_dualsense_layout(target) || !reports_hz.is_finite() || reports_hz <= 0.0 {
            return RateCheck::Unsupported;
        }
        match (self.pipe == 4, (980.0..=1020.0).contains(&reports_hz)) {
            (true, true) => RateCheck::Consistent,
            (false, false) => RateCheck::OutsideTarget,
            _ => RateCheck::Disagreement,
        }
    }
    pub fn display(self) {
        println!(
            "Hub port {} | {:?} speed | configuration {} | interrupt IN 0x{:02X} | {} B",
            self.port, self.speed, self.config, self.address, self.packet
        );
        for (label, b) in [("Advertised", self.advertised), ("Open pipe", self.pipe)] {
            if let Some(us) = self.speed.period(b) {
                println!(
                    "{label}: bInterval={b}, {:.3} ms ({:.3} Hz nominal)",
                    us as f64 / 1000.,
                    1e6 / us as f64
                )
            }
        }
        if self.pipe != self.advertised {
            println!("Interval mismatch. Cause unverified.")
        }
    }
}

pub fn inspect(info: &[u8], config: &[u8], port: u32, target: Target) -> io::Result<Evidence> {
    let start = offset_of!(Info, PipeList);
    if info.len() < start
        || port == 0
        || word(info, 0) != port
        || word(info, offset_of!(Info, ConnectionStatus)) != DeviceConnected as u32
        || info[4..6] != [18, 1]
        || info[12..14] != target.vid.to_le_bytes()
        || info[14..16] != target.pid.to_le_bytes()
        || info[offset_of!(Info, DeviceIsHub)] != 0
    {
        return Err(Error::other(
            "hub response truncated, disconnected or wrong device",
        ));
    }
    if info[21] != 1 || u16::from_le_bytes([info[6], info[7]]) >= 0x300 {
        return Err(Error::other(
            "only single-configuration USB 2 or earlier supported",
        ));
    }
    let speed = match info[offset_of!(Info, Speed)] {
        0 => Speed::Low,
        1 => Speed::Full,
        2 => Speed::High,
        _ => return Err(Error::other("unsupported speed")),
    };
    let active = info[offset_of!(Info, CurrentConfigurationValue)];
    let ad = configured(config, active, target.mi, speed)?;
    let count = word(info, offset_of!(Info, NumberOfOpenPipes)) as usize;
    let stride = size_of::<USB_PIPE_INFO>();
    if count > (info.len() - start) / stride {
        return Err(Error::other("truncated pipes"));
    }
    let mut found = None;
    for p in info[start..].chunks_exact(stride).take(count) {
        if p[0] < 7 || p[1] != 5 {
            return Err(Error::other("unexpected pipe descriptor"));
        }
        if p[2] == ad.address {
            let candidate = endpoint(p, speed)?;
            if candidate.packet != ad.packet || found.replace(candidate.interval).is_some() {
                return Err(Error::other("inconsistent or ambiguous open pipe"));
            }
        }
    }
    Ok(Evidence {
        port,
        speed,
        config: active,
        address: ad.address,
        packet: ad.packet,
        advertised: ad.interval,
        pipe: found.ok_or(Error::other("configured IN pipe missing"))?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    const PAD: Target = Target {
        vid: 0x054c,
        pid: 0x0ce6,
        mi: 3,
    };
    const CONFIG: [u8; 25] = [
        9, 2, 25, 0, 1, 1, 0, 128, 50, 9, 4, 3, 0, 1, 3, 0, 0, 0, 7, 5, 132, 3, 64, 0, 6,
    ];
    fn info() -> Vec<u8> {
        let start = offset_of!(Info, PipeList);
        let mut b = vec![0; start + size_of::<USB_PIPE_INFO>()];
        b[0] = 3;
        b[4] = 18;
        b[5] = 1;
        b[12..16].copy_from_slice(&[76, 5, 230, 12]);
        b[21] = 1;
        b[offset_of!(Info, ConnectionStatus)] = 1;
        b[offset_of!(Info, CurrentConfigurationValue)] = 1;
        b[offset_of!(Info, Speed)] = 2;
        b[offset_of!(Info, NumberOfOpenPipes)] = 1;
        b[start..start + 7].copy_from_slice(&CONFIG[18..]);
        b
    }
    #[test]
    fn reject_broken_or_ambiguous_configs() {
        let mut b = CONFIG.to_vec();
        let parse = |data: &[u8]| configured(data, 1, 3, Speed::High);
        assert_eq!(parse(&b).unwrap().interval, 6);
        assert!(configured(&b, 2, 3, Speed::High).is_err());
        for n in 0..b.len() {
            assert!(parse(&b[..n]).is_err());
        }
        for (i, x) in [
            (9, 0),
            (11, 2),
            (12, 1),
            (13, 2),
            (14, 1),
            (18, 8),
            (20, 4),
            (20, 128),
            (21, 2),
            (22, 0),
            (24, 0),
            (24, 17),
        ] {
            let mut bad = CONFIG;
            bad[i] = x;
            assert!(parse(&bad).is_err())
        }
        b.extend_from_within(18..);
        b[2] = 32;
        b[13] = 2;
        assert!(parse(&b).is_err());
        b[25] = 0;
        assert!(parse(&b).is_err());
    }
    #[test]
    fn join_and_truncation() {
        let mut b = info();
        let check = |buf: &[u8]| inspect(buf, &CONFIG, 3, PAD);
        for n in 0..b.len() {
            assert!(check(&b[..n]).is_err())
        }
        assert_eq!(check(&b).unwrap().pipe, 6);
        let start = offset_of!(Info, PipeList);
        b[start + 6] = 4;
        let e = check(&b).unwrap();
        assert_eq!((e.advertised, e.pipe), (6, 4));
        for i in [
            0,
            12,
            14,
            offset_of!(Info, ConnectionStatus),
            start + 2,
            start + 4,
        ] {
            let mut bad = b.clone();
            bad[i] ^= 1;
            assert!(check(&bad).is_err());
        }
        b.extend_from_within(start..);
        b[offset_of!(Info, NumberOfOpenPipes)] = 2;
        assert!(check(&b).is_err());
    }
    #[test]
    fn windows_intervals() {
        assert_eq!(Speed::Full.period(7), Some(4000));
        assert_eq!(Speed::Low.period(1), Some(8000));
        assert_eq!(Speed::High.period(6), Some(4000));
        assert_eq!(Speed::High.period(1), Some(125));
        assert_eq!(Speed::Full.period(1), Some(1000));
        assert_eq!(Speed::High.period(0), None);
    }
}
