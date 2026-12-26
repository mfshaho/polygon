//! Sign-in restores only saved profiles on matching physical ports. No USB writes.
use super::*;
use polygon_probe::{device, output::supported_source, profile::Actions};
use std::{
    sync::{Arc, atomic::AtomicBool, mpsc},
    time::{Duration, Instant},
};
type Ready = Result<(Box<Report>, Profile), String>;
#[derive(Default)]
pub(super) struct Restore {
    pub pending: bool,
    rx: Option<mpsc::Receiver<Ready>>,
    stop: Arc<AtomicBool>,
}
impl Restore {
    pub fn measuring(&self) -> bool {
        self.rx.is_some()
    }
}
impl Drop for Restore {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}
fn profile_for(lib: &Library, c: &Choice) -> Option<Profile> {
    let key = pages::goal_key(c)?;
    let name = lib.by_port.get(&key)?;
    let mut p = lib
        .profiles
        .iter()
        .find(|p| {
            &p.profile_name == name
                && p.matches(c.model, Some(lib.alias.trim()), Some(lib.game.trim()))
        })?
        .clone();
    if let Some(a) = lib.output_by_port.get(&key) {
        p.actions = *a;
    }
    (p.actions.enabled && p.compile().is_ok()).then_some(p)
}
fn discover(lib: Library, stop: &AtomicBool, mut send: impl FnMut(Ready)) {
    let mut pending: Vec<_> = lib
        .by_port
        .iter()
        .filter_map(|(k, n)| {
            let p = lib.profiles.iter().find(|p| {
                storage::port_model(k) == Some(p.controller_type) && &p.profile_name == n
            })?;
            lib.output_by_port
                .get(k)
                .unwrap_or(&p.actions)
                .enabled
                .then_some(k.clone())
        })
        .collect();
    let start = Instant::now();
    while !pending.is_empty()
        && !stop.load(Ordering::Acquire)
        && start.elapsed() < Duration::from_secs(45)
    {
        if let Ok(all) = device::controllers() {
            pending.retain(|key| {
                if stop.load(Ordering::Acquire) {
                    return false;
                }
                let mut matches = all
                    .iter()
                    .filter(|c| supported_source(c) && pages::goal_key(c).as_ref() == Some(key));
                let Some(c) = matches.next() else {
                    return true;
                };
                if matches.next().is_some() {
                    return true;
                }
                let Some(p) = profile_for(&lib, c) else {
                    return false;
                };
                if !setup::output_ready(p.actions.mode, p.actions.hide) {
                    return true;
                }
                match automation::measure(Some(c), c.model, 0, stop) {
                    Ok(Outcome::Report(r)) if automation::agrees(&r, p.actions.hz) => {
                        send(Ok((r, p)))
                    }
                    Ok(Outcome::Report(_)) => send(Err(format!(
                        "{} needs a different USB rate. Apply manually.",
                        controllers::label(c)
                    ))),
                    Err(e) => send(Err(format!(
                        "{} could not resume. {e}",
                        controllers::label(c)
                    ))),
                    _ => {}
                }
                false
            });
        }
        if !pending.is_empty() {
            std::thread::sleep(Duration::from_millis(500));
        }
    }
    if !pending.is_empty() && !stop.load(Ordering::Acquire) {
        send(Err(
            "Some saved ports or drivers were unavailable. Check Controller and Setup.".into(),
        ));
    }
}
impl Polygon {
    pub(super) fn poll_restore(&mut self, wake: cpui::Waker) {
        if std::mem::take(&mut self.startup_restore.pending) {
            let (tx, rx) = mpsc::sync_channel(65);
            let stop = self.startup_restore.stop.clone();
            let lib = self.saved.clone();
            let signal = wake.clone();
            self.startup_restore.rx = Some(rx);
            std::thread::spawn(move || {
                discover(lib, &stop, |item| {
                    let _ = tx.try_send(item);
                    signal.wake();
                });
                drop(tx);
                signal.wake();
            });
        }
        while let Some(rx) = &self.startup_restore.rx {
            match rx.try_recv() {
                Ok(Ok((report, p))) => self.restore_one(report, p, wake.clone()),
                Ok(Err(e)) => self.notice = e,
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => self.startup_restore.rx = None,
            }
        }
    }
    fn restore_one(&mut self, mut report: Box<Report>, p: Profile, wake: cpui::Waker) {
        let c = report.choice.clone();
        let current = self.selected.as_ref() == Some(&c);
        if !self.saved.restore
            || !self.saved.resume_output
            || profile_for(&self.saved, &c).as_ref() != Some(&p)
            || self.sessions.iter().any(|s| s.choice == c)
            || current
                && (self.route.is_some()
                    || self.auto.pending
                    || self
                        .job
                        .as_ref()
                        .is_some_and(|j| !matches!(j.work, Work::Measure(_) | Work::Live)))
            || !setup::output_ready(p.actions.mode, p.actions.hide)
        {
            return;
        }
        let mode = p.actions.mode;
        let route = match routing::Route::start(c.clone(), p, mode, wake.clone()) {
            Ok(r) => r,
            Err(e) => {
                self.notice = e.to_string();
                return;
            }
        };
        let removed = Arc::new(AtomicBool::new(false));
        let watch = polygon_probe::notify::Watch::register(
            &c.instance,
            removed.clone(),
            Some(Box::new(move || wake.wake())),
        )
        .ok();
        if !report.connected.is_empty() {
            self.choices = std::mem::take(&mut report.connected);
        }
        if current {
            self.requested = None;
            if let Some(j) = &self.job {
                j.cancel();
            }
            self.watch = watch;
            self.removed = removed;
            self.report = Some(report);
            self.route = Some(route);
            self.mode = mode;
            self.manual_hide = self.route.as_ref().is_some_and(|r| r.profile.actions.hide);
        } else {
            route.updates.background.store(true, Ordering::Release);
            self.sessions.push(controllers::Session {
                choice: c.clone(),
                route,
                report: Some(report),
                watch,
                removed,
            });
            if self.selected.is_none()
                && !self.auto.pending
                && self.job.is_none()
                && self.requested.is_none()
            {
                self.choose(c);
            }
        }
        self.shell.refresh = true;
    }
    fn remember_session(&mut self, c: &Choice, name: String, mut actions: Actions, enabled: bool) {
        let Some(key) = pages::goal_key(c) else {
            return;
        };
        let Some(i) = self
            .saved
            .profiles
            .iter()
            .position(|p| p.controller_type == c.model && p.profile_name == name)
        else {
            return;
        };
        let mut next = self.saved.clone();
        next.remember(key.clone(), i);
        if !next.by_port.contains_key(&key) {
            return;
        }
        actions.enabled = enabled;
        next.output_by_port.insert(key.clone(), actions);
        if let Some(dir) = &self.dir
            && let Err(e) = next.save(dir)
        {
            self.notice = format!("Output changed but startup state could not be saved. {e}");
            return;
        }
        self.saved = next;
        self.lib.by_port.insert(key.clone(), name);
        self.lib.output_by_port.insert(key, actions);
    }
    pub(super) fn remember_selected_output(&mut self) {
        if let (Some(c), Some(r)) = (self.selected.clone(), self.route.as_ref()) {
            self.remember_session(&c, r.profile.profile_name.clone(), r.profile.actions, true);
        }
    }
    pub(super) fn stop_selected(&mut self) {
        if let Some(c) = self.selected.clone() {
            self.session_action(&c, None);
        }
    }
    pub(super) fn session_action(&mut self, c: &Choice, hide: Option<bool>) {
        if hide == Some(true) && !setup::output_ready(routing::Mode::Xbox, true) {
            self.notice = "HidHide unavailable. Check Setup.".into();
            return;
        }
        let Some(r) = (if self.selected.as_ref() == Some(c) {
            self.route.as_mut()
        } else {
            self.sessions
                .iter_mut()
                .find(|s| &s.choice == c)
                .map(|s| &mut s.route)
        }) else {
            return;
        };
        if let Some(h) = hide {
            let mut p = r.profile.clone();
            p.actions.hide = h;
            if p.compile().is_err() {
                self.notice = "Hiding unsupported on this controller.".into();
                return;
            }
            if let Err(e) = r.updates.submit(&p) {
                self.notice = e.to_string();
                return;
            }
            r.profile = p;
        } else {
            r.status.cancel();
        }
        let p = r.profile.clone();
        if self.selected.as_ref() == Some(c) {
            self.manual_hide = p.actions.hide;
            self.auto = Default::default();
        }
        self.remember_session(c, p.profile_name, p.actions, hide.is_some());
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn output_overrides_follow_port_and_stop() {
        let mut app = Polygon::new(None);
        app.offer_preset();
        let mut c = Choice {
            model: Model::DualSense,
            instance: "fixture".into(),
            target: polygon_probe::device::qualification::DUALSENSE,
            location: Some("USBROOT(0)#USB(3)".into()),
        };
        let p = app.lib.profiles[1].clone();
        app.remember_session(&c, p.profile_name.clone(), p.actions, true);
        assert_eq!(profile_for(&app.saved, &c), Some(p.clone()));
        let other = c.clone();
        c.location = Some("USBROOT(0)#USB(5)".into());
        assert!(profile_for(&app.saved, &c).is_none());
        let mut a = p.actions;
        a.hide = false;
        app.remember_session(&c, p.profile_name.clone(), a, true);
        assert!(!profile_for(&app.saved, &c).unwrap().actions.hide);
        assert!(profile_for(&app.saved, &other).unwrap().actions.hide);
        app.remember_session(&other, p.profile_name.clone(), p.actions, false);
        assert!(profile_for(&app.saved, &other).is_none());
        assert!(profile_for(&app.saved, &c).is_some());
        app.saved.validate().unwrap();
    }
    #[test]
    #[ignore = "read-only staged startup check against connected USB port assignments"]
    fn verify_bound_profiles() {
        let dir = std::path::PathBuf::from(std::env::var_os("POLYGON_CHECK_BINDINGS").unwrap());
        let lib = Library::load(&dir).unwrap();
        assert!(lib.restore && lib.resume_output && lib.start_hidden);
        let mut models = Vec::new();
        for c in device::controllers()
            .unwrap()
            .into_iter()
            .filter(supported_source)
        {
            if let Some(p) = profile_for(&lib, &c) {
                assert!(
                    p.actions.hide && p.actions.hz == 0 && p.actions.mode == routing::Mode::Xbox
                );
                models.push(c.model);
            }
        }
        assert!(
            models.contains(&Model::DualSense)
                && models.contains(&Model::DualShock4)
                && models.len() == 2
        );
    }
}
