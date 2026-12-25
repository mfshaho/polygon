mod lifecycle;
mod soak;
use polygon_probe::{
    calibration::{Rest, Ring},
    profile::Profile,
};
use polygon_probe::{device, stream, timing};
use std::{
    io::{self, Error},
    path::Path,
};
fn duration(s: &str) -> io::Result<u32> {
    s.parse::<u32>()
        .ok()
        .filter(|n| (1..=60).contains(n))
        .ok_or(Error::other("expected 1..60 seconds"))
}
fn main() -> io::Result<()> {
    let input: Vec<_> = std::env::args().skip(1).collect();
    let (key, args) = match input.as_slice() {
        [flag, key, rest @ ..] if flag == "--controller" => (Some(key.as_str()), rest),
        other => (None, other),
    };
    let identify = || key.map_or_else(device::identify, device::identify_key);
    let (seconds, mut profile, output) = match args {
        [f] if f == "--check-dualsense" && key.is_none() => {
            use device::qualification::Snapshot;
            let pad = device::identify_key("054C:0CE6:03")?;
            let before = Snapshot::read(&pad)?;
            let capture =
                stream::collect(&pad, 5, Profile::default().compile().map_err(Error::other)?)?;
            let after = Snapshot::read(&pad)?;
            let state = before.compare(&after);
            if state == device::qualification::Status::Changed {
                return Err(Error::other(state.description()));
            }
            let endpoint = pad.confirm()?;
            timing::verify(&capture.samples, capture.hz, endpoint)?;
            println!("Read-only DualSense check. {}", state.description());
            println!("Read-only probe. No changes made.");
            return Ok(());
        }
        [f] if f == "--simulate" => return lifecycle::simulate(),
        [f] if f == "--usb" => return device::inventory(),
        [f, key] if f == "--inspect" => return device::details(key),
        [f, s] if f == "--soak" => {
            let n = s
                .parse::<u32>()
                .ok()
                .filter(|n| (1..=28800).contains(n))
                .ok_or(Error::other("Expected 1..28800 seconds"))?;
            let pad = identify()?;
            if pad.evidence.is_none() {
                return Err(Error::other("Missing USB endpoint"));
            }
            return soak::run(&pad, n);
        }
        [f, s] if f == "--verify" => {
            let seconds = duration(s)?;
            let pad = identify()?;
            if pad.evidence.is_none() {
                return Err(Error::other(
                    "cannot compare endpoint; --seconds remains available",
                ));
            }
            let capture = stream::collect(
                &pad,
                seconds,
                Profile::default().compile().map_err(Error::other)?,
            )?;
            let endpoint = pad.confirm()?;
            println!("Decode + two-stick transform p99 {:.3} us", capture.p99);
            return timing::verify(&capture.samples, capture.hz, endpoint);
        }
        [] => {
            identify()?;
            return Ok(());
        }
        [f, s] if f == "--seconds" => (duration(s)?, Profile::default(), None),
        [f, path, s] if f == "--preview" => (duration(s)?, Profile::load(Path::new(path))?, None),
        [f, out] if f == "--center" => (
            2,
            Profile {
                device: std::env::var("POLYGON_DEVICE").ok(),
                ..Default::default()
            },
            Some(Path::new(out)),
        ),
        [f, path, out] if f == "--ring" => {
            (5, Profile::load(Path::new(path))?, Some(Path::new(out)))
        }
        _ => {
            return Err(Error::other(
                "usage: polygon-probe --check-dualsense | [--controller VID:PID:MI] [--simulate | --usb | --inspect VID:PID:MI | --verify N | --soak N | --seconds N | --preview FILE N | --center OUT | --ring FILE OUT]",
            ));
        }
    };
    let pad = identify()?;
    let model = pad.choice.model;
    if matches!(args[0].as_str(), "--center" | "--seconds") {
        profile.controller_type = model;
    }
    let device = std::env::var("POLYGON_DEVICE")
        .ok()
        .or_else(|| pad.key.clone());
    if args[0] == "--center" {
        if device.is_none() {
            return Err(Error::other(
                "no unique USB identity; supply POLYGON_DEVICE alias",
            ));
        }
        profile.device = device.clone();
    }
    if !profile.matches(
        model,
        device.as_deref(),
        std::env::var("POLYGON_GAME").ok().as_deref(),
    ) {
        return Err(Error::other(
            "profile requires matching model and explicit device/game binding",
        ));
    }
    let pair = profile.compile().map_err(Error::other)?;
    let (reports, elapsed) = stream::capture(&pad, seconds, pair)?;
    drop(pad);
    if let Some(path) = output {
        if args[0] == "--center" {
            let mut rest = Rest::default();
            for s in reports {
                rest.push(s.axis)
            }
            let r = rest.finish(elapsed).map_err(Error::other)?;
            println!(
                "centers {:?}, sigma {:?}, suggested inner {:?} (not applied)",
                r.centers, r.sigma, r.suggested
            );
            [
                profile.left_stick.center_offset,
                profile.right_stick.center_offset,
            ] = r.centers;
        } else {
            let mut ring = Ring::new([
                profile.left_stick.center_offset,
                profile.right_stick.center_offset,
            ]);
            for s in reports {
                ring.push(s.axis)
            }
            println!("sector coverage {:?} of 32", ring.coverage());
            let r = ring.finish(elapsed).map_err(Error::other)?;
            println!("circularity error percent {:?}", r.error_percent);
            profile.left_stick.gains = Some(r.gains[0]);
            profile.right_stick.gains = Some(r.gains[1]);
        }
        profile.save(path)?;
        println!("Local preview saved.");
    }
    Ok(())
}
