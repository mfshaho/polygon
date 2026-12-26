use super::*;
use polygon_probe::device;
use std::{
    io::{self, Error},
    sync::atomic::AtomicBool,
};
#[derive(Default)]
pub(super) struct Activation {
    resume: bool,
    pub pending: bool,
    profile: Option<Profile>,
    verified: bool,
    pub(super) failed: Option<String>,
}
pub(super) fn agrees(r: &Report, hz: u32) -> bool {
    hz == 0
        || r.pipe.is_some_and(|p| {
            p.speed.period(p.pipe) == Some(1_000_000 / hz)
                && (r.stats.rate() / hz as f64 - 1.).abs() <= 0.02
        })
}
pub(super) fn measure(
    selected: Option<&Choice>,
    model: Model,
    rate: u32,
    stop: &AtomicBool,
) -> io::Result<Outcome> {
    if model != Model::DualSense && rate != 0 {
        return Err(Error::other("Rate changes require a DualSense"));
    }
    let available: Vec<_> = device::controllers()?
        .into_iter()
        .filter(|c| {
            selected.is_none_or(|s| s == c)
                && c.model == model
                && polygon_probe::output::supported_source(c)
        })
        .collect();
    let [c] = available.as_slice() else {
        if selected.is_some() {
            return Err(Error::other(
                "Selected controller changed. Scan USB and select it again.",
            ));
        }
        return Err(Error::other(format!(
            "Connect exactly one wired {}",
            model.name()
        )));
    };
    let read = || worker::run(Some(c), Work::Measure(1), 30, stop, |_| {});
    let first = read()?;
    if let Outcome::Report(r) = &first
        && !agrees(r, rate)
        && !stop.load(Ordering::Acquire)
    {
        if !r
            .pipe
            .is_some_and(|p| p.port == 3 && p.is_dualsense_layout(c.target))
        {
            return Err(Error::other(
                "Rate control requires the verified DualSense port",
            ));
        }
        if !native::usb_installed()
            || polygon_probe::service_state("hidusbf").ok() != Some("running")
        {
            return Err(Error::other(
                "Rate change unavailable. See Setup for HIDUSBF and USB helper.",
            ));
        }
        native::confirmed_rate(rate, c.selection_id())?;
        let verified = read()?;
        if !matches!(&verified,Outcome::Report(r) if agrees(r,rate)) {
            return Err(Error::other("Rate cancelled or verification failed"));
        }
        return Ok(verified);
    }
    Ok(first)
}
impl Polygon {
    pub(super) fn resume_saved(&mut self) {
        if self.lib.restore
            && self.lib.resume_output
            && self.error.is_empty()
            && !self.saved.by_port.is_empty()
        {
            self.startup_restore.pending = true;
            return;
        }
        if self.lib.restore
            && self.lib.resume_output
            && self.profile().actions.enabled
            && self.error.is_empty()
        {
            self.started = true;
            self.queue_profile();
            self.auto.resume = self.auto.pending;
        }
    }
    pub(super) fn offer_preset(&mut self) {
        let mut next = self.lib.clone();
        if let Err(e) = next.seed_models() {
            self.error = format!("Preset setup failed. {e}");
            return;
        }
        self.saved
            .profiles
            .extend_from_slice(&next.profiles[self.lib.profiles.len()..]);
        self.lib = next;
    }
    pub(super) fn queue_profile(&mut self) {
        if let Some(j) = &self.job {
            j.cancel();
        }
        self.requested = None;
        self.auto = Activation::default();
        let p = self.profile().clone();
        self.manual_hide = p.actions.hide;
        if self
            .selected
            .as_ref()
            .is_some_and(|c| c.model != p.controller_type)
            || self.selected.is_none() && !self.sessions.is_empty()
        {
            self.notice = "Select a matching connected controller first.".into();
            return;
        }
        if p.actions.enabled
            && p.actions.hz != 0
            && (!self.sessions.is_empty() || self.startup_restore.measuring())
            && !self
                .report
                .as_ref()
                .is_some_and(|r| agrees(r, p.actions.hz))
        {
            self.notice = "Stop other outputs before changing USB rates, or use Keep rate.".into();
            return;
        }
        let mut changed_port = false;
        if let Some(key) = self.selected.as_ref().and_then(pages::goal_key)
            && self.saved.profiles.get(self.lib.last) == Some(&p)
        {
            changed_port = self.saved.by_port.get(&key) != Some(&p.profile_name)
                || self.saved.output_by_port.contains_key(&key);
            self.saved.output_by_port.remove(&key);
            self.lib.output_by_port.remove(&key);
            self.lib.remember(key.clone(), self.lib.last);
            self.saved.remember(key, self.lib.last);
        }
        if self.saved.restore
            && (changed_port || self.saved.last != self.lib.last)
            && self.saved.profiles.get(self.lib.last) == Some(&p)
            && let Some(dir) = &self.dir
        {
            let mut next = self.saved.clone();
            next.last = self.lib.last;
            if let Err(e) = next.save(dir) {
                self.notice = format!("Could not remember selection: {e}");
                return;
            }
            self.saved = next;
            self.shell.refresh = true;
        }
        if !self.lib.restore && self.lib.profiles == self.saved.profiles {
            self.saved.last = self.lib.last;
        }
        if !p.actions.enabled {
            if self.saved.profiles.get(self.lib.last) == Some(&p)
                && let Some(r) = &self.route
            {
                r.status.cancel();
            }
            self.notice = "Profile selected. Automatic output is off.".into();
            return;
        }
        if self.saved.profiles.get(self.lib.last) != Some(&p) || !self.lib.active(p.controller_type)
        {
            self.notice = "Save this profile and check its device and game labels first.".into();
            return;
        }
        if p.compile().is_err() {
            return;
        }
        if p.actions.hide
            && self
                .route
                .as_ref()
                .is_some_and(|r| !r.profile.actions.hide && engine::compatible(&r.profile, &p))
            && !self.preflight(p.actions.mode, true)
        {
            self.notice = "HidHide unavailable. Current output stays connected.".into();
            return;
        }
        if let Some(r) = self
            .route
            .as_mut()
            .filter(|r| !r.status.stop.load(Ordering::Acquire))
        {
            if !engine::compatible(&r.profile, &p)
                || p.actions.hz != 0
                    && !self
                        .report
                        .as_ref()
                        .is_some_and(|report| agrees(report, p.actions.hz))
                || self.removed.load(Ordering::Acquire)
            {
                self.notice = format!(
                    "{} is still active. Stop output before changing device, mode or USB rate.",
                    r.profile.profile_name
                );
                return;
            }
            if let Err(e) = r.updates.submit(&p) {
                self.notice = e.to_string();
                return;
            }
            r.profile = p.clone();
            self.auto = Activation {
                profile: Some(p),
                verified: true,
                ..Default::default()
            };
            self.error.clear();
            self.notice.clear();
            return;
        }
        self.error.clear();
        self.notice.clear();
        self.auto = Activation {
            pending: true,
            profile: Some(p),
            ..Default::default()
        };
    }
    pub(super) fn advance_profile(&mut self, app: &mut AppControl<'_>) {
        if !self.auto.pending || self.job.is_some() || self.route.is_some() {
            return;
        }
        if self.auto.profile.as_ref() != Some(self.profile()) {
            self.auto = Activation::default();
            return;
        }
        let mut a = self.profile().actions;
        if !self.sessions.is_empty() || self.startup_restore.measuring() {
            a.hz = 0;
        }
        if !self.auto.resume && !self.preflight(a.mode, a.hide) {
            self.auto = Activation::default();
            app.waker().wake();
            return;
        }
        self.report = None;
        self.raw = None;
        self.trail.clear();
        self.job = Some(Job::start(
            self.selected.clone(),
            Work::Activate((self.profile().controller_type, a, self.auto.resume)),
            self.lib.fps,
            app.waker(),
        ));
    }
    pub(super) fn start_verified(&mut self, wake: cpui::Waker) {
        self.auto.pending = false;
        let Some(p) = self.auto.profile.clone() else {
            return;
        };
        if self.profile() != &p || !self.active() {
            self.auto.failed = Some(if self.error.is_empty() {
                "Profile changed or binding unavailable".into()
            } else {
                self.error.clone()
            });
            return;
        }
        let Some(c) = self.selected.clone() else {
            return;
        };
        if !self.sessions.is_empty()
            && p.actions.hz != 0
            && !self
                .report
                .as_ref()
                .is_some_and(|r| agrees(r, p.actions.hz))
        {
            self.auto.failed = Some("Rate changed. Stop other outputs or choose Keep rate.".into());
            return;
        }
        if !self.preflight(p.actions.mode, p.actions.hide) {
            return;
        }
        self.auto.verified = true;
        self.mode = p.actions.mode;
        match routing::Route::start(c, p, self.mode, wake) {
            Ok(r) => self.route = Some(r),
            Err(e) => self.auto.failed = Some(e.to_string()),
        }
    }
    pub(super) fn profile_actions(&mut self, ui: &mut Ui<'_>) {
        let native = self.profile().controller_type == Model::DualSense;
        use routing::Mode;
        let mut a = self.profile().actions;
        ui.switch(&mut a.enabled, "Start game output when selected");
        if a.enabled && !native {
            ui.select(
                &mut a.mode,
                &[(Mode::Xbox, "Xbox 360"), (Mode::DS4, "DualShock 4")],
            )
            .w_fill();
            small(ui, "ViGEmBus · sticks, triggers and buttons");
            if self.profile().controller_type == Model::DualShock4 {
                ui.switch(&mut a.hide, "Hide physical controller during output");
            }
        } else if a.enabled {
            ui.row().items_center().gap(8).children(|ui| {
                ui.select(
                    &mut a.mode,
                    &[(Mode::Xbox, "Xbox 360"), (Mode::DS4, "DualShock 4")],
                )
                .w(139);
                ui.select(
                    &mut a.hz,
                    &[
                        (0, "Keep rate"),
                        (250, "250 Hz"),
                        (500, "500 Hz"),
                        (1000, "1000 Hz"),
                    ],
                )
                .w(119);
            });
            ui.switch(&mut a.hide, "Hide physical controller during output");
            small(ui, "A rate change requires UAC and a USB reconnect.");
        }
        if a != self.profile().actions {
            self.profile_mut().actions = a;
        }
        divider(ui);
    }
    pub(super) fn activation_box(&mut self, ui: &mut Ui<'_>) {
        let Some(profile) = self.auto.profile.as_ref() else {
            return;
        };
        let a = profile.actions;
        let sent = self
            .route
            .as_ref()
            .is_some_and(|r| r.status.delivered.load(Ordering::Relaxed) > 0);
        let hidden = self
            .route
            .as_ref()
            .is_some_and(|r| r.status.hidden.load(Ordering::Acquire));
        let stopped = self.auto.verified && self.route.is_none();
        let mut dismiss = false;
        if self.auto.pending || self.route.is_some() {
            ui.request_repaint_after(std::time::Duration::from_millis(350));
        }
        panel(ui, |ui| {
            ui.row()
                .w_fill()
                .items_center()
                .justify_between()
                .children(|ui| {
                    title(
                        ui,
                        profile.profile_name.chars().take(42).collect::<String>(),
                    );
                    if ui.button("Dismiss").disabled(self.auto.pending).clicked() {
                        dismiss = true;
                    }
                });
            ui.row().gap(14).children(|ui| {
                let mut step = |done: bool, label: &str| {
                    ui.text(format!("{} {label}", if done { "✓" } else { "·" }))
                        .text_color(if done { GREEN } else { DIM });
                };
                step(
                    !self
                        .route
                        .as_ref()
                        .is_some_and(|r| r.updates.applying.load(Ordering::Acquire)),
                    "Sticks",
                );
                step(
                    self.auto.verified,
                    &if a.hz == 0 {
                        "USB".into()
                    } else {
                        format!("{} Hz", a.hz)
                    },
                );
                step(sent, a.mode.name());
                if a.hide {
                    step(hidden, "Hidden");
                }
            });
            if let Some(e) = &self.auto.failed {
                ui.text(e).text_color(AMBER);
            } else if stopped {
                small(ui, "Output stopped");
            } else if self.auto.pending {
                small(ui, "Checking the controller and measured rate…");
            } else if a.hide && !hidden {
                small(ui, "Waiting for virtual input and HidHide…");
            }
        });
        if dismiss && !self.auto.pending {
            self.auto.profile = None;
        }
    }
}
