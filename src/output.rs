//! Physical input transformation and session status for ViGEmBus.
use crate::{
    device::{
        self, Choice,
        qualification::{DUALSENSE, Snapshot},
    },
    stick::Pair,
    stream,
};
use std::{
    io::{self, Error},
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
    time::Instant,
};
fn tuned(mut b: [u8; 64], pair: &Pair) -> [u8; 64] {
    let points = pair.apply([b[1], b[2], b[3], b[4]]);
    for (byte, x) in b[1..5].iter_mut().zip(points.into_iter().flatten()) {
        *byte = ((x + 1.) * 127.5).round() as u8;
    }
    b
}
#[derive(Default)]
pub struct Gap {
    epoch: std::sync::OnceLock<Instant>,
    last: AtomicU64,
    peak: AtomicU64,
}
impl Gap {
    fn tick(&self) {
        let now = self.epoch.get_or_init(Instant::now).elapsed().as_millis() as u64 + 1;
        self.record(now);
    }
    fn record(&self, now: u64) {
        let prev = self.last.swap(now, Ordering::Relaxed);
        if prev != 0 && now - prev > self.peak.load(Ordering::Relaxed) {
            self.peak.store(now - prev, Ordering::Relaxed);
        }
    }
    pub fn longest_ms(&self) -> u64 {
        let last = self.last.load(Ordering::Relaxed);
        let peak = self.peak.load(Ordering::Relaxed);
        if last == 0 {
            return peak;
        }
        self.epoch.get().map_or(peak, |t| {
            peak.max((t.elapsed().as_millis() as u64 + 1).saturating_sub(last))
        })
    }
}
#[test]
fn gaps_ignore_initial_connection() {
    let g = Gap::default();
    for n in [7000, 7001, 12001, 12002] {
        g.record(n)
    }
    assert_eq!(g.longest_ms(), 5000);
}
#[derive(Default)]
pub struct Status {
    pending: std::sync::Mutex<Option<Pair>>,
    dirty: AtomicBool,
    pub input_gap: Gap,
    pub output_gap: Gap,
    latest: AtomicU64,
    pub hidden: AtomicBool,
    pub light_failed: AtomicBool,
    pub stop: AtomicBool,
    pub delivered: AtomicU64,
}
impl Status {
    /// One pending update per session. Only the control thread waits on this slot.
    pub fn retune(&self, pair: Pair) -> io::Result<()> {
        if self.stopped() {
            return Err(Error::other("Session stopping"));
        }
        let mut slot = self
            .pending
            .lock()
            .map_err(|_| Error::other("Tuning unavailable"))?;
        *slot = Some(pair);
        self.dirty.store(true, Ordering::Release);
        Ok(())
    }
    fn apply_pending(&self, pair: &mut Pair) {
        if self.dirty.load(Ordering::Acquire)
            && let Ok(mut slot) = self.pending.try_lock()
        {
            if let Some(next) = slot.take() {
                *pair = next;
            }
            self.dirty.store(false, Ordering::Release);
        }
    }
    pub fn snapshot(&self) -> [u64; 7] {
        let order = Ordering::Relaxed;
        [
            self.latest.load(order),
            self.delivered.load(order),
            self.hidden.load(order) as u64,
            self.light_failed.load(order) as u64,
            self.input_gap.longest_ms(),
            self.output_gap.longest_ms(),
            self.dirty.load(Ordering::Acquire) as u64,
        ]
    }
    pub fn mirror(&self, v: [u64; 7]) {
        let order = Ordering::Relaxed;
        self.latest.store(v[0], order);
        self.delivered.store(v[1], order);
        self.hidden.store(v[2] != 0, order);
        self.light_failed.store(v[3] != 0, order);
        self.input_gap.peak.store(v[4], order);
        self.output_gap.peak.store(v[5], order);
        self.dirty.store(v[6] != 0, Ordering::Release);
    }
    pub fn tuning_pending(&self) -> bool {
        self.dirty.load(Ordering::Acquire)
    }
    fn publish(&self, b: &[u8; 64]) {
        self.input_gap.tick();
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
    mut pair: Pair,
    status: &Status,
    mut sink: impl FnMut(&[u8; 64]) -> io::Result<()>,
) -> io::Result<()> {
    if !supported_source(choice) {
        return Err(Error::other("Select a physical wired controller"));
    }
    let pad = device::open_output(choice)?;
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
        status.apply_pending(&mut pair);
        status.publish(&b);
        result = sink(&compatibility_report(choice.model, b, &pair));
        if result.is_err() {
            return false;
        }
        status.output_gap.tick();
        status.delivered.fetch_add(1, Ordering::Relaxed);
        true
    })?;
    result
}
#[test]
fn engine_retunes_both_sticks_between_reports() {
    let mut p = crate::profile::Profile::default();
    let mut pair = p.compile().unwrap();
    let s = Status::default();
    let mut report = [128; 64];
    report[1] = 150;
    report[3] = 150;
    let original = tuned(report, &pair);
    for deadzone in [0.01, 0.3] {
        p.left_stick.inner_deadzone = deadzone;
        p.right_stick.inner_deadzone = deadzone;
        s.retune(p.compile().unwrap()).unwrap();
    }
    assert!(s.tuning_pending());
    assert_eq!(original, tuned(report, &pair));
    s.apply_pending(&mut pair);
    let next = tuned(report, &pair);
    assert_ne!(original[1], next[1]);
    assert_ne!(original[3], next[3]);
    assert_eq!(&original[5..], &next[5..]);
    assert!(!s.tuning_pending());
    s.cancel();
    assert!(s.retune(pair).is_err());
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
    pub fn set(&self, color: crate::profile::LightColor) -> io::Result<()> {
        self.0.send(&light_report(color.rgb()))
    }
    pub fn start(c: &Choice, color: crate::profile::LightColor) -> io::Result<Self> {
        if c.target != DUALSENSE {
            return Err(Error::other("Lightbar requires the wired DualSense"));
        }
        let pad = device::open_output(c)?;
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
        std::thread::sleep(std::time::Duration::from_secs(3));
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
}
