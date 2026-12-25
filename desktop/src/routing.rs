use super::*;
use polygon_probe::output::{self, Status};
pub use polygon_probe::profile::TargetMode as Mode;
use std::{
    io::{self, Error},
    sync::Arc,
    thread::JoinHandle,
};
use vigem_client::{
    Client, DS4Report, DualShock4Wired, TargetId, XButtons, XGamepad, Xbox360Wired,
};
fn x_axis(v: u8) -> i16 {
    let d = i32::from(v) - 128;
    if d < 0 {
        (d * 256) as i16
    } else {
        (d * 32767 / 127) as i16
    }
}
fn xbox(b: &[u8; 64]) -> XGamepad {
    let hat = [1, 9, 8, 10, 2, 6, 4, 5]
        .get((b[8] & 15) as usize)
        .copied()
        .unwrap_or(0);
    let mut buttons = hat;
    for (field, mask, flag) in [
        (8, 16, 0x4000),
        (8, 32, 0x1000),
        (8, 64, 0x2000),
        (8, 128, 0x8000),
        (9, 1, 0x100),
        (9, 2, 0x200),
        (9, 16, 32),
        (9, 32, 16),
        (9, 64, 64),
        (9, 128, 128),
        (10, 1, 0x400),
    ] {
        if b[field] & mask != 0 {
            buttons |= flag;
        }
    }
    XGamepad {
        buttons: XButtons(buttons),
        left_trigger: b[5],
        right_trigger: b[6],
        thumb_lx: x_axis(b[1]),
        thumb_ly: x_axis(b[2]).saturating_neg(),
        thumb_rx: x_axis(b[3]),
        thumb_ry: x_axis(b[4]).saturating_neg(),
    }
}
fn ds4(b: &[u8; 64]) -> DS4Report {
    DS4Report {
        thumb_lx: b[1],
        thumb_ly: b[2],
        thumb_rx: b[3],
        thumb_ry: b[4],
        buttons: u16::from_le_bytes([b[8], b[9]]),
        special: b[10] & 3,
        trigger_l: b[5],
        trigger_r: b[6],
    }
}
fn compat(mode: Mode, c: &Choice, pair: Pair, status: &Status) -> io::Result<()> {
    let client = Client::connect().map_err(Error::other)?;
    macro_rules! send {
        ($ty:ident,$id:ident,$map:ident,$prime:expr) => {{
            let mut target = $ty::new(client, TargetId::$id);
            target.plugin().map_err(Error::other)?;
            target.wait_ready().map_err(Error::other)?;
            // ViGEm suppresses unchanged reports. Seed one XInput unit
            // before the first real sample so a neutral report reaches Windows.
            if let Some(seed) = $prime {
                let start = std::time::Instant::now();
                loop {
                    match target.update(&seed) {
                        Ok(()) => break,
                        Err(vigem_client::Error::WinError(259))
                            if start.elapsed() < std::time::Duration::from_secs(2)
                                && !status.stop.load(Ordering::Acquire) =>
                        {
                            std::thread::sleep(std::time::Duration::from_millis(5))
                        }
                        Err(e) => return Err(Error::other(e)),
                    }
                }
            }
            let result = output::forward(c, pair, status, |b| {
                target.update(&$map(b)).map_err(Error::other)
            });
            let _ = target.update(&Default::default());
            target.unplug().map_err(Error::other)?;
            result
        }};
    }
    match mode {
        Mode::Xbox => send!(
            Xbox360Wired,
            XBOX360_WIRED,
            xbox,
            Some(XGamepad {
                thumb_lx: 1,
                ..Default::default()
            })
        ),
        Mode::DS4 => send!(DualShock4Wired, DUALSHOCK4_WIRED, ds4, None),
        Mode::DualSense => Err(Error::other("Select a compatibility target")),
    }
}
pub struct Route {
    ended: Arc<std::sync::atomic::AtomicBool>,
    pub status: Arc<Status>,
    pub profile: Profile,
    pub mode: Mode,
    thread: Option<JoinHandle<io::Result<()>>>,
}
impl Route {
    pub fn start(
        c: Choice,
        profile: Profile,
        mode: Mode,
        feedback: bool,
        wake: cpui::Waker,
    ) -> io::Result<Self> {
        if !output::supported_source(&c)
            || c.model != profile.controller_type
            || (c.model != Model::DualSense && (mode == Mode::DualSense || feedback))
        {
            return Err(Error::other("Unsupported source or mismatched profile"));
        }
        let pair = profile.compile().map_err(Error::other)?;
        let hide = profile.actions.hide;
        let color = profile.light_color;
        let status = Arc::new(Status::default());
        let pcm = (profile.actions.audio && mode == Mode::DualSense)
            .then(|| status.enable_audio())
            .transpose()?;
        let s = status.clone();
        let ended = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let signal = ended.clone();
        let thread = std::thread::Builder::new()
            .name("game-output".into())
            .spawn(move || {
                let result = std::thread::scope(|scope| {
                    // Keep the virtual device absent until the guard has verified both lists.
                    let lease = hide.then(|| scope.spawn(|| watch_visibility(&c, &s)));
                    if let Some(t) = lease.as_ref() {
                        while !s.hidden.load(Ordering::Acquire)
                            && !t.is_finished()
                            && !s.stop.load(Ordering::Acquire)
                        {
                            std::thread::sleep(std::time::Duration::from_millis(10));
                        }
                        if !s.hidden.load(Ordering::Acquire) || s.stop.load(Ordering::Acquire) {
                            return lease
                                .unwrap()
                                .join()
                                .map_err(|_| Error::other("Visibility guard failed"))?;
                        }
                    }
                    let _light = if c.model == Model::DualSense {
                        let light = output::Lightbar::start(&c, color);
                        s.light_failed.store(light.is_err(), Ordering::Release);
                        light.ok()
                    } else {
                        None
                    };
                    let audio = pcm.map(|rx| {
                        scope.spawn(|| {
                            let result = native::audio::run(&c, &s, rx);
                            if result.is_err() {
                                s.cancel()
                            }
                            result
                        })
                    });
                    let run = if mode == Mode::DualSense {
                        output::route(&c, pair, &s, feedback)
                    } else {
                        compat(mode, &c, pair, &s)
                    };
                    s.cancel();
                    if let Some(t) = audio {
                        t.join()
                            .map_err(|_| Error::other("Audio worker failed"))??;
                    }
                    if let Some(t) = lease {
                        t.join()
                            .map_err(|_| Error::other("Visibility guard failed"))??;
                    }
                    run
                });
                signal.store(true, Ordering::Release);
                wake.wake();
                result
            })?;
        Ok(Self {
            ended,
            status,
            profile,
            mode,
            thread: Some(thread),
        })
    }
    pub fn finish(&mut self) -> Option<io::Result<()>> {
        if !self.ended.load(Ordering::Acquire) && !self.thread.as_ref()?.is_finished() {
            return None;
        }
        Some(
            self.thread
                .take()?
                .join()
                .unwrap_or_else(|_| Err(Error::other("Route worker failed"))),
        )
    }
}
impl Drop for Route {
    fn drop(&mut self) {
        self.status.cancel();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}
fn watch_visibility(c: &Choice, s: &Status) -> io::Result<()> {
    use std::{
        io::{BufRead, BufReader},
        os::windows::process::CommandExt,
        process::{Command, Stdio},
        time::Duration,
    };
    let result = (|| {
        let mut attempts = 0;
        let mut child = loop {
            if s.stop.load(Ordering::Acquire) {
                return Ok(());
            }
            attempts += 1;
            let mut child = Command::new(std::env::current_exe()?)
                .arg("--visibility-guard")
                .arg(c.selection_id().to_string())
                .creation_flags(0x08000000)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()?;
            let mut line = String::new();
            BufReader::new(
                child
                    .stdout
                    .take()
                    .ok_or(Error::other("No visibility pipe"))?,
            )
            .read_line(&mut line)?;
            if line.trim() == "OK" {
                break child;
            }
            drop(child.stdin.take());
            child.wait()?;
            if attempts >= 3 || line.starts_with("MODE") {
                return Err(Error::other(match line.trim() {
                    "MODE" => "Enable normal cloaking in HidHide and disable inverse mode.",
                    "RECOVERY" => "HidHide cleanup pending. Reopen the original Polygon build.",
                    "SOURCE" => "DualSense changed. Reconnect it and select the profile again.",
                    _ => {
                        "HidHide could not verify the app and device lists. Close HidHide Client and retry."
                    }
                }));
            }
            std::thread::sleep(Duration::from_millis(350 * attempts));
        };
        s.hidden.store(true, Ordering::Release);
        while !s.stop.load(Ordering::Acquire) {
            if child.try_wait()?.is_some() {
                return Err(Error::other("Visibility guard exited unexpectedly"));
            }
            std::thread::sleep(Duration::from_millis(60));
        }
        drop(child.stdin.take());
        if !child.wait()?.success() {
            return Err(Error::other("Check HidHide. Recovery pending."));
        }
        Ok(())
    })();
    s.hidden.store(false, Ordering::Release);
    if result.is_err() {
        s.cancel()
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "read XInput slots in fresh process"]
    fn read_slots() {
        println!(
            "SLOTS={}",
            serde_json::to_string(&native::xinput_sticks()).unwrap()
        );
    }
    fn fresh_slots() -> [Option<[i16; 4]>; 4] {
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "routing::tests::read_slots",
                "--exact",
                "--ignored",
                "--nocapture",
            ])
            .output()
            .unwrap();
        let text = String::from_utf8(out.stdout).unwrap();
        serde_json::from_str(text.lines().find_map(|s| s.strip_prefix("SLOTS=")).unwrap()).unwrap()
    }
    #[test]
    #[ignore = "explicit wired DS4 and temporary Xbox readback"]
    fn wired_ds4_readback() {
        use std::time::Duration;
        let outcome = automation::measure(
            Model::DualShock4,
            0,
            &std::sync::atomic::AtomicBool::new(false),
        )
        .unwrap();
        let Outcome::Report(report) = outcome else {
            panic!("No DS4 measurement")
        };
        let c = report.choice;
        let before = fresh_slots();
        let mut p = Profile {
            controller_type: c.model,
            ..Default::default()
        };
        p.left_stick.inner_deadzone = 0.25;
        p.right_stick.inner_deadzone = 0.25;
        let pair = p.compile().unwrap();
        let expected = p.compile().unwrap();
        let s = Status::default();
        let mut matches = 0;
        std::thread::scope(|scope| {
            let t = scope.spawn(|| compat(Mode::Xbox, &c, pair, &s));
            for step in 0..70 {
                std::thread::sleep(Duration::from_millis(50));
                if t.is_finished() {
                    break;
                }
                if let Some(raw) = s.axes() {
                    let [[x, y], [u, v]] = expected.apply(raw);
                    let axes = [x, y, u, v].map(|v| x_axis(((v + 1.) * 127.5).round() as u8));
                    let wanted = [
                        axes[0],
                        axes[1].saturating_neg(),
                        axes[2],
                        axes[3].saturating_neg(),
                    ];
                    if step % 15 == 5 {
                        println!(
                            "before {before:?}, current {:?}, wanted {wanted:?}",
                            native::xinput_sticks()
                        );
                    }
                    if native::xinput_sticks()
                        .iter()
                        .enumerate()
                        .any(|(i, a)| before[i].is_none() && *a == Some(wanted))
                    {
                        matches += 1;
                    }
                    if matches >= 10 && s.delivered.load(Ordering::Relaxed) >= 500 {
                        break;
                    }
                }
            }
            s.cancel();
            t.join().unwrap().unwrap();
        });
        for _ in 0..30 {
            if fresh_slots().map(|a| a.is_some()) == before.map(|a| a.is_some()) {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        assert_eq!(
            fresh_slots().map(|a| a.is_some()),
            before.map(|a| a.is_some())
        );
        println!(
            "DS4 submissions {}, matching XInput samples {matches}, slots restored",
            s.delivered.load(Ordering::Relaxed)
        );
        assert!(matches >= 10);
    }
    #[test]
    fn tray_close_preserves_session() {
        let mut app = Polygon::new(None);
        app.saved.close_tray = true;
        let status = Arc::new(Status::default());
        app.route = Some(Route {
            status: status.clone(),
            profile: app.profile().clone(),
            mode: Mode::Xbox,
            ended: Default::default(),
            thread: None,
        });
        assert!(!app.handle_close(true));
        assert!(app.shell.hide);
        assert!(!status.stop.load(Ordering::Acquire));
        drop(app);
        assert!(status.stop.load(Ordering::Acquire));
    }
    #[test]
    fn conversion() {
        let mut b = [0; 64];
        b[..11].copy_from_slice(&[1, 128, 0, 255, 128, 123, 45, 9, 33, 3, 3]);
        let x = xbox(&b);
        assert_eq!(
            (x.thumb_lx, x.thumb_ly, x.thumb_rx, x.thumb_ry),
            (0, 32767, 32767, 0)
        );
        assert_eq!(x.buttons.raw, 0x1709);
        let d = ds4(&b);
        assert_eq!(
            (d.buttons, d.trigger_l, d.trigger_r, d.special),
            (0x321, 123, 45, 3)
        );
    }
    #[test]
    #[ignore = "brief ViGEm virtual Xbox and virtual DS4, physical DualSense only"]
    fn compatibility() {
        let c = polygon_probe::device::identify_key("054C:0CE6:03")
            .unwrap()
            .choice;
        for mode in [Mode::Xbox, Mode::DS4] {
            let status = Status::default();
            std::thread::scope(|scope| {
                let t = scope
                    .spawn(|| compat(mode, &c, Profile::default().compile().unwrap(), &status));
                for _ in 0..40 {
                    if t.is_finished() || status.delivered.load(Ordering::Relaxed) >= 500 {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }
                status.cancel();
                t.join().unwrap().unwrap();
                let n = status.delivered.load(Ordering::Relaxed);
                println!("{} submissions {n}", mode.name());
                assert!(n >= 500);
            });
        }
    }
}
