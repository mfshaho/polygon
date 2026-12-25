use super::*;
use polygon_probe::{device, profile::Actions};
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
fn agrees(r: &Report, hz: u32) -> bool {
    hz == 0
        || r.pipe.is_some_and(|p| {
            p.speed.period(p.pipe) == Some(1_000_000 / hz)
                && (r.stats.rate() / hz as f64 - 1.).abs() <= 0.02
        })
}
pub(super) fn measure(model: Model, rate: u32, stop: &AtomicBool) -> io::Result<Outcome> {
    if model != Model::DualSense && rate != 0 {
        return Err(Error::other("Rate changes require a DualSense"));
    }
    let available: Vec<_> = device::controllers()?
        .into_iter()
        .filter(|c| c.model == model && polygon_probe::output::supported_source(c))
        .collect();
    let [c] = available.as_slice() else {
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
            && self.profile().actions.enabled
            && self.error.is_empty()
        {
            self.started = true;
            self.queue_profile();
            self.auto.resume = self.auto.pending;
        }
    }
    pub(super) fn offer_preset(&mut self) {
        let name = "Dualsense NoDeadzone 1000";
        if !self.lib.preset_removed
            && self.lib.profiles.len() < 64
            && !self
                .lib
                .profiles
                .iter()
                .any(|p| p.profile_name.trim().eq_ignore_ascii_case(name))
        {
            let p = Profile {
                profile_name: name.into(),
                actions: Actions {
                    enabled: true,
                    hz: 1000,
                    ..Default::default()
                },
                ..Default::default()
            };
            self.lib.profiles.push(p.clone());
            self.saved.profiles.push(p);
        }
    }
    pub(super) fn queue_profile(&mut self) {
        if let Some(r) = &self.route {
            r.status.cancel();
        }
        if let Some(j) = &self.job {
            j.cancel();
        }
        self.requested = None;
        self.auto = Activation::default();
        self.feedback = false;
        self.manual_hide = false;
        self.manual_audio = false;
        let p = self.profile().clone();
        if self.saved.restore
            && self.saved.last != self.lib.last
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
        let a = self.profile().actions;
        if !self.auto.resume && !self.preflight(a.mode, a.hide) {
            self.auto = Activation::default();
            app.waker().wake();
            return;
        }
        self.clear_target();
        self.choices.clear();
        self.job = Some(Job::start(
            None,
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
        if !self.preflight(p.actions.mode, p.actions.hide) {
            return;
        }
        self.auto.verified = true;
        self.mode = p.actions.mode;
        self.feedback = p.actions.feedback;
        match routing::Route::start(c, p, self.mode, self.feedback, wake) {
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
            if a.mode == Mode::DualSense {
                a.mode = Mode::Xbox;
            }
            ui.select(
                &mut a.mode,
                &[(Mode::Xbox, "Xbox 360"), (Mode::DS4, "DualShock 4")],
            )
            .w_fill();
            small(ui, "ViGEmBus · sticks, triggers and buttons");
        } else if a.enabled {
            ui.row().items_center().gap(8).children(|ui| {
                ui.select(
                    &mut a.mode,
                    &[
                        (Mode::DualSense, "DualSense"),
                        (Mode::Xbox, "Xbox 360"),
                        (Mode::DS4, "DualShock 4"),
                    ],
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
            if a.mode == Mode::DualSense {
                ui.switch(&mut a.feedback, "Game rumble and trigger effects");
                ui.switch(&mut a.audio, "Audio haptics");
            } else {
                a.audio = false;
                a.feedback = false;
            }
            ui.switch(&mut a.hide, "Hide physical controller during output");
            small(ui, "A rate change requires UAC and a USB reconnect.");
        }
        if a != self.profile().actions {
            if self.route.is_some()
                && (!a.enabled || !a.hide && self.profile().actions.hide)
                && let Some(r) = &self.route
            {
                r.status.cancel()
            }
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
                step(true, "Sticks");
                step(
                    self.auto.verified,
                    &if a.hz == 0 {
                        "USB".into()
                    } else {
                        format!("{} Hz", a.hz)
                    },
                );
                step(sent, a.mode.name());
                if a.feedback {
                    step(
                        sent && self
                            .route
                            .as_ref()
                            .is_some_and(|r| r.status.feedback_enabled()),
                        "Feedback",
                    );
                }
                if a.hide {
                    step(hidden, "Hidden");
                }
                if a.audio {
                    step(
                        self.route
                            .as_ref()
                            .is_some_and(|r| r.status.audio_ready.load(Ordering::Acquire)),
                        "Audio",
                    );
                }
            });
            if let Some(e) = &self.auto.failed {
                ui.text(e).text_color(AMBER);
            } else if stopped {
                small(ui, "Output stopped");
            } else if self.auto.pending {
                small(ui, "Checking the controller and measured rate…");
            } else if a.hide && !hidden {
                small(ui, "Checking HidHide before starting game output…");
            } else if a.audio
                && self
                    .route
                    .as_ref()
                    .is_some_and(|r| !r.status.audio_ready.load(Ordering::Acquire))
            {
                small(
                    ui,
                    "Waiting for four-channel DualSense playback. Input stays active.",
                );
            }
        });
        if dismiss && !self.auto.pending {
            self.auto.profile = None;
        }
    }
}
