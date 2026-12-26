//! One inherited, bidirectional control link per output session. No public listener.
use super::*;
use polygon_probe::{
    device,
    output::{self, Status},
};
use std::{
    io::{self, BufRead, BufReader, Error, Read, Write},
    os::windows::process::CommandExt,
    process::{Command, Stdio},
    sync::{Mutex, atomic::AtomicBool},
    time::Duration,
};
#[derive(Default)]
pub(super) struct Updates {
    next: Mutex<Option<Profile>>,
    pub background: AtomicBool,
    pub applying: AtomicBool,
}
impl Updates {
    pub fn submit(&self, p: &Profile) -> io::Result<()> {
        let mut next = self
            .next
            .lock()
            .map_err(|_| Error::other("Engine unavailable"))?;
        *next = Some(p.clone());
        self.applying.store(true, Ordering::Release);
        Ok(())
    }
}
pub(super) fn compatible(a: &Profile, b: &Profile) -> bool {
    a.controller_type == b.controller_type && a.actions.mode == b.actions.mode
}
fn frame(r: &mut impl BufRead) -> io::Result<Option<String>> {
    let mut line = String::new();
    if r.take(65537).read_line(&mut line)? == 0 {
        return Ok(None);
    }
    if !line.ends_with('\n') || line.len() > 65536 {
        return Err(Error::other("Invalid engine frame"));
    }
    Ok(Some(line))
}
fn send(w: &mut impl Write, value: &impl serde::Serialize) -> io::Result<()> {
    let line = serde_json::to_vec(value)?;
    if line.len() >= 65536 {
        return Err(Error::other("Engine message too large"));
    }
    w.write_all(&line)?;
    w.write_all(b"\n")?;
    w.flush()
}
type Reply = Result<[u64; 7], String>;
pub(super) fn connect(
    key: u64,
    initial: Profile,
    status: &Status,
    updates: &Updates,
) -> io::Result<()> {
    let mut cmd = Command::new(std::env::current_exe()?);
    if cfg!(test) {
        // Hardware tests use the separately built desktop executable.
        cmd = Command::new(std::env::var_os("POLYGON_TEST_ENGINE").ok_or(Error::other(
            "Set POLYGON_TEST_ENGINE to the built desktop executable",
        ))?);
    }
    let mut child = cmd
        .arg("--output-engine")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .creation_flags(0x08000000)
        .spawn()?;
    let result = (|| {
        let mut tx = child
            .stdin
            .take()
            .ok_or(Error::other("Missing engine input"))?;
        let mut rx = BufReader::new(
            child
                .stdout
                .take()
                .ok_or(Error::other("Missing engine output"))?,
        );
        send(&mut tx, &(key, initial))?;
        while !status.stop.load(Ordering::Acquire) {
            let update = updates
                .next
                .lock()
                .map_err(|_| Error::other("Engine unavailable"))?
                .take();
            send(&mut tx, &update)?;
            let line = frame(&mut rx)?.ok_or(Error::other("Output engine closed"))?;
            let reply: Reply = serde_json::from_str(&line)?;
            status.mirror(reply.map_err(Error::other)?);
            if !status.tuning_pending() && updates.applying.load(Ordering::Acquire) {
                let pending = updates
                    .next
                    .lock()
                    .map_err(|_| Error::other("Engine unavailable"))?;
                if pending.is_none() {
                    updates.applying.store(false, Ordering::Release)
                }
            }
            std::thread::park_timeout(Duration::from_millis(
                if updates.background.load(Ordering::Relaxed) {
                    250
                } else {
                    32
                },
            ));
        }
        Ok::<_, Error>(())
    })();
    // Closing stdin also shuts down the engine if the desktop is forcibly terminated.
    drop(child.stdin.take());
    let exit = child.wait()?;
    result?;
    if !exit.success() {
        return Err(Error::other("Engine cleanup failed. Check HidHide."));
    }
    Ok(())
}
pub(super) fn serve() -> io::Result<()> {
    let mut input = io::stdin().lock();
    let mut out = io::stdout();
    let result = session(&mut input, &mut out);
    if let Err(e) = &result {
        let _ = send(&mut out, &Reply::Err(e.to_string()));
    }
    result
}
fn session(input: &mut impl BufRead, out: &mut impl Write) -> io::Result<()> {
    let line = frame(input)?.ok_or(Error::other("Missing session"))?;
    let (key, profile): (u64, Profile) = serde_json::from_str(&line)?;
    profile.compile().map_err(Error::other)?;
    let mut sources = device::controllers()?.into_iter().filter(|c| {
        c.selection_id() == key && c.model == profile.controller_type && output::supported_source(c)
    });
    let c = sources
        .next()
        .ok_or(Error::other("Controller disconnected"))?;
    if sources.next().is_some() {
        return Err(Error::other("Unsupported or ambiguous source"));
    }
    let s = Status::default();
    let hide = AtomicBool::new(profile.actions.hide);
    let mut color = profile.light_color;
    let light = if c.model == Model::DualSense {
        let light = output::Lightbar::start(&c, color);
        s.light_failed.store(light.is_err(), Ordering::Release);
        light.ok()
    } else {
        None
    };
    std::thread::scope(|scope| {
        let worker = scope.spawn(|| routing::run(&c, &profile, &s, &hide));
        let link = (|| {
            while let Some(line) = frame(input)? {
                if worker.is_finished() || s.stop.load(Ordering::Acquire) {
                    break;
                }
                if let Some(p) = serde_json::from_str::<Option<Profile>>(&line)? {
                    if !compatible(&profile, &p) {
                        return Err(Error::other("Profile requires reconnect"));
                    }
                    s.retune(p.compile().map_err(Error::other)?)?;
                    hide.store(p.actions.hide, Ordering::Release);
                    if p.light_color != color
                        && let Some(led) = &light
                    {
                        color = p.light_color;
                        s.light_failed
                            .store(led.set(color).is_err(), Ordering::Release);
                    }
                }
                send(out, &Reply::Ok(s.snapshot()))?;
            }
            Ok(())
        })();
        s.cancel();
        worker
            .join()
            .map_err(|_| Error::other("Output worker failed"))??;
        link
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn protocol_bounds_and_shutdown() {
        let mut data = Vec::new();
        let p = Profile::default();
        send(&mut data, &(123u64, &p)).unwrap();
        let mut r = data.as_slice();
        let line = frame(&mut r).unwrap().unwrap();
        assert_eq!(
            serde_json::from_str::<(u64, Profile)>(&line).unwrap(),
            (123, p)
        );
        assert!(frame(&mut r).unwrap().is_none());
        assert!(frame(&mut &b"partial"[..]).is_err());
        assert!(frame(&mut vec![b'x'; 65537].as_slice()).is_err());
    }
    #[test]
    fn session_boundary() {
        let a = Profile::default();
        let mut b = a.clone();
        b.actions.hide = true;
        assert!(compatible(&a, &b));
        b.actions.mode = routing::Mode::DS4;
        assert!(!compatible(&a, &b));
        b.actions.mode = a.actions.mode;
        b.controller_type = Model::DualSenseEdge;
        assert!(!compatible(&a, &b));
    }
}
