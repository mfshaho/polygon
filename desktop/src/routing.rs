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
    let client = Client::connect().map_err(|e| {
        Error::other(format!(
            "ViGEmBus unavailable ({e}). Check Setup and restart Windows after installation."
        ))
    })?;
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
    }
}
pub struct Route {
    pub(super) updates: Arc<engine::Updates>,
    ended: Arc<std::sync::atomic::AtomicBool>,
    pub status: Arc<Status>,
    pub profile: Profile,
    pub mode: Mode,
    thread: Option<JoinHandle<io::Result<()>>>,
}
impl Route {
    pub fn start(c: Choice, profile: Profile, mode: Mode, wake: cpui::Waker) -> io::Result<Self> {
        if !output::supported_source(&c) || c.model != profile.controller_type {
            return Err(Error::other("Unsupported source or mismatched profile"));
        }
        profile.compile().map_err(Error::other)?;
        if profile.actions.mode != mode {
            return Err(Error::other("Output settings changed"));
        }
        let status = Arc::new(Status::default());
        let s = status.clone();
        let updates = Arc::new(engine::Updates::default());
        let requests = updates.clone();
        let initial = profile.clone();
        let ended = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let signal = ended.clone();
        let thread = std::thread::Builder::new()
            .name("engine-link".into())
            .spawn(move || {
                let result = engine::connect(c.selection_id(), initial, &s, &requests);
                signal.store(true, Ordering::Release);
                wake.wake();
                result
            })?;
        Ok(Self {
            updates,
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
            t.thread().unpark();
            let _ = t.join();
        }
    }
}
pub(super) fn run(
    c: &Choice,
    profile: &Profile,
    s: &Status,
    hide: &std::sync::atomic::AtomicBool,
) -> io::Result<()> {
    let mode = profile.actions.mode;
    let pair = profile.compile().map_err(Error::other)?;
    std::thread::scope(|scope| {
        let lease = (c.model != Model::DualSenseEdge).then(|| {
            scope.spawn(|| {
                while !s.stop.load(Ordering::Acquire) {
                    if hide.load(Ordering::Acquire) {
                        if !wait_for_input(s)? {
                            break;
                        }
                        watch_visibility(c, s, hide)?;
                    } else {
                        std::thread::sleep(std::time::Duration::from_millis(60));
                    }
                }
                Ok::<_, Error>(())
            })
        });
        let run = compat(mode, c, pair, s);
        s.cancel();
        if let Some(t) = lease {
            t.join()
                .map_err(|_| Error::other("Visibility guard failed"))??;
        }
        run
    })
}
fn wait_for_input(s: &Status) -> io::Result<bool> {
    let start = std::time::Instant::now();
    while !s.stop.load(Ordering::Acquire) {
        if s.delivered.load(Ordering::Acquire) > 0 {
            return Ok(true);
        }
        if start.elapsed().as_secs() >= 10 {
            s.cancel();
            return Err(Error::other(
                "Virtual input timed out. Physical controller left visible.",
            ));
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    Ok(false)
}
#[test]
fn handoff_requires_live_output() {
    let s = Status::default();
    s.delivered.store(1, Ordering::Release);
    assert!(wait_for_input(&s).unwrap());
    s.cancel();
    assert!(!wait_for_input(&s).unwrap());
}
fn watch_visibility(
    c: &Choice,
    s: &Status,
    hide: &std::sync::atomic::AtomicBool,
) -> io::Result<()> {
    use std::{
        io::{BufRead, BufReader},
        os::windows::process::CommandExt,
        process::{Command, Stdio},
        time::Duration,
    };
    let result = (|| {
        let mut attempts = 0;
        let mut child = loop {
            if s.stop.load(Ordering::Acquire) || !hide.load(Ordering::Acquire) {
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
                    "SOURCE" => "Controller changed. Reconnect it and select the profile again.",
                    _ => {
                        "HidHide could not verify the app and device lists. Close HidHide Client and retry."
                    }
                }));
            }
            std::thread::sleep(Duration::from_millis(350 * attempts));
        };
        s.hidden.store(true, Ordering::Release);
        while !s.stop.load(Ordering::Acquire) && hide.load(Ordering::Acquire) {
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
            None,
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
    #[ignore = "one wired DualSense, temporary Xbox output, green lightbar and reset"]
    fn persistent_xbox() {
        use std::time::{Duration, Instant};
        let Outcome::Report(report) =
            automation::measure(None, Model::DualSense, 0, &Default::default()).unwrap()
        else {
            panic!("Missing DualSense")
        };
        assert_eq!(report.pipe.unwrap().port, 3);
        let before = fresh_slots();
        let mut app = Polygon::new(None);
        for (i, d) in [0.0, 0.1, 0.2].into_iter().enumerate() {
            let mut p = Profile {
                profile_name: format!("Transient {i}"),
                ..Default::default()
            };
            p.actions.enabled = true;
            p.actions.mode = Mode::Xbox;
            p.left_stick.inner_deadzone = d;
            p.right_stick.inner_deadzone = d;
            app.lib.profiles.push(p)
        }
        app.lib.last = 1;
        app.saved = app.lib.clone();
        let mut route = Route::start(
            report.choice,
            app.profile().clone(),
            Mode::Xbox,
            cpui::Waker::new(|| {}),
        )
        .unwrap();
        let start = Instant::now();
        while route.status.delivered.load(Ordering::Acquire) < 250 {
            if let Some(result) = route.finish() {
                panic!("Engine stopped: {result:?}")
            }
            assert!(start.elapsed().as_secs() < 10);
            std::thread::sleep(Duration::from_millis(20));
        }
        let live = fresh_slots();
        let ids: Vec<_> = (0..4)
            .filter(|&i| before[i].is_none() && live[i].is_some())
            .collect();
        assert_eq!(ids.len(), 1);
        let slot = ids[0];
        let status = route.status.clone();
        app.route = Some(route);
        let mut samples = 0;
        for i in [1, 2, 3, 1] {
            let prev = status.delivered.load(Ordering::Acquire);
            assert!(app.switch_saved(&i.to_string()));
            if i == 2 {
                assert!(!app.handle_close(true));
                assert!(app.shell.hide);
            }
            let r = app.route.as_ref().unwrap();
            assert_eq!(r.profile, app.lib.profiles[i]);
            assert!(Arc::ptr_eq(&r.status, &status));
            r.updates.background.store(i == 2, Ordering::Release);
            for _ in 0..100 {
                assert!(native::xinput_sticks()[slot].is_some(), "Xbox slot lost");
                samples += 1;
                std::thread::sleep(Duration::from_millis(10));
            }
            assert!(!r.updates.applying.load(Ordering::Acquire));
            let now = status.delivered.load(Ordering::Acquire);
            assert!(now > prev + 500);
            println!(
                "profile {i} slot {slot} submitted {now} peak gap {} ms",
                status.output_gap.longest_ms()
            );
        }
        status.cancel();
        let mut r = app.route.take().unwrap();
        let end = Instant::now();
        loop {
            if let Some(result) = r.finish() {
                result.unwrap();
                break;
            }
            assert!(end.elapsed().as_secs() < 5);
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(fresh_slots()[slot].is_none());
        println!("{samples} Windows checks, slot removed");
    }
    #[test]
    #[ignore = "two wired controllers, two temporary Xbox targets, DualSense RGB only"]
    fn simultaneous_xbox() {
        use std::time::Duration;
        let sleep = || std::thread::sleep(Duration::from_millis(60));
        let before = fresh_slots().map(|v| v.is_some());
        assert!(before.iter().filter(|v| !**v).count() >= 2);
        let all = polygon_probe::device::controllers().unwrap();
        let mut app = Polygon::new(None);
        app.offline = true;
        let mut live = Vec::new();
        for (model, center) in [(Model::DualSense, 110.), (Model::DualShock4, 145.)] {
            let choices: Vec<_> = all
                .iter()
                .filter(|c| c.model == model && output::supported_source(c))
                .collect();
            assert_eq!(choices.len(), 1);
            let c = choices[0];
            app.choose(c.clone());
            let outcome = automation::measure(Some(c), model, 0, &Default::default()).unwrap();
            let Outcome::Report(ref r) = outcome else {
                panic!("Missing USB measurement")
            };
            assert!(r.choice == *c);
            if model == Model::DualSense {
                assert_eq!(r.pipe.unwrap().port, 3);
            }
            println!("{} measured {:.1} Hz", model.name(), r.stats.rate());
            app.finish(Ok(outcome));
            let mut p = Profile {
                controller_type: model,
                profile_name: format!("Test {}", model.name()),
                ..Default::default()
            };
            p.left_stick.center_offset.x = center;
            p.actions.enabled = true;
            assert!(!p.actions.hide && p.actions.hz == 0 && p.actions.mode == Mode::Xbox);
            app.lib.last = app.lib.profiles.len();
            app.lib.profiles.push(p.clone());
            app.saved = app.lib.clone();
            app.changed_profile();
            let mut route =
                Route::start(c.clone(), p.clone(), Mode::Xbox, cpui::Waker::new(|| {})).unwrap();
            for _ in 0..80 {
                if let Some(r) = route.finish() {
                    panic!("Early stop {r:?}")
                }
                if route.status.delivered.load(Ordering::Acquire) > 200 {
                    break;
                }
                sleep();
            }
            assert!(route.status.delivered.load(Ordering::Acquire) > 200);
            let slots = fresh_slots();
            let prior = live
                .first()
                .map(|(_, _, _, i): &(Choice, Profile, Arc<Status>, usize)| *i);
            let new: Vec<_> = (0..4)
                .filter(|&i| !before[i] && slots[i].is_some() && Some(i) != prior)
                .collect();
            assert_eq!(new.len(), 1);
            live.push((c.clone(), p, route.status.clone(), new[0]));
            app.route = Some(route);
        }
        assert_eq!(app.output_count(), 2);
        for i in [0, 1] {
            app.choose(live[i].0.clone());
            assert!(Arc::ptr_eq(&app.route.as_ref().unwrap().status, &live[i].2));
            live[i].1.right_stick.inner_deadzone = 0.25;
            live[i].1.left_stick.center_offset.x += 6.;
            *app.profile_mut() = live[i].1.clone();
            app.saved = app.lib.clone();
            app.queue_profile();
            sleep();
            sleep();
            let start: Vec<_> = live
                .iter()
                .map(|v| v.2.delivered.load(Ordering::Acquire))
                .collect();
            let pairs: Vec<_> = live.iter().map(|v| v.1.compile().unwrap()).collect();
            let mut matched = [0; 2];
            for _ in 0..15 {
                sleep();
                let slots = fresh_slots();
                for (j, (_, _, status, slot)) in live.iter().enumerate() {
                    let raw = status.axes().unwrap();
                    let [[x, y], [u, v]] = pairs[j].apply(raw);
                    let a = [x, y, u, v].map(|t| x_axis(((t + 1.) * 127.5).round() as u8));
                    let expected = [a[0], a[1].saturating_neg(), a[2], a[3].saturating_neg()];
                    if slots[*slot]
                        .unwrap()
                        .iter()
                        .zip(expected)
                        .all(|(x, y)| x.abs_diff(y) <= 1024)
                    {
                        matched[j] += 1;
                    }
                }
            }
            for (j, (c, _, status, slot)) in live.iter().enumerate() {
                let delta = status.delivered.load(Ordering::Acquire) - start[j];
                println!(
                    "{} slot {} reports {} matched {}/15",
                    c.model.name(),
                    slot,
                    delta,
                    matched[j]
                );
                assert!(delta > 50 && matched[j] >= 8);
            }
        }
        assert!(!app.handle_close(true));
        drop(app.route.take());
        let remaining = fresh_slots();
        assert!(remaining[live[1].3].is_none() && remaining[live[0].3].is_some());
        let n = live[0].2.delivered.load(Ordering::Acquire);
        for _ in 0..7 {
            sleep();
        }
        assert!(live[0].2.delivered.load(Ordering::Acquire) > n);
        drop(app);
        assert_eq!(fresh_slots().map(|v| v.is_some()), before);
        println!("Independent stop and original XInput slots verified");
    }
    #[test]
    fn controller_picker_isolates_three_sessions() {
        let mut app = Polygon::new(None);
        app.offline = true;
        let mut statuses = vec![];
        for (port, pid) in [(3, 0x0ce6), (4, 0x09cc), (5, 0x09cc)] {
            let c = Choice {
                target: polygon_probe::usb::Target {
                    vid: 0x054c,
                    pid,
                    mi: 3,
                },
                model: Model::sony(0x054c, pid).unwrap(),
                instance: format!("test-{port}"),
                location: Some(format!("USBROOT(0)#USB({port})")),
            };
            app.choose(c.clone());
            assert_eq!(app.profile().controller_type, c.model);
            assert!(app.route.is_none());
            let mut p = Profile {
                controller_type: c.model,
                profile_name: format!("Player {}", port - 2),
                ..Default::default()
            };
            p.actions.enabled = true;
            p.actions.hide = port == 3;
            app.lib.last = app.lib.profiles.len();
            app.lib.profiles.push(p.clone());
            app.remember_profile();
            app.saved = app.lib.clone();
            app.changed_profile();
            let status = Arc::new(Status::default());
            status.delivered.store(100, Ordering::Release);
            app.route = Some(Route {
                status: status.clone(),
                updates: Default::default(),
                profile: p,
                mode: Mode::Xbox,
                thread: None,
                ended: Default::default(),
            });
            app.choices.push(c);
            statuses.push(status);
        }
        app.finish(Ok(Outcome::Choices(app.choices.clone())));
        assert_eq!(app.sessions.len(), 2);
        assert!(!app.switch_saved("1"));
        for i in [1, 0, 2, 1] {
            app.choose(app.choices[i].clone());
            assert!(Arc::ptr_eq(
                &app.route.as_ref().unwrap().status,
                &statuses[i]
            ));
            assert_eq!(app.profile().profile_name, format!("Player {}", i + 1));
            assert_eq!(app.output_count(), 3);
        }
        assert!(statuses.iter().all(|s| !s.stop.load(Ordering::Acquire)));
        crate::tests::draw(&mut app, 940, 610, 1., false);
        crate::tests::draw(&mut app, 1100, 900, 1., true);
        drop(app.route.take());
        assert!(statuses[1].stop.load(Ordering::Acquire));
        assert!(!app.handle_close(true));
        assert!(!statuses[0].stop.load(Ordering::Acquire));
        assert!(!statuses[2].stop.load(Ordering::Acquire));
        app.choose(app.choices[0].clone());
        app.choose(app.choices[1].clone());
        assert_eq!(app.profile().profile_name, "Player 2");
        drop(app);
        assert!(statuses.iter().all(|s| s.stop.load(Ordering::Acquire)));
    }
    #[test]
    fn tray_close_preserves_session() {
        let mut app = Polygon::new(None);
        app.saved.close_tray = false;
        let status = Arc::new(Status::default());
        app.route = Some(Route {
            updates: Default::default(),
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
    fn saved_switch_keeps_engine_and_rejects_device_change() {
        let mut app = Polygon::new(None);
        let mut a = Profile::default();
        a.actions.enabled = true;
        a.actions.mode = Mode::Xbox;
        let mut b = a.clone();
        b.profile_name = "Second".into();
        b.left_stick.inner_deadzone = 0.2;
        b.light_color = polygon_probe::profile::LightColor::Blue;
        let mut c = b.clone();
        c.actions.mode = Mode::DS4;
        c.profile_name = "Third".into();
        app.lib.profiles.extend([a.clone(), b.clone(), c]);
        app.lib.last = 1;
        app.saved = app.lib.clone();
        let status = Arc::new(Status::default());
        status.delivered.store(2345, Ordering::Release);
        app.route = Some(Route {
            updates: Default::default(),
            status: status.clone(),
            profile: a,
            mode: Mode::Xbox,
            ended: Default::default(),
            thread: None,
        });
        assert!(app.switch_saved("2"));
        let r = app.route.as_ref().unwrap();
        assert!(Arc::ptr_eq(&r.status, &status));
        assert_eq!(r.profile, b);
        assert!(r.updates.applying.load(Ordering::Acquire));
        assert!(!app.auto.pending);
        assert!(!app.switch_saved("3"));
        assert_eq!(app.route.as_ref().unwrap().profile, b);
        assert!(!status.stop.load(Ordering::Acquire));
        assert_eq!(status.delivered.load(Ordering::Acquire), 2345);
        assert!(app.switch_saved("0"));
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
