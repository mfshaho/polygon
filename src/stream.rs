use crate::timing::{Sample, summarize};
use std::{
    io::{self, Error},
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::*,
    Storage::FileSystem::ReadFile,
    System::{IO::*, Performance::*, Threading::*},
};

fn now() -> i64 {
    let mut t = 0;
    // SAFETY: valid i64 destination, QPC always available on supported Windows.
    unsafe { QueryPerformanceCounter(&mut t) };
    t
}
fn read(pad: &OwnedHandle, event: &OwnedHandle, cancel: bool) -> io::Result<Option<[u8; 64]>> {
    let file = pad.as_raw_handle();
    let mut ov = OVERLAPPED {
        hEvent: event.as_raw_handle(),
        ..Default::default()
    };
    let mut buf = [0; 64];
    let mut n = 0;
    // SAFETY: only one pending read, own event. Neither buffer nor OVERLAPPED
    // moves before completion, including cancellation racing successful I/O.
    unsafe {
        if ResetEvent(ov.hEvent) == 0 {
            return Err(Error::last_os_error());
        }
        if ReadFile(file, buf.as_mut_ptr(), 64, null_mut(), &mut ov) == 0 {
            if GetLastError() != ERROR_IO_PENDING {
                return Err(Error::last_os_error());
            }
            if cancel || WaitForSingleObject(ov.hEvent, 1000) != WAIT_OBJECT_0 {
                CancelIoEx(file, &ov);
                let drained = GetOverlappedResult(file, &ov, &mut n, 1);
                if drained == 0 {
                    let err = Error::last_os_error();
                    if err.raw_os_error() != Some(ERROR_OPERATION_ABORTED as i32) {
                        return Err(err);
                    }
                    if cancel {
                        return Ok(None);
                    }
                }
                if !cancel {
                    return Err(Error::from(io::ErrorKind::TimedOut));
                }
            }
        }
        if GetOverlappedResult(file, &ov, &mut n, 1) == 0 {
            return Err(Error::last_os_error());
        }
    }
    validate(n, &buf)?;
    Ok(Some(buf))
}

fn validate(n: u32, buf: &[u8; 64]) -> io::Result<()> {
    if n != 64 || buf[0] != 1 {
        return Err(Error::other("unexpected input length or ID"));
    }
    Ok(())
}

fn decode(model: crate::hid::Model, b: &[u8; 64], tick: i64) -> Sample {
    Sample {
        tick,
        axis: model
            .axes(crate::hid::Transport::Usb, b)
            .expect("validated USB report"),
        seq: (model == crate::hid::Model::DualSense).then_some(b[7]),
    }
}

#[test]
fn usb_fixture() {
    let mut report = [0; 64];
    report[..8].copy_from_slice(&[1, 123, 125, 120, 119, 0, 0, 255]);
    assert!(validate(64, &report).is_ok());
    assert!(validate(63, &report).is_err());
    let sample = decode(crate::hid::Model::DualSense, &report, 1);
    assert_eq!(sample.axis, [123, 125, 120, 119]);
    assert_eq!(sample.seq, Some(255));
    for model in [
        crate::hid::Model::DualShock4,
        crate::hid::Model::DualSenseEdge,
    ] {
        let other = decode(model, &report, 1);
        assert_eq!(other.seq, None);
        assert_eq!(other.axis, sample.axis);
    }
    report[0] = 0x31;
    assert!(validate(64, &report).is_err());
}

pub struct Capture {
    pub samples: Vec<Sample>,
    pub hz: i64,
    elapsed: f64,
    last: [[f32; 2]; 2],
    peak: [f32; 2],
    pub p99: f64,
}
pub fn collect(
    pad: &crate::device::Pad,
    seconds: u32,
    pair: crate::stick::Pair,
) -> io::Result<Capture> {
    let mut session = crate::session::Session::new(pair);
    let generation = session.generation();
    let _watch = crate::notify::Watch::new(&pad.instance, session.cancellation())?;
    let mut hz = 0;
    // SAFETY: writable frequency, null default security and unnamed event.
    let event = unsafe {
        QueryPerformanceFrequency(&mut hz);
        let h = CreateEventW(null(), 1, 0, null());
        if h.is_null() {
            return Err(Error::last_os_error());
        }
        OwnedHandle::from_raw_handle(h)
    };
    let mut samples = Vec::with_capacity((seconds as usize + 1) * 8100);
    let mut last;
    let mut peak = [0f32; 2];
    let mut times = Vec::with_capacity(samples.capacity());
    let mut first = None;
    let elapsed = loop {
        let b = read(&pad.pad, &event, false)?.ok_or(Error::other("unexpected abort"))?;
        let tick = now();
        if samples.len() == samples.capacity() {
            return Err(Error::other("sample limit"));
        }
        let (_, pair) = session
            .boundary(generation)
            .ok_or(Error::other("controller removed"))?;
        let sample = decode(pad.choice.model, &b, tick);
        last = pair.apply(sample.axis);
        times.push(now() - tick);
        for i in 0..2 {
            peak[i] = peak[i].max(last[i][0].hypot(last[i][1]));
        }
        samples.push(sample);
        let ticks = tick - *first.get_or_insert(tick);
        if ticks >= hz * i64::from(seconds) {
            break ticks as f64 / hz as f64;
        }
    };
    let mut aborted = false;
    for _ in 0..32 {
        if read(&pad.pad, &event, true)?.is_none() {
            aborted = true;
            break;
        }
    }
    println!("ID=01 length=64 cancel_observed={aborted}");

    times.sort_unstable();
    let p99 = times[(times.len() * 99).div_ceil(100) - 1] as f64 * 1e6 / hz as f64;
    Ok(Capture {
        samples,
        hz,
        elapsed,
        last,
        peak,
        p99,
    })
}
pub fn capture(
    pad: &crate::device::Pad,
    seconds: u32,
    pair: crate::stick::Pair,
) -> io::Result<(Vec<Sample>, f64)> {
    let Capture {
        samples,
        hz,
        elapsed,
        last,
        peak,
        p99,
    } = collect(pad, seconds, pair)?;
    summarize(&samples, hz)?;
    println!(
        "Preview last {last:?} peak {peak:?} decode + tune p99 {:.3} us",
        p99
    );
    Ok((samples, elapsed))
}

/// Feed a single read-only observer until it returns false or the device leaves.
/// The callback runs on the caller's worker. Never block it on rendering.
pub fn observe(
    pad: &crate::device::Pad,
    mut deliver: impl FnMut(Sample, i64) -> bool,
) -> io::Result<()> {
    reports(pad, |b, tick, hz| {
        deliver(decode(pad.choice.model, &b, tick), hz)
    })
}
pub(crate) fn reports(
    pad: &crate::device::Pad,
    mut deliver: impl FnMut([u8; 64], i64, i64) -> bool,
) -> io::Result<()> {
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let _watch = crate::notify::Watch::new(&pad.instance, stop.clone())?;
    let mut hz = 0;
    // SAFETY: valid counter output and unnamed manual-reset event, uniquely owned.
    let event = unsafe {
        QueryPerformanceFrequency(&mut hz);
        let h = CreateEventW(null(), 1, 0, null());
        if h.is_null() {
            return Err(Error::last_os_error());
        }
        OwnedHandle::from_raw_handle(h)
    };
    loop {
        let b = read(&pad.pad, &event, false)?.ok_or(Error::other("read aborted"))?;
        let tick = now();
        if stop.load(std::sync::atomic::Ordering::Acquire) {
            return Err(Error::other("controller removed"));
        }
        if !deliver(b, tick, hz) {
            return Ok(());
        }
    }
}

#[cfg(test)]
pub(crate) fn read_virtual(h: &OwnedHandle) -> io::Result<[u8; 64]> {
    // SAFETY: unnamed manual-reset event transferred to a unique owner.
    let event = unsafe {
        let raw = CreateEventW(null(), 1, 0, null());
        if raw.is_null() {
            return Err(Error::last_os_error());
        }
        OwnedHandle::from_raw_handle(raw)
    };
    read(h, &event, false)?.ok_or(Error::other("Virtual read cancelled"))
}

pub(crate) struct FeedbackWriter {
    file: OwnedHandle,
    event: OwnedHandle,
}
impl FeedbackWriter {
    pub(crate) fn new(file: OwnedHandle) -> io::Result<Self> {
        // SAFETY: unnamed manual reset event with one owner.
        let raw = unsafe { CreateEventW(null(), 1, 0, null()) };
        if raw.is_null() {
            return Err(Error::last_os_error());
        }
        // SAFETY: newly created valid event, uniquely transferred.
        Ok(Self {
            file,
            event: unsafe { OwnedHandle::from_raw_handle(raw) },
        })
    }
    pub(crate) fn send(&self, b: &[u8; 48]) -> io::Result<()> {
        let file = self.file.as_raw_handle();
        let mut ov = OVERLAPPED {
            hEvent: self.event.as_raw_handle(),
            ..Default::default()
        };
        let mut n = 0;
        // SAFETY: one writer, stable packet and OVERLAPPED through synchronous completion
        // or cancellation and drain. Event remains owned for the entire operation.
        unsafe {
            if ResetEvent(ov.hEvent) == 0 {
                return Err(Error::last_os_error());
            }
            if windows_sys::Win32::Storage::FileSystem::WriteFile(
                file,
                b.as_ptr(),
                48,
                null_mut(),
                &mut ov,
            ) == 0
            {
                if GetLastError() != ERROR_IO_PENDING {
                    return Err(Error::last_os_error());
                }
                if WaitForSingleObject(ov.hEvent, 200) != WAIT_OBJECT_0 {
                    CancelIoEx(file, &ov);
                    GetOverlappedResult(file, &ov, &mut n, 1);
                    return Err(Error::other("Feedback timeout"));
                }
            }
            if GetOverlappedResult(file, &ov, &mut n, 1) == 0 {
                return Err(Error::last_os_error());
            }
        }
        if n != 48 {
            return Err(Error::other("Short feedback write"));
        }
        Ok(())
    }
}
