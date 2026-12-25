//! Opt-in short stability check. No PnP changes or controller writes.
use polygon_probe::{device, stream};
use std::io;
use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessHandleCount};

fn handles() -> io::Result<u32> {
    let mut n = 0;
    // SAFETY: the pseudo-handle is borrowed, and n is writable for the call.
    if unsafe { GetProcessHandleCount(GetCurrentProcess(), &mut n) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(n)
}
fn cycle(choice: &device::Choice) -> io::Result<()> {
    let pad = device::open_controller(choice)?;
    let mut received = false;
    stream::observe(&pad, |sample, _| {
        received = true;
        std::hint::black_box(sample.axis);
        false
    })?;
    assert!(received);
    pad.confirm()?;
    Ok(())
}
#[test]
#[ignore = "requires attached USB controllers"]
fn physical_reopen() -> io::Result<()> {
    let choices = device::controllers()?;
    assert!(!choices.is_empty());
    for c in &choices {
        cycle(c)?
    }
    let start = handles()?;
    let mut peak = start;
    for c in choices.iter().cycle().take(100) {
        cycle(c)?;
        peak = peak.max(handles()?);
    }
    let end = handles()?;
    eprintln!(
        "100 single-report sessions across {} controller(s), handles start {start} peak after close {peak} end {end}",
        choices.len()
    );
    assert!(end <= start + 2, "check for leaked handles");
    Ok(())
}
