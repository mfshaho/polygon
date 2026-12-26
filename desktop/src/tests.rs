use super::*;
use cpui::{Context, Offscreen};
use std::sync::atomic::AtomicBool;
#[test]
fn startup_restores_only_committed_selection() {
    use polygon_probe::profile::LightColor;
    let dir = std::env::temp_dir().join(format!(
        "polygon-resume-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let mut a = Polygon::new(Some(dir.clone()));
    a.offer_preset();
    a.lib.restore = true;
    a.lib.start_hidden = true;
    a.lib.profiles[1].actions.hide = true;
    a.lib.profiles[1].light_color = LightColor::Blue;
    a.save();
    a.lib.last = 1;
    a.changed_profile();
    a.queue_profile();
    let mut b = Polygon::new(Some(dir.clone()));
    b.resume_saved();
    assert!(!b.auto.pending);
    assert_eq!(b.lib.last, 1);
    b.lib.resume_output = true;
    b.save();
    let mut c = Polygon::new(Some(dir.clone()));
    c.resume_saved();
    assert!(c.started && c.auto.pending && c.profile().actions.hide);
    assert_eq!(c.profile().light_color, LightColor::Blue);
    c.lib.last = 0;
    c.changed_profile();
    c.queue_profile();
    let mut d = Polygon::new(Some(dir.clone()));
    d.resume_saved();
    assert!(!d.auto.pending);
    assert_eq!(d.profile().light_color, LightColor::Green);
    for file in ["library.json", "library.bak"] {
        std::fs::remove_file(dir.join(file)).unwrap();
    }
    std::fs::remove_dir(dir).unwrap();
}
pub(crate) fn draw(app: &mut Polygon, w: u32, h: u32, scale: f32, export: bool) {
    let mut c = Context::new(theme());
    let mut t = Offscreen::new(w as f32, h as f32, scale).unwrap();
    for _ in 0..4 {
        c.frame(&mut t, app);
    }
    let s = t.snapshot();
    assert!(s.pixels.iter().any(|c| *c & 0xffffff == 0x39e85b));
    if export {
        let buf: Vec<u8> = s.pixels.iter().flat_map(|n| n.to_le_bytes()).collect();
        std::fs::write(format!("target/page{}-{}.raw", app.page, w), buf).unwrap()
    }
}
#[test]
fn screens() {
    let mut app = Polygon::new(None);
    app.offline = true;
    app.page = 4;
    draw(&mut app, 940, 1700, 1., true);
    for i in 0..TABS.len() {
        app.page = i;
        draw(&mut app, 940, 610, 1., matches!(i, 6 | 7));
        for scale in [1.25, 1.5, 2.] {
            draw(&mut app, 1100, 730, scale, false);
        }
    }
    for n in [16, 20, 24, 32, 48, 64, 80] {
        assert_eq!(mark(n).rgba().len(), (4 * n * n) as usize)
    }
}
#[test]
#[ignore = "explicit hardware opt-in"]
fn physical_screens() {
    let mut app = Polygon::new(None);
    app.offline = true;
    let choices = polygon_probe::device::controllers().unwrap();
    assert!(!choices.is_empty());
    for c in choices {
        let result = worker::run(
            Some(&c),
            Work::Measure(2),
            30,
            &AtomicBool::new(false),
            |_| {},
        )
        .unwrap();
        app.finish(Ok(result));
        let r = app.report.as_ref().unwrap();
        assert!(r.choice == c);
        println!(
            "{} {:.2} Hz location available {}",
            c.model.name(),
            r.stats.rate(),
            c.location.is_some()
        );
    }
    for i in 0..TABS.len() {
        app.page = i;
        draw(&mut app, 1100, 730, 1., true);
        draw(&mut app, 940, 610, 1., true);
    }
}
pub(crate) fn click(c: &mut Context, t: &mut Offscreen, a: &mut Polygon, x: f32, y: f32) {
    c.input.pointer = Some((x, y));
    c.frame(t, a);
    c.input.pressed = true;
    c.input.down = true;
    c.frame(t, a);
    c.input.down = false;
    c.input.released = true;
    c.frame(t, a);
    c.frame(t, a);
}
#[test]
fn interaction() {
    let mut a = Polygon::new(None);
    a.offline = true;
    let mut c = Context::new(theme());
    let mut t = Offscreen::new(1100., 730., 1.).unwrap();
    for _ in 0..4 {
        c.frame(&mut t, &mut a);
    }
    assert!(!c.frame(&mut t, &mut a).repaint);
    click(&mut c, &mut t, &mut a, 80., 166.);
    assert_eq!(a.page, 1);
    click(&mut c, &mut t, &mut a, 405., 203.);
    assert!(a.profile().left_stick.inner_deadzone > 0.);
    assert_eq!(a.profile().right_stick.inner_deadzone, 0.);
    assert!(!a.close_requested(Window::MAIN));
    a.confirm = false;
    click(&mut c, &mut t, &mut a, 80., 215.);
    assert_eq!(a.page, 2);
    click(&mut c, &mut t, &mut a, 80., 261.);
    assert_eq!(a.page, 5);
    click(&mut c, &mut t, &mut a, 80., 307.);
    assert_eq!(a.page, 3);
    click(&mut c, &mut t, &mut a, 80., 652.);
    assert_eq!(a.page, 4);
    click(&mut c, &mut t, &mut a, 252., 144.);
    assert!(!a.lib.check);
}
#[test]
fn keyboard_nav() {
    let mut a = Polygon::new(None);
    a.offline = true;
    let mut c = Context::new(theme());
    let mut t = Offscreen::new(1100., 730., 1.).unwrap();
    for _ in 0..4 {
        c.frame(&mut t, &mut a);
    }
    for k in [cpui::Key::Tab, cpui::Key::Tab, cpui::Key::Enter] {
        c.input.push_key(k);
        c.frame(&mut t, &mut a);
    }
    assert_eq!(a.page, 1);
}
#[test]
fn library_and_bindings() {
    let dir = std::env::temp_dir().join(format!(
        "polygon-test-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let mut a = Polygon::new(Some(dir.clone()));
    a.add(a.profile().clone());
    assert_eq!(a.lib.last, 1);
    a.profile_mut().device = Some("pad".into());
    a.profile_mut().game = Some("sim".into());
    assert!(!a.lib.active(Model::DualSense));
    a.lib.game = "sim".into();
    a.lib.alias = "pad".into();
    a.lib.restore = true;
    a.lib.start_hidden = true;
    a.lib.close_tray = true;
    a.lib.minimize_tray = true;
    a.lib.notifications = true;
    assert!(a.lib.active(Model::DualSense));
    a.save();
    a.lib.fps = 10;
    a.save();
    let b = Polygon::new(Some(dir.clone()));
    assert_eq!(b.lib.last, 1);
    assert!(b.lib == a.lib);
    let exported = dir.join("test.json");
    a.profile().save(&exported).unwrap();
    a.add(Profile::load(&exported).unwrap());
    assert_eq!(a.lib.profiles.len(), 3);
    a.lib.profiles[2].profile_name = "Default".into();
    assert!(a.lib.save(&dir).is_err());
    assert!(Library::load(&dir).unwrap() == b.lib);
    for name in ["test.json", "library.json", "library.bak"] {
        std::fs::remove_file(dir.join(name)).unwrap()
    }
    std::fs::remove_dir(dir).unwrap()
}
#[test]
fn linked_drag_and_discard() {
    let mut a = Polygon::new(None);
    a.offline = true;
    a.page = 1;
    a.profile_mut().left_stick.curve_type = polygon_probe::stick::Curve::Custom;
    a.profile_mut().left_stick.curve_points = vec![[0., 0.], [0.5, 0.5], [1., 1.]];
    a.recompile();
    let mut c = Context::new(theme());
    let mut t = Offscreen::new(1100., 730., 1.).unwrap();
    for _ in 0..4 {
        c.frame(&mut t, &mut a);
    }
    click(&mut c, &mut t, &mut a, 359., 94.);
    assert!(a.profile().linked);
    c.input.pointer = Some((428., 507.));
    c.frame(&mut t, &mut a);
    c.input.pressed = true;
    c.input.down = true;
    c.frame(&mut t, &mut a);
    c.input.pointer = Some((451., 486.));
    c.frame(&mut t, &mut a);
    c.input.released = true;
    c.input.down = false;
    c.frame(&mut t, &mut a);
    assert!(a.profile().left_stick.curve_points[1][1] > 0.6);
    assert_eq!(
        a.profile().left_stick.curve_points,
        a.profile().right_stick.curve_points
    );
    let prior = a.profile().clone();
    let mut rest = polygon_probe::calibration::Rest::default();
    for _ in 0..500 {
        rest.push([125, 126, 127, 128]);
    }
    a.finish(Ok(Outcome::Center(rest.finish(2.).unwrap())));
    for _ in 0..3 {
        c.frame(&mut t, &mut a);
    }
    assert!(a.cal.is_some());
    assert_eq!(&prior, a.profile());
    click(&mut c, &mut t, &mut a, 842., 572.);
    assert!(a.cal.is_none());
    assert_eq!(&prior, a.profile());
}
#[test]
fn disconnected_state() {
    let mut a = Polygon::new(None);
    a.offline = true;
    a.raw = Some([127; 4]);
    a.finish(Err(std::io::Error::other("disconnected")));
    assert!(a.raw.is_none() && a.report.is_none());
    draw(&mut a, 940, 610, 1., false);
}
#[test]
#[ignore = "explicit hardware opt-in"]
fn physical_preview() {
    let choices = polygon_probe::device::controllers().unwrap();
    assert!(!choices.is_empty());
    for choice in choices {
        let cancel = AtomicBool::new(false);
        let mut seen = false;
        let output = worker::run(Some(&choice), Work::Live, 30, &cancel, |p| {
            seen = true;
            std::hint::black_box(p.raw);
            cancel.store(true, Ordering::Release)
        })
        .unwrap();
        assert!(seen && matches!(output, Outcome::Stopped));
    }
}
#[test]
fn controller_and_port_isolation() {
    let mut a = Polygon::new(None);
    let mut choices = vec![];
    for pid in [0x05c4, 0x09cc, 0x0ce6, 0x0df2] {
        let target = polygon_probe::usb::Target {
            vid: 0x054c,
            pid,
            mi: 3,
        };
        let c = Choice {
            model: Model::sony(target.vid, pid).unwrap(),
            target,
            instance: String::from("test"),
            location: Some("ROOT#USB(3)".into()),
        };
        choices.push(c.clone());
        a.choose(c.clone());
        assert!(!a.active());
        assert!(a.lib.active(c.model));
        let mut other = c.clone();
        other.location = Some("OTHER#USB(3)".into());
        assert_ne!(pages::goal_key(&c), pages::goal_key(&other));
        other.location = None;
        assert!(pages::goal_key(&other).is_none());
        a.lib.goals.insert(pages::goal_key(&c).unwrap(), 1000);
    }
    assert_eq!(a.lib.goals.len(), 4);
    a.add(Profile {
        controller_type: Model::DualSenseEdge,
        ..Profile::default()
    });
    assert!(a.lib.active(Model::DualSenseEdge));
    assert!(a.lib.validate().is_ok());
    a.finish(Ok(Outcome::Choices(choices)));
    assert!(a.selected.is_some() && !a.active() && !a.live());
    let json = serde_json::to_vec(&a.lib).unwrap();
    assert!(serde_json::from_slice::<Library>(&json).unwrap() == a.lib);
    a.lib.goals.insert("invalid".into(), 333);
    assert!(a.lib.validate().is_err());
}

#[test]
#[ignore = "explicit read-only DualSense qualification"]
fn wired_dualsense_only() {
    let choices = polygon_probe::device::controllers().unwrap();
    let selected: Vec<_> = choices
        .iter()
        .filter(|c| c.target == polygon_probe::device::qualification::DUALSENSE)
        .collect();
    assert_eq!(selected.len(), 1);
    let outcome = worker::run(
        Some(selected[0]),
        Work::Measure(5),
        30,
        &AtomicBool::new(false),
        |_| {},
    )
    .unwrap();
    let Outcome::Report(r) = &outcome else {
        panic!("Missing report")
    };
    assert!(r.choice == *selected[0]);
    assert_ne!(
        r.topology,
        polygon_probe::device::qualification::Status::Unknown
    );
    println!("{} {:.3} Hz", r.topology.description(), r.stats.rate());
    let mut app = Polygon::new(None);
    app.offline = true;
    app.page = 2;
    app.finish(Ok(outcome));
    draw(&mut app, 940, 610, 1., false);
    draw(&mut app, 1100, 730, 1.5, false);
    app.page = 5;
    draw(&mut app, 940, 610, 1., false);
    draw(&mut app, 1100, 730, 1., false);
}

#[test]
fn preset_and_bindings() {
    let mut a = Polygon::new(None);
    a.offer_preset();
    a.offer_preset();
    assert_eq!(a.lib.profiles.len(), 6);
    assert!(a.switch_saved("1"));
    assert!(a.auto.pending);
    assert_eq!(a.profile().actions.hz, 0);
    assert_eq!(a.profile().left_stick.inner_deadzone, 0.105);
    assert!(a.profile().actions.hide);
    let mut p = a.profile().clone();
    p.actions.hz = 8000;
    assert!(p.compile().is_err());
    p.actions.hz = 500;
    p.actions.hide = true;
    assert_eq!(Profile::parse(&serde_json::to_vec(&p).unwrap()).unwrap(), p);
    assert!(a.switch_saved("0"));
    assert!(!a.auto.pending);
    a.page = 3;
    draw(&mut a, 940, 610, 1., true);
}
#[test]
#[ignore = "wired DualSense with temporary Xbox output"]
fn selected_profile_preview() {
    use std::time::Duration;
    let mut a = Polygon::new(None);
    a.started = true;
    a.offer_preset();
    a.lib.profiles[1].actions.hide = false;
    a.saved = a.lib.clone();
    assert!(a.switch_saved("1") && a.auto.pending);
    let outcome = automation::measure(None, Model::DualSense, 0, &AtomicBool::new(false)).unwrap();
    let Outcome::Report(report) = &outcome else {
        panic!("No measurement")
    };
    assert_eq!(report.pipe.unwrap().pipe, 4);
    assert!((report.stats.rate() - 1000.).abs() <= 20.);
    a.finish(Ok(outcome));
    a.start_verified(cpui::Waker::new(|| {}));
    let s = a.route.as_ref().unwrap().status.clone();
    for _ in 0..60 {
        if s.delivered.load(Ordering::Acquire) > 100 {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(s.delivered.load(Ordering::Acquire) > 0);
    assert!(s.axes().is_some());
    for page in [0, 1] {
        a.page = page;
        a.raw = None;
        draw(&mut a, 1100, 730, 1., true);
        assert!(a.raw.is_some() && !a.trail.is_empty());
    }
    assert!(a.switch_saved("0"));
    assert!(s.stop.load(Ordering::Acquire));
    drop(a.route.take());
}

#[test]
fn quick_profiles_are_drafts() {
    let mut app = Polygon::new(None);
    for mode in [routing::Mode::Xbox, routing::Mode::DS4] {
        app.quick_profile(mode);
        let p = app.profile();
        assert_eq!(p.controller_type, Model::DualSense);
        assert_eq!(p.actions.mode, mode);
        assert!(p.actions.enabled && !p.actions.hide);
        assert_eq!(p.actions.hz, 0);
        assert!(!app.auto.pending && app.route.is_none());
        assert!(p.compile().is_ok());
    }
}

#[test]
fn model_drafts_are_isolated() {
    let mut app = Polygon::new(None);
    app.page = 3;
    let original = app.profile().clone();
    for model in [Model::DualShock4, Model::DualSenseEdge, Model::DualSense] {
        app.new_model = model;
        draw(&mut app, 940, 610, 1., false);
        app.create_for_model();
        assert_eq!(app.profile().controller_type, model);
        assert!(app.profile().actions.enabled);
        assert!(app.profile().compile().is_ok());
        assert!(!app.auto.pending && app.route.is_none());
        assert_eq!(app.lib.profiles[0], original);
        draw(&mut app, 940, 610, 1., false);
    }
}

#[test]
fn deletion_is_durable_and_preserves_default() {
    let dir = std::env::temp_dir().join(format!(
        "polygon-delete-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let mut app = Polygon::new(Some(dir.clone()));
    app.offer_preset();
    assert!(app.delete_profile().is_err());
    app.save();
    app.lib.last = 1;
    app.lib.fps = 10;
    app.delete_profile().unwrap();
    assert_eq!(app.lib.fps, 10);
    assert_eq!(app.lib.last, 0);
    let mut again = Polygon::new(Some(dir.clone()));
    again.offer_preset();
    assert_eq!(again.lib.profiles.len(), 5);
    assert_eq!(again.profile().profile_name, "Default");
    assert_eq!(again.lib.fps, 30);
    again.new_model = Model::DualShock4;
    again.create_for_model();
    again.delete_profile().unwrap();
    assert_eq!(again.lib.profiles.len(), 5);
    for name in ["library.json", "library.bak"] {
        std::fs::remove_file(dir.join(name)).unwrap();
    }
    std::fs::remove_dir(dir).unwrap();
}

#[test]
fn compatibility_profiles() {
    for model in [Model::DualShock4, Model::DualSenseEdge] {
        let mut a = Polygon::new(None);
        a.offline = true;
        a.new_model = model;
        a.create_for_model();
        assert_eq!(a.profile().actions.mode, routing::Mode::Xbox);
        for mode in [routing::Mode::Xbox, routing::Mode::DS4] {
            a.profile_mut().actions.mode = mode;
            a.save();
            a.saved = a.lib.clone();
            a.queue_profile();
            assert!(a.auto.pending);
            a.auto = Default::default();
            let mut p = a.profile().clone();
            p.actions.hz = 500;
            assert!(p.compile().is_err());
            p.actions.hz = 0;
            p.actions.hide = true;
            assert_eq!(p.compile().is_ok(), model == Model::DualShock4);
        }
        a.page = 3;
        draw(&mut a, 1100, 800, 1., model == Model::DualShock4);
        a.page = 5;
        draw(&mut a, 940, 610, 1., false);
    }
}
#[test]
fn previous_library_migrates_without_activating_a_new_target() {
    let mut data = serde_json::to_value(Library::default()).unwrap();
    data["profiles"][0]["actions"] = serde_json::json!({"mode":"DualSense","enabled":true,"feedback":true,"audio":true,"hz":500,"hide":true});
    let old: Library = serde_json::from_value(data.clone()).unwrap();
    old.validate().unwrap();
    let a = old.profiles[0].actions;
    assert!(!a.enabled && a.hz == 500 && a.hide);
    assert_eq!(a.mode, routing::Mode::Xbox);
    assert!(!serde_json::to_string(&old).unwrap().contains("feedback"));
    data["profiles"][0]["actions"]["mode"] = "Other".into();
    assert!(serde_json::from_value::<Library>(data).is_err());
}
#[test]
fn wz_preserves_custom_copy() {
    let mut a = Polygon::new(None);
    a.offer_preset();
    let p = &mut a.lib.profiles[1];
    assert_eq!(p.profile_name, "WZ Pro v1");
    assert_eq!(p.actions.mode, routing::Mode::Xbox);
    assert_eq!(p.left_stick.outer_deadzone, 0.5);
    p.left_stick.outer_deadzone = 0.75;
    a.offer_preset();
    assert_eq!(a.lib.profiles.len(), 6);
    assert_eq!(a.lib.profiles[1].left_stick.outer_deadzone, 0.75);
}
#[test]
#[ignore = "explicit live two-device visibility test only"]
fn paired_visibility() {
    use polygon_probe::device;
    use std::{
        thread::sleep,
        time::{Duration, Instant},
    };
    let mut app = Polygon::new(None);
    app.offline = true;
    let devices = device::controllers().unwrap();
    let mut pair = vec![];
    for (m, port) in [(Model::DualSense, 3), (Model::DualShock4, 4)] {
        let v: Vec<_> = devices
            .iter()
            .filter(|c| c.model == m && polygon_probe::output::supported_source(c))
            .collect();
        assert_eq!(v.len(), 1);
        let c = v[0].clone();
        assert!(
            c.location
                .as_ref()
                .unwrap()
                .ends_with(&format!("#USB({port})"))
        );
        pair.push(c);
    }
    if std::env::var_os("POLYGON_VISIBILITY_PROBE").is_some() {
        let visible = pair
            .iter()
            .map(|c| match device::open_controller(c) {
                Ok(_) => '1',
                Err(e) if e.raw_os_error() == Some(5) => '0',
                Err(e) => panic!("unexpected open error: {e}"),
            })
            .collect::<String>();
        println!("VISIBLE={visible}");
        return;
    }
    let verify = |expected: &str| {
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "tests::paired_visibility",
                "--exact",
                "--ignored",
                "--nocapture",
            ])
            .env("POLYGON_VISIBILITY_PROBE", "1")
            .output()
            .unwrap();
        assert!(out.status.success(), "Visibility probe failed");
        let lines = String::from_utf8(out.stdout).unwrap();
        assert!(
            lines
                .lines()
                .any(|line| line == format!("VISIBLE={expected}")),
            "Unexpected visibility"
        );
        println!("External opens DualSense/DS4 {expected}");
    };
    verify("11");
    if std::env::var_os("POLYGON_VERIFY_CLEAN").is_some() {
        return;
    }
    assert!(std::env::var_os("POLYGON_TEST_ENGINE").is_some());
    app.lib.restore = true;
    app.lib.resume_output = true;
    for (i, c) in pair.iter().enumerate() {
        let mut p = Profile {
            controller_type: c.model,
            profile_name: format!("Test {i}"),
            ..Default::default()
        };
        p.actions.enabled = true;
        p.actions.hide = true;
        app.lib.profiles.push(p);
        app.lib.remember(pages::goal_key(c).unwrap(), i + 1);
    }
    app.saved = app.lib.clone();
    app.resume_saved();
    let wait = |app: &mut Polygon, hidden: [bool; 2]| {
        let start = Instant::now();
        loop {
            app.poll_restore(cpui::Waker::new(|| {}));
            app.poll_sessions();
            if let Some(result) = app.route.as_mut().and_then(routing::Route::finish) {
                panic!("Foreground stopped {result:?}");
            }
            if pair.iter().enumerate().all(|(i, c)| {
                let r = if app.selected.as_ref() == Some(c) {
                    app.route.as_ref()
                } else {
                    app.sessions
                        .iter()
                        .find(|v| &v.choice == c)
                        .map(|s| &s.route)
                };
                r.is_some_and(|r| {
                    r.status.delivered.load(Ordering::Acquire) > 50
                        && r.status.hidden.load(Ordering::Acquire) == hidden[i]
                })
            }) {
                break;
            }
            assert!(
                start.elapsed().as_secs() < 13,
                "Visibility timeout. {} sessions. {}",
                app.output_count(),
                app.notice
            );
            sleep(Duration::from_millis(50));
        }
    };
    wait(&mut app, [true, true]);
    verify("00");
    for (i, hide, flags, expected) in [
        (0, false, [false, true], "10"),
        (0, true, [true, true], "00"),
        (1, false, [true, false], "01"),
        (1, true, [true, true], "00"),
    ] {
        app.session_action(&pair[i], Some(hide));
        wait(&mut app, flags);
        verify(expected);
    }
    assert_eq!(app.output_count(), 2);
    println!("READY_FOR_FORCED_EXIT");
    use std::io::Write;
    std::io::stdout().flush().unwrap();
    sleep(Duration::from_secs(15));
}
#[test]
fn every_model_has_its_own_protected_default_and_optional_wz() {
    let dir = std::env::temp_dir().join(format!(
        "polygon-models-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let mut app = Polygon::new(Some(dir.clone()));
    app.offer_preset();
    let original = app.lib.profiles[1].clone();
    let keys = ["054C:0CE6:03@A", "054C:09CC:03@B", "054C:0DF2:03@C"];
    for (m, k) in storage::MODELS.into_iter().zip(keys) {
        app.lib.last = app.lib.default_index(m).unwrap();
        assert!(app.delete_profile().is_err());
        assert!(!app.profile().actions.enabled);
        let i = app
            .lib
            .profiles
            .iter()
            .position(|p| p.controller_type == m && p.profile_name == storage::WZ)
            .unwrap();
        let p = &app.lib.profiles[i];
        assert_eq!(p.left_stick, original.left_stick);
        assert_eq!(p.right_stick, original.right_stick);
        assert_eq!(p.actions.hide, m != Model::DualSenseEdge);
        assert!(!app.lib.protected(i));
        app.lib.remember(k.into(), i);
        app.lib.output_by_port.insert(k.into(), original.actions);
    }
    app.save();
    app.lib.last = app
        .lib
        .profiles
        .iter()
        .position(|p| p.controller_type == Model::DualShock4 && p.profile_name == storage::WZ)
        .unwrap();
    app.delete_profile().unwrap();
    assert_eq!(app.profile().controller_type, Model::DualShock4);
    assert!(storage::is_default(app.profile()));
    let mut reloaded = Library::load(&dir).unwrap();
    reloaded.seed_models().unwrap();
    assert_eq!(reloaded.profiles.len(), 5);
    for (m, k) in storage::MODELS.into_iter().zip(keys) {
        assert!(reloaded.default_index(m).is_some());
        assert_eq!(reloaded.by_port.contains_key(k), m != Model::DualShock4);
        assert_eq!(
            reloaded.output_by_port.contains_key(k),
            m != Model::DualShock4
        );
        assert_eq!(
            reloaded
                .profiles
                .iter()
                .any(|p| p.controller_type == m && p.profile_name == storage::WZ),
            m != Model::DualShock4
        );
    }
    for f in ["library.json", "library.bak"] {
        std::fs::remove_file(dir.join(f)).unwrap();
    }
    std::fs::remove_dir(dir).unwrap();
}
#[test]
fn migration_clones_edited_tuning_without_replacing_saved_profiles() {
    let mut l = Library::default();
    let mut wz = Profile::parse(include_bytes!("wz-pro.json")).unwrap();
    wz.left_stick.outer_deadzone = 0.78;
    wz.actions.hz = 1000;
    l.profiles.push(wz);
    l.last = 1;
    l.remember("054C:0CE6:03@A".into(), 1);
    let existing = l.clone();
    l.seed_models().unwrap();
    assert_eq!(l.profiles[..2], existing.profiles);
    assert_eq!(l.by_port, existing.by_port);
    assert_eq!(l.last, 1);
    for p in l
        .profiles
        .iter()
        .skip(2)
        .filter(|p| p.profile_name == storage::WZ)
    {
        assert_eq!(p.left_stick.outer_deadzone, 0.78);
        assert_eq!(p.actions.hz, 0);
    }
    let before = l.clone();
    l.seed_models().unwrap();
    assert!(l == before);
}
#[test]
#[ignore = "stage an explicit backup into a new folder without modifying the source"]
fn stage_model_library() {
    let source = PathBuf::from(std::env::var_os("POLYGON_LIBRARY_COPY").unwrap());
    let dest = source.join("candidate");
    std::fs::create_dir(&dest).unwrap();
    let before = Library::load(&source).unwrap();
    let mut after = before.clone();
    after.seed_models().unwrap();
    for m in storage::MODELS {
        assert!(after.default_index(m).is_some());
        assert!(
            after
                .profiles
                .iter()
                .any(|p| p.controller_type == m && p.profile_name == storage::WZ)
        );
    }
    assert_eq!(after.profiles[..before.profiles.len()], before.profiles);
    assert_eq!(after.by_port, before.by_port);
    assert_eq!(after.output_by_port, before.output_by_port);
    assert_eq!(after.last, before.last);
    after.save(&dest).unwrap();
    assert!(Library::load(&dest).unwrap() == after);
}
