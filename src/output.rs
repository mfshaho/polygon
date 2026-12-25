//! Local virtual DualSense. Only the installed USB/IP client imports this session.
use crate::{
    device::{
        self, Choice,
        qualification::{DUALSENSE, Snapshot},
    },
    stick::Pair,
    stream,
};
use std::{
    io::{self, Error, ErrorKind, Read, Write},
    net::{TcpListener, TcpStream},
    os::windows::process::CommandExt,
    process::Command,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, Receiver},
    },
    time::{Duration, Instant},
};
use windows_sys::Win32::Security::Cryptography::{
    BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom,
};

const CLIENT: &str = r"C:\Program Files\USBip\usbip.exe";
const DEVICE: [u8; 18] = [
    18, 1, 0, 2, 0, 0, 0, 64, 0x4c, 5, 0xe6, 0x0c, 0, 1, 1, 2, 0, 1,
];
// Six axes, a sequence byte, hat, 15 buttons, 13 vendor bits and the sensor/touch block.
// Standalone USB HID, no USB Audio interface.
const REPORT: &[u8] = &[
    5, 1, 9, 5, 0xa1, 1, 0x85, 1, 9, 0x30, 9, 0x31, 9, 0x32, 9, 0x35, 9, 0x33, 9, 0x34, 0x15, 0,
    0x26, 255, 0, 0x75, 8, 0x95, 6, 0x81, 2, 6, 0, 255, 9, 0x20, 0x95, 1, 0x81, 2, 5, 1, 9, 0x39,
    0x25, 7, 0x35, 0, 0x46, 0x3b, 1, 0x65, 0x14, 0x75, 4, 0x81, 0x42, 0x65, 0, 0x45, 0, 5, 9, 0x19,
    1, 0x29, 15, 0x25, 1, 0x75, 1, 0x95, 15, 0x81, 2, 6, 0, 255, 9, 0x21, 0x95, 13, 0x81, 2, 9,
    0x22, 0x26, 255, 0, 0x75, 8, 0x95, 52, 0x81, 2, 0x85, 2, 9, 0x23, 0x95, 47, 0x91, 2, 0x85, 5,
    9, 0x33, 0x95, 40, 0xb1, 2, 0x85, 9, 9, 0x24, 0x95, 19, 0xb1, 2, 0x85, 32, 9, 0x26, 0x95, 63,
    0xb1, 2, 0xc0,
];
const CONFIG: [u8; 41] = [
    9,
    2,
    41,
    0,
    1,
    1,
    0,
    0x80,
    50,
    9,
    4,
    0,
    0,
    2,
    3,
    0,
    0,
    0,
    9,
    33,
    17,
    1,
    0,
    1,
    34,
    REPORT.len() as u8,
    0,
    7,
    5,
    0x84,
    3,
    64,
    0,
    4,
    7,
    5,
    3,
    3,
    64,
    0,
    4,
];
fn tuned(mut b: [u8; 64], pair: &Pair) -> [u8; 64] {
    let points = pair.apply([b[1], b[2], b[3], b[4]]);
    for (byte, x) in b[1..5].iter_mut().zip(points.into_iter().flatten()) {
        *byte = ((x + 1.) * 127.5).round() as u8;
    }
    b
}
#[derive(Default)]
pub struct Status {
    audio: std::sync::OnceLock<mpsc::SyncSender<crate::audio::Block>>,
    pub audio_ready: AtomicBool,
    pub rendered: AtomicU64,
    latest: AtomicU64,
    pub hidden: AtomicBool,
    pub light_failed: AtomicBool,
    streaming: AtomicBool,
    pub startup: AtomicU64,
    pub relayed: AtomicU64,
    pub resets: AtomicU64,
    writer: std::sync::OnceLock<mpsc::SyncSender<[u8; 48]>>,
    pub stop: AtomicBool,
    pub delivered: AtomicU64,
    pub feedback: AtomicU64,
    pub triggers: AtomicU64,
    pub skipped: AtomicU64,
}
impl Status {
    pub fn feedback_enabled(&self) -> bool {
        self.writer.get().is_some() && !self.stopped()
    }
    pub fn enable_audio(&self) -> io::Result<Receiver<crate::audio::Block>> {
        let (tx, rx) = mpsc::sync_channel(12);
        self.audio
            .set(tx)
            .map_err(|_| Error::other("Audio already active"))?;
        Ok(rx)
    }
    fn publish(&self, b: &[u8; 64]) {
        let bits = u32::from_le_bytes([b[1], b[2], b[3], b[4]]);
        self.latest
            .store((1 << 32) | u64::from(bits), Ordering::Release);
    }
    pub fn axes(&self) -> Option<[u8; 4]> {
        let bits = self.latest.load(Ordering::Acquire);
        (bits != 0).then_some((bits as u32).to_le_bytes())
    }
    pub fn cancel(&self) {
        self.stop.store(true, Ordering::Release)
    }
    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Acquire)
    }
    fn output(&self, out: &[u8]) {
        if out.len() == 48 && out[0] == 2 {
            self.feedback.fetch_add(1, Ordering::Relaxed);
            if out[1] & 12 != 0 {
                self.triggers.fetch_add(1, Ordering::Relaxed);
            }
            if let Some(tx) = self.writer.get()
                && let Some(packet) = filtered(out)
                && tx.try_send(packet).is_err()
            {
                self.cancel();
            }
        }
    }
}
fn string(s: &str) -> Vec<u8> {
    let mut v = vec![2 + 2 * s.len() as u8, 3];
    for b in s.bytes() {
        v.extend_from_slice(&[b, 0]);
    }
    v
}
struct Features {
    cal: [u8; 41],
    fw: [u8; 64],
    identity: [u8; 20],
}
impl Features {
    fn read(pad: &device::Pad) -> io::Result<Self> {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Devices::HumanInterfaceDevice::HidD_GetFeature;
        let mut f = Self {
            cal: [0; 41],
            fw: [0; 64],
            identity: [0; 20],
        };
        for (id, buf) in [(5, &mut f.cal[..]), (32, &mut f.fw[..])] {
            buf[0] = id;
            // SAFETY: read-only HID feature query, fixed lengths and live gamepad handle.
            if !unsafe {
                HidD_GetFeature(
                    pad.pad.as_raw_handle(),
                    buf.as_mut_ptr().cast(),
                    buf.len() as u32,
                )
            } {
                return Err(Error::last_os_error());
            }
            if buf[0] != id {
                return Err(Error::other("Unexpected feature report"));
            }
        }
        // Local synthetic address. Never expose the physical pairing address.
        f.identity[..7].copy_from_slice(&[9, 1, 0, 0x50, 0x4c, 0x59, 2]);
        Ok(f)
    }
    fn control(&self, s: &[u8]) -> Option<Vec<u8>> {
        let data: &[u8] = match s {
            [0x80, 6, 0, 1, ..] => &DEVICE,
            [0x80, 6, 0, 2, ..] => &CONFIG,
            [0x80, 6, 0, 3, ..] => &[4, 3, 9, 4],
            [0x80, 6, 1, 3, ..] => return Some(string("Polygon")),
            [0x80, 6, 2, 3, ..] => return Some(string("Polygon DualSense")),
            [0x81, 6, 0, 0x21, ..] => &CONFIG[18..27],
            [0x81, 6, 0, 0x22, ..] => REPORT,
            [0xa1, 1, 5, 3, ..] => &self.cal,
            [0xa1, 1, 9, 3, ..] => &self.identity,
            [0xa1, 1, 32, 3, ..] => &self.fw,
            [0x80, 8, ..] => &[1],
            [0x81, 10, ..] => &[0],
            [0x80..=0x82, 0, ..] => &[0, 0],
            [0, 5 | 9, ..] | [1, 11, ..] | [0x21, 9..=11, ..] | [2, 1, ..] => &[],
            _ => return None,
        };
        Some(data.to_vec())
    }
}
fn invalid() -> Error {
    Error::other("Unexpected USB/IP message")
}
fn word(h: &[u8; 48], i: usize) -> u32 {
    u32::from_be_bytes([h[i], h[i + 1], h[i + 2], h[i + 3]])
}
fn serve(
    mut sock: TcpStream,
    bus: &str,
    features: &Features,
    rx: Receiver<[u8; 64]>,
    status: &Status,
) -> io::Result<()> {
    sock.set_nonblocking(false)?;
    sock.set_nodelay(true)?;
    sock.set_read_timeout(Some(Duration::from_secs(2)))?;
    sock.set_write_timeout(Some(Duration::from_secs(1)))?;
    let mut request = [0; 40];
    sock.read_exact(&mut request)?;
    let mut hello = [0u8; 320];
    hello[..4].copy_from_slice(&[1, 17, 0, 3]);
    hello[8..16].copy_from_slice(b"/polygon");
    hello[264..264 + bus.len()].copy_from_slice(bus.as_bytes());
    if request[..8] != [1, 17, 128, 3, 0, 0, 0, 0] || request[8..] != hello[264..296] {
        return Err(invalid());
    }
    hello[296..].copy_from_slice(&[
        0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 3, 5, 0x4c, 0x0c, 0xe6, 1, 0, 0, 0, 0, 1, 1, 1,
    ]);
    let audio = status.audio.get();
    let config = audio.map(|_| crate::audio::configuration(&CONFIG));
    if audio.is_some() {
        hello[319] = 3;
    }
    sock.write_all(&hello)?;
    let writer = std::sync::Arc::new(std::sync::Mutex::new(sock.try_clone()?));
    let mut alt = 0;
    let mut payload = [0; 4096];
    while !status.stopped() {
        let mut h = [0; 48];
        sock.read_exact(&mut h)?;
        let mut reply = [0; 48 + 4096];
        reply[4..8].copy_from_slice(&h[4..8]);
        if word(&h, 0) == 2 {
            // An unlink racing a completion reports no unlinked request.
            reply[3] = 4;
            crate::audio::send(&writer, &reply[..48])?;
            continue;
        }
        let input = word(&h, 12) == 1;
        let ep = word(&h, 16);
        let n = word(&h, 24) as usize;
        if let Some(tx) = audio
            && ep == 1
            && word(&h, 0) == 1
            && word(&h, 12) == 0
        {
            let b = crate::audio::Block::receive(&mut sock, &writer, &h, n, word(&h, 32) as usize)?;
            tx.try_send(b)
                .map_err(|_| Error::other("Audio renderer fell behind"))?;
            continue;
        }
        if word(&h, 0) != 1
            || word(&h, 12) > 1
            || n > payload.len()
            || !matches!(word(&h, 32), 0 | u32::MAX)
        {
            return Err(invalid());
        }
        if !input {
            sock.read_exact(&mut payload[..n])?;
        }
        reply[3] = 3;
        let mut bytes = 0;
        let mut success = true;
        match (input, ep) {
            (true, 4) if n >= 64 => {
                status.streaming.store(true, Ordering::Release);
                let b = match rx.recv_timeout(Duration::from_millis(500)) {
                    Ok(b) => b,
                    Err(_) if status.stopped() => return Ok(()),
                    Err(_) => return Err(Error::other("Input stream stopped")),
                };
                // Preserve short button edges. Only discard on bounded queue overflow.
                reply[48..112].copy_from_slice(&b);
                bytes = 64;
            }
            (false, 3) => status.output(&payload[..n]),
            (_, 0) => {
                let data = match (&h[40..], config.as_ref()) {
                    ([128, 6, 0, 2, ..], Some(c)) => Some(c.clone()),
                    ([1, 11, value, 0, 1, 0, ..], Some(_)) if *value <= 1 => {
                        alt = *value;
                        Some(vec![])
                    }
                    ([129, 10, 0, 0, 1, 0, ..], Some(_)) => Some(vec![alt]),
                    _ => features.control(&h[40..]),
                };
                if let Some(data) = data {
                    if input {
                        bytes = n
                            .min(data.len())
                            .min(u16::from_le_bytes([h[46], h[47]]) as usize);
                        reply[48..48 + bytes].copy_from_slice(&data[..bytes]);
                    } else if h[40..44] == [0x21, 9, 2, 2] {
                        status.output(&payload[..n]);
                    }
                } else {
                    success = false;
                }
            }
            _ => success = false,
        }
        if success {
            let actual = if input { bytes } else { n };
            reply[24..28].copy_from_slice(&(actual as u32).to_be_bytes())
        } else {
            reply[20..24].copy_from_slice(&(-32i32).to_be_bytes())
        }
        crate::audio::send(&writer, &reply[..48 + bytes])?;
        if bytes == 64 && ep == 4 {
            status.delivered.fetch_add(1, Ordering::Relaxed);
        }
    }
    Ok(())
}

fn attach(features: &Features, rx: Receiver<[u8; 64]>, status: &Status) -> io::Result<()> {
    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    listener.set_nonblocking(true)?;
    let mut random = [0u8; 12];
    // SAFETY: initialized output buffer with system RNG and no algorithm handle.
    if unsafe {
        BCryptGenRandom(
            std::ptr::null_mut(),
            random.as_mut_ptr(),
            12,
            BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        )
    } != 0
    {
        return Err(Error::other("Cannot create session ID"));
    }
    let bus = format!(
        "1-{:024x}",
        random.iter().fold(0u128, |n, &b| n * 256 + u128::from(b))
    );
    let port = listener.local_addr()?.port().to_string();
    let mut child = Command::new(CLIENT)
        .current_dir(r"C:\Program Files\USBip")
        .creation_flags(0x08000000)
        .args([
            "--tcp-port",
            &port,
            "attach",
            "--once",
            "-r",
            "127.0.0.1",
            "-b",
            &bus,
            "--terse",
        ])
        .spawn()?;
    let start = Instant::now();
    let result = (|| {
        loop {
            match listener.accept() {
                Ok((s, addr)) if addr.ip().is_loopback() => {
                    drop(listener);
                    return serve(s, &bus, features, rx, status);
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock => {}
                _ => return Err(invalid()),
            }
            if child.try_wait()?.is_some()
                || start.elapsed() > Duration::from_secs(6)
                || status.stopped()
            {
                return Err(Error::other("USB/IP attach failed or cancelled"));
            }
            std::thread::sleep(Duration::from_millis(15));
        }
    })();
    if child.try_wait()?.is_none() {
        let _ = child.kill();
    }
    let _ = child.wait();
    result
}
/// Require a physical USB path for compatibility sources. ViGEm DS4
/// targets can share a Sony product ID but have no physical hub port.
pub fn supported_source(c: &Choice) -> bool {
    use crate::hid::Model;
    Model::sony(c.target.vid, c.target.pid) == Some(c.model)
        && match c.model {
            Model::DualSense => c.target == DUALSENSE,
            Model::DualShock4 | Model::DualSenseEdge => c
                .location
                .as_deref()
                .is_some_and(|p| p.contains("#USBROOT(") && p.contains("#USB(")),
        }
}

fn compatibility_report(model: crate::hid::Model, b: [u8; 64], pair: &Pair) -> [u8; 64] {
    let mut mapped = tuned(b, pair);
    if model == crate::hid::Model::DualShock4 {
        // DS4 USB has three button bytes followed by L2/R2. Compatibility
        // targets consume the DualSense layout. Discard the DS4 frame counter.
        mapped[5..11].copy_from_slice(&[b[8], b[9], 0, b[5], b[6], b[7] & 3]);
    }
    mapped
}

pub fn forward(
    choice: &Choice,
    pair: Pair,
    status: &Status,
    mut sink: impl FnMut(&[u8; 64]) -> io::Result<()>,
) -> io::Result<()> {
    if !supported_source(choice) {
        return Err(Error::other("Select a physical wired controller"));
    }
    let pad = device::open_controller(choice)?;
    if choice.target == DUALSENSE {
        Snapshot::read(&pad)?;
    } else {
        pad.confirm()?;
    }
    let mut result = Ok(());
    stream::reports(&pad, |b, _, _| {
        if status.stopped() {
            return false;
        }
        status.publish(&b);
        result = sink(&compatibility_report(choice.model, b, &pair));
        if result.is_err() {
            return false;
        }
        status.delivered.fetch_add(1, Ordering::Relaxed);
        true
    })?;
    result
}
pub fn route(choice: &Choice, pair: Pair, status: &Status, feedback: bool) -> io::Result<()> {
    if choice.target != DUALSENSE {
        return Err(Error::other("Only wired DualSense MI_03 is supported"));
    }
    let pad = device::open_controller(choice)?;
    let snap = Snapshot::read(&pad)?;
    let features = Features::read(&pad)?;
    if snap != Snapshot::read(&pad)? {
        return Err(Error::other("Source changed"));
    }
    let (tx, rx) = mpsc::sync_channel(4);
    std::thread::scope(|s| {
        let writer = if feedback {
            let writer = stream::FeedbackWriter::new(device::feedback_handle(&pad)?)?;
            let (send, recv) = mpsc::sync_channel(16);
            status
                .writer
                .set(send)
                .map_err(|_| Error::other("Session reused"))?;
            Some(s.spawn(move || relay(writer, recv, status)))
        } else {
            None
        };
        let capture = s.spawn(move || {
            stream::reports(&pad, |b, _, _| {
                if status.stopped() {
                    return false;
                }
                status.publish(&b);
                if !status.streaming.load(Ordering::Acquire) {
                    status.startup.fetch_add(1, Ordering::Relaxed);
                    return true;
                }
                match tx.try_send(tuned(b, &pair)) {
                    Ok(()) => true,
                    Err(mpsc::TrySendError::Full(_)) => {
                        status.skipped.fetch_add(1, Ordering::Relaxed);
                        true
                    }
                    Err(_) => false,
                }
            })
        });
        let result = attach(&features, rx, status);
        status.cancel();
        if let Some(writer) = writer {
            writer
                .join()
                .map_err(|_| Error::other("Feedback stopped"))??;
        }
        capture
            .join()
            .map_err(|_| Error::other("Input stopped"))??;
        result
    })
}
fn light_report(rgb: [u8; 3]) -> [u8; 48] {
    let mut b = [0; 48];
    b[0] = 2;
    b[2] = 4; // Only RGB lightbar control. Leave motors, triggers and player LEDs alone.
    b[45..48].copy_from_slice(&rgb);
    b
}
pub struct Lightbar(stream::FeedbackWriter);
impl Lightbar {
    pub fn start(c: &Choice, color: crate::profile::LightColor) -> io::Result<Self> {
        if c.target != DUALSENSE {
            return Err(Error::other("Lightbar requires the wired DualSense"));
        }
        let pad = device::open_controller(c)?;
        let writer = stream::FeedbackWriter::new(device::feedback_handle(&pad)?)?;
        writer.send(&light_report(color.rgb()))?;
        Ok(Self(writer))
    }
}
impl Drop for Lightbar {
    fn drop(&mut self) {
        let _ = self.0.send(&light_report([0; 3]));
    }
}
fn reset() -> [u8; 48] {
    let mut b = [0; 48];
    b[0] = 2;
    b[1] = 15;
    b[11] = 5;
    b[22] = 5;
    b
}
fn filtered(raw: &[u8]) -> Option<[u8; 48]> {
    let b: &[u8; 48] = raw.try_into().ok()?;
    if b[0] != 2 {
        return None;
    }
    let mut out = [0; 48];
    out[0] = 2;
    if b[1] & 3 == 3 {
        out[1] = 3;
        out[3] = b[3].min(128);
        out[4] = b[4].min(128);
    }
    for (mask, i) in [(4, 11usize), (8, 22)] {
        if b[1] & mask == 0 {
            continue;
        }
        out[1] |= mask;
        match b[i] {
            1 => {
                out[i] = 1;
                out[i + 1] = b[i + 1];
                out[i + 2] = b[i + 2].min(96);
            }
            0x21 | 0x25 | 0x26 => {
                out[i..i + 11].copy_from_slice(&b[i..i + 11]);
                // The indexed force field encodes ten three-bit zone strengths.
                if b[i] != 0x25 {
                    let mut zones = u32::from_le_bytes([b[i + 3], b[i + 4], b[i + 5], b[i + 6]]);
                    for k in (0..30).step_by(3) {
                        if (zones >> k) & 7 > 3 {
                            zones = (zones & !(7 << k)) | (3 << k);
                        }
                    }
                    out[i + 3..i + 7].copy_from_slice(&zones.to_le_bytes());
                } else {
                    out[i + 3] = out[i + 3].min(3);
                }
            }
            _ => out[i] = 5,
        }
    }
    (out[1] != 0).then_some(out)
}
fn relay(
    writer: stream::FeedbackWriter,
    rx: Receiver<[u8; 48]>,
    status: &Status,
) -> io::Result<()> {
    let mut active = None;
    let mut result = Ok(());
    while !status.stopped() {
        match rx.recv_timeout(Duration::from_millis(25)) {
            Ok(b) => {
                if status.stopped() {
                    break;
                }
                active = Some(Instant::now());
                if let Err(e) = writer.send(&b) {
                    status.cancel();
                    result = Err(e);
                    break;
                }
                status.relayed.fetch_add(1, Ordering::Relaxed);
            }
            Err(_) if active.is_some_and(|t| t.elapsed() >= Duration::from_secs(2)) => {
                if let Err(e) = writer.send(&reset()) {
                    status.cancel();
                    result = Err(e);
                    break;
                }
                active = None;
                status.resets.fetch_add(1, Ordering::Relaxed);
            }
            _ => {}
        }
    }
    if active.is_some() {
        writer.send(&reset())?;
        status.resets.fetch_add(1, Ordering::Relaxed);
    }
    result
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::Profile;
    #[test]
    fn lightbar_payloads() {
        use crate::profile::LightColor;
        for (color, _) in LightColor::OPTIONS {
            let report = light_report(color.rgb());
            assert_eq!(&report[..3], &[2, 0, 4]);
            assert_eq!(&report[3..45], &[0; 42]);
            assert_eq!(&report[45..], &color.rgb());
        }
    }
    #[test]
    #[ignore = "explicit green lightbar test on verified DualSense port 3"]
    fn wired_green_lightbar() {
        let pad = device::identify_key("054C:0CE6:03").unwrap();
        let light = Lightbar::start(&pad.choice, Default::default()).unwrap();
        std::thread::sleep(Duration::from_secs(3));
        light.0.send(&light_report([0; 3])).unwrap();
    }
    #[test]
    fn wired_compatibility_layouts() {
        use crate::hid::Model;
        let mut p = Profile::default();
        p.left_stick.inner_deadzone = 0.3;
        p.right_stick.inner_deadzone = 0.3;
        let pair = p.compile().unwrap();
        let mut b = [0; 64];
        b[..10].copy_from_slice(&[1, 140, 138, 120, 120, 0x21, 0x43, 0xff, 99, 200]);
        let ds4 = compatibility_report(Model::DualShock4, b, &pair);
        assert_eq!(&ds4[5..11], &[99, 200, 0, 0x21, 0x43, 3]);
        assert_eq!(&ds4[1..5], &[128; 4]);
        let edge = compatibility_report(Model::DualSenseEdge, ds4, &pair);
        assert_eq!(edge, ds4);
        for pid in [0x05c4, 0x09cc, 0x0df2] {
            let mut c = Choice {
                instance: String::new(),
                location: None,
                model: Model::sony(0x054c, pid).unwrap(),
                target: crate::usb::Target {
                    vid: 0x054c,
                    pid,
                    mi: 3,
                },
            };
            assert!(!supported_source(&c));
            c.location = Some("PCIROOT(0)#USBROOT(0)#USB(4)".into());
            assert!(supported_source(&c));
        }
    }
    #[test]
    fn restrict_output() {
        let mut packet = [255; 48];
        packet[0] = 2;
        packet[11] = 1;
        let out = filtered(&packet).unwrap();
        assert_eq!(&out[..5], &[2, 15, 0, 128, 128]);
        assert_eq!(out[13], 96);
        assert_eq!(out[22], 5);
        assert_eq!(&out[33..], &[0; 15]);
        assert!(filtered(&packet[..47]).is_none());
        assert_eq!(filtered(&reset()), Some(reset()));
    }
    #[test]
    #[ignore = "opt-in short low pulse on the wired DualSense via virtual HID"]
    fn feedback_roundtrip() {
        let choice = device::identify_key("054C:0CE6:03").unwrap().choice;
        assert!(device::polygon_virtual(false).is_err());
        let status = Status::default();
        std::thread::scope(|s| {
            let route = s.spawn(|| {
                route(
                    &choice,
                    Profile::default().compile().unwrap(),
                    &status,
                    true,
                )
            });
            let result = (|| -> io::Result<()> {
                for _ in 0..40 {
                    if route.is_finished() {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(100));
                    if let Ok(h) = device::polygon_virtual(true) {
                        let writer = stream::FeedbackWriter::new(h)?;
                        let mut b = reset();
                        b[4] = 32;
                        b[11..14].copy_from_slice(&[1, 128, 20]);
                        writer.send(&b)?;
                        std::thread::sleep(Duration::from_millis(170));
                        writer.send(&reset())?;
                        std::thread::sleep(Duration::from_millis(120));
                        return Ok(());
                    }
                }
                Err(Error::other("No virtual gamepad"))
            })();
            status.cancel();
            let outcome = route.join().unwrap();
            println!(
                "Route {outcome:?}, virtual output {result:?}, relayed {}, resets {}",
                status.relayed.load(Ordering::Relaxed),
                status.resets.load(Ordering::Relaxed)
            );
            outcome.unwrap();
            result.unwrap();
            assert!(status.relayed.load(Ordering::Relaxed) >= 2);
            assert!(status.resets.load(Ordering::Relaxed) >= 1);
        })
    }
    #[test]
    fn remap() {
        let mut p = Profile::default();
        p.left_stick.inner_deadzone = 0.25;
        let mut b = [0x44; 64];
        b[..5].copy_from_slice(&[1, 136, 122, 255, 128]);
        let r = tuned(b, &p.compile().unwrap());
        assert_eq!(r[1..5], [128, 128, 255, 128]);
        assert_eq!(r[5..], b[5..]);
    }
    #[test]
    fn feedback_bounds() {
        let s = Status::default();
        let mut o = [0; 48];
        o[0] = 2;
        o[1] = 12;
        for i in 0..48 {
            s.output(&o[..i]);
        }
        s.output(&o);
        assert_eq!(s.triggers.load(Ordering::Relaxed), 1);
    }
    #[test]
    #[ignore = "temporary virtual DualSense with the installed USB/IP client"]
    fn windows_readback() {
        let choice = device::identify_key("054C:0CE6:03").unwrap().choice;
        let status = Status::default();
        let mut p = Profile::default();
        p.left_stick.inner_deadzone = 0.25;
        p.right_stick.inner_deadzone = 0.25;
        std::thread::scope(|s| {
            let route = s.spawn(|| route(&choice, p.compile().unwrap(), &status, false));
            let start = Instant::now();
            let mut got = None;
            while start.elapsed() < Duration::from_secs(10) && !route.is_finished() {
                std::thread::sleep(Duration::from_millis(200));
                if let Ok(h) = device::polygon_virtual(false) {
                    let first = stream::read_virtual(&h);
                    if first.is_err() {
                        break;
                    }
                    let start = Instant::now();
                    got = Some((0..3000).try_fold(0, |count, _| {
                        let b = stream::read_virtual(&h)?;
                        Ok::<usize, Error>(count + usize::from(b[..5] == [1, 128, 128, 128, 128]))
                    }));
                    println!(
                        "Windows virtual readback {:.2} Hz, {} before enumeration, {} queue overflows",
                        3000. / start.elapsed().as_secs_f64(),
                        status.startup.load(Ordering::Relaxed),
                        status.skipped.load(Ordering::Relaxed)
                    );
                    break;
                }
            }
            status.cancel();
            let outcome = route.join().unwrap();
            println!(
                "Route {outcome:?}, sent {}, centered virtual reports {got:?}",
                status.delivered.load(Ordering::Relaxed)
            );
            outcome.unwrap();
            assert_eq!(got.unwrap().unwrap(), 3000);
        });
        for _ in 0..30 {
            if device::polygon_virtual(false).is_err() {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        panic!("Virtual target still present")
    }
}
