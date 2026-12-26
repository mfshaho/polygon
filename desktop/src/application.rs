mod access;
mod automation;
mod controllers;
mod design;
mod engine;
mod native;
mod pages;
mod routing;
mod setup;
mod shell;
mod startup;
mod storage;
mod tuning;
mod updates;
mod worker;
use cpui::{App, AppControl, Appearance, Bitmap, IconName, Options, Ui, Window};
use design::*;
use polygon_probe::{device::Choice, hid::Model};
use polygon_probe::{profile::Profile, stick::Pair};
use std::{collections::VecDeque, path::PathBuf, sync::atomic::Ordering};
use storage::Library;
use worker::{Job, Outcome, Report, Work};
const TABS: [(&str, IconName); 8] = [
    ("Controller", IconName::Modules),
    ("Stick tuning", IconName::Locate),
    ("USB polling", IconName::Usb),
    ("Profiles", IconName::Layers),
    ("Settings", IconName::Gear),
    ("Game output", IconName::Modules),
    ("Setup", IconName::Usb),
    ("Updates", IconName::Download),
];
struct Polygon {
    welcome: bool,
    updater: updates::Updater,
    setup: setup::Setup,
    advanced: bool,
    auto: automation::Activation,
    startup_restore: startup::Restore,
    sessions: Vec<controllers::Session>,
    route: Option<routing::Route>,
    mode: routing::Mode,
    manual_hide: bool,
    new_model: Model,
    art: [(Model, Bitmap, Bitmap); 3],
    choices: Vec<Choice>,
    selected: Option<Choice>,
    shell: shell::Shell,
    watch: Option<polygon_probe::notify::Watch>,
    removed: std::sync::Arc<std::sync::atomic::AtomicBool>,
    confirm: bool,
    page: usize,
    logo: Bitmap,
    lib: Library,
    dir: Option<PathBuf>,
    saved: Library,
    compiled: Pair,
    report: Option<Box<Report>>,
    job: Option<Job>,
    requested: Option<Work>,
    hidden: bool,
    offline: bool,
    started: bool,
    raw: Option<[u8; 4]>,
    trail: VecDeque<[u8; 4]>,
    progress: f32,
    coverage: [usize; 2],
    cal: Option<Outcome>,
    error: String,
    notice: String,
    right: bool,
    drag: Option<usize>,
    list: bool,
    device_field: String,
    game_field: String,
}
impl Polygon {
    fn new(dir: Option<PathBuf>) -> Self {
        let mut error = String::new();
        let mut lib = dir
            .as_ref()
            .and_then(|p| match Library::load(p) {
                Ok(l) => Some(l),
                Err(e) => {
                    if e.kind() != std::io::ErrorKind::NotFound {
                        error = format!("Library: {e}")
                    }
                    None
                }
            })
            .unwrap_or_default();
        if !lib.restore {
            lib.last = 0
        }
        let p = &lib.profiles[lib.last];
        Self {
            welcome: false,
            updater: Default::default(),
            setup: Default::default(),
            advanced: false,
            auto: Default::default(),
            startup_restore: Default::default(),
            sessions: vec![],
            route: None,
            mode: Default::default(),
            manual_hide: false,
            shell: shell::Shell::default(),
            new_model: lib.profiles[lib.last].controller_type,
            art: controllers(),
            choices: vec![],
            selected: None,
            watch: None,
            removed: Default::default(),
            confirm: false,
            page: 0,
            logo: mark(80),
            dir,
            saved: lib.clone(),
            compiled: p.compile().unwrap(),
            device_field: p.device.clone().unwrap_or_default(),
            game_field: p.game.clone().unwrap_or_default(),
            lib,
            report: None,
            job: None,
            requested: None,
            hidden: false,
            offline: false,
            started: false,
            raw: None,
            trail: VecDeque::with_capacity(90),
            progress: 0.,
            coverage: [0; 2],
            cal: None,
            error,
            notice: String::new(),
            right: false,
            drag: None,
            list: false,
        }
    }
    fn profile(&self) -> &Profile {
        &self.lib.profiles[self.lib.last]
    }
    fn profile_mut(&mut self) -> &mut Profile {
        &mut self.lib.profiles[self.lib.last]
    }
    fn changed_profile(&mut self) {
        self.new_model = self.profile().controller_type;
        self.mode = self.profile().actions.mode;
        self.manual_hide = self.profile().actions.hide;
        self.advanced = self.profile().device.is_some() || self.profile().game.is_some();
        self.cal = None;
        self.drag = None;
        self.device_field = self.profile().device.clone().unwrap_or_default();
        self.game_field = self.profile().game.clone().unwrap_or_default();
        self.recompile();
    }
    fn recompile(&mut self) {
        match self.profile().compile() {
            Ok(p) => self.compiled = p,
            Err(e) => self.notice = e.into(),
        }
    }
    fn save(&mut self) {
        self.remember_profile();
        self.notice = match self
            .dir
            .as_ref()
            .ok_or(std::io::Error::other("Local folder unavailable"))
            .and_then(|p| self.lib.save(p))
        {
            Ok(()) => {
                self.saved = self.lib.clone();
                self.shell.refresh = true;
                "Saved locally".into()
            }
            Err(e) => format!("Save failed: {e}"),
        };
    }
    fn request(&mut self, work: Work) {
        if self.route.is_some() && work != Work::Scan {
            self.notice = "Stop game output before starting a measurement.".into();
            return;
        }
        if self.offline {
            return;
        }
        if let Some(job) = &self.job {
            job.cancel()
        }
        self.requested = Some(work);
        self.progress = 0.;
        self.coverage = [0; 2];
        self.trail.clear();
        self.error.clear();
        self.notice.clear();
    }
    fn busy(&self) -> bool {
        self.auto.pending
            || self.route.is_some()
            || self.job.as_ref().is_some_and(|j| j.work != Work::Live)
            || self.requested.is_some()
    }
    fn active(&self) -> bool {
        self.selected
            .as_ref()
            .is_some_and(|c| self.lib.active(c.model) && self.report.is_some())
            || (self.offline && self.lib.active(self.profile().controller_type))
    }
    fn clear_target(&mut self) {
        if let Some(r) = &self.route {
            r.status.cancel();
        }
        self.watch = None;
        self.removed = Default::default();
        self.selected = None;
        self.report = None;
        self.raw = None;
        self.trail.clear();
        self.cal = None;
        self.shell.refresh = true;
    }
    fn live(&self) -> bool {
        !self.auto.pending
            && self.route.is_none()
            && matches!(self.page, 0 | 1)
            && !self.hidden
            && self.lib.live
            && self.active()
            && self.error.is_empty()
            && self.cal.is_none()
    }
    fn finish(&mut self, result: std::io::Result<Outcome>) {
        self.shell.refresh = true;
        match result {
            Ok(Outcome::Choices(c)) => {
                self.choices = c;
                if let Some(selected) = &self.selected
                    && !self.choices.contains(selected)
                {
                    self.clear_target();
                }
                self.shell.refresh = true;
                for s in &self.sessions {
                    if !self.choices.contains(&s.choice) {
                        s.route.status.cancel();
                    }
                }
                self.notice = if self.choices.is_empty() {
                    "No supported USB controllers found. Connect a controller and scan again."
                } else {
                    ""
                }
                .into();
            }
            Ok(Outcome::Report(mut r)) => {
                if self.selected.as_ref().is_some_and(|c| *c != r.choice) {
                    self.error = "Controller selection changed. Scan USB again.".into();
                    self.report = None;
                    return;
                }
                if !r.connected.is_empty() {
                    self.choices = std::mem::take(&mut r.connected);
                }
                if self.page != 3 {
                    self.new_model = r.choice.model;
                }
                if self.selected.is_none()
                    && !self.auto.pending
                    && !(self.lib.restore && self.profile().controller_type == r.choice.model)
                {
                    self.select_profile_for(&r.choice);
                }
                if !self.choices.contains(&r.choice) {
                    self.choices.push(r.choice.clone());
                }
                self.selected = Some(r.choice.clone());
                self.raw = Some(r.raw);
                self.report = Some(r);
                self.error.clear();
            }
            Ok(Outcome::Stopped) => (),
            Ok(Outcome::Rejected(reason)) => {
                self.notice = format!("Calibration unchanged. {reason}")
            }
            Ok(x) => self.cal = Some(x),
            Err(e) => {
                self.error = e.to_string();
                if self.route.is_some() {
                    return;
                }
                self.watch = None;
                self.removed = Default::default();
                self.raw = None;
                self.report = None;
            }
        }
    }
    fn poll(&mut self, app: &mut AppControl<'_>) {
        if self.offline {
            return;
        }
        self.hidden = app.is_window_minimized(Window::MAIN) || !app.is_window_visible(Window::MAIN);
        self.poll_sessions();
        self.poll_restore(app.waker());
        if let Some(result) = self.route.as_mut().and_then(routing::Route::finish) {
            self.route = None;
            self.manual_hide = false;
            self.notice = match result {
                Ok(()) => "Game output stopped.".into(),
                Err(e) => {
                    self.auto.pending = false;
                    self.auto.failed = Some(e.to_string());
                    format!("Game output stopped. {e}")
                }
            };
        }
        if !self.started && !self.hidden && self.output_count() > 0 {
            self.started = true;
        }
        if !self.started && !self.hidden {
            self.started = true;
            self.request(if self.lib.check {
                Work::Measure(2)
            } else {
                Work::Scan
            });
        }
        if self.removed.swap(false, Ordering::AcqRel) {
            self.auto = Default::default();
            self.choices.retain(|c| Some(c) != self.selected.as_ref());
            self.clear_target();
            self.requested = None;
            self.error = "Controller disconnected".into();
            self.event(shell::Event::Disconnected);
            self.shell.refresh = true;
            if let Some(j) = &self.job {
                j.cancel()
            }
        }
        self.advance_profile(app);
        if self.hidden {
            self.requested = None
        }
        if let Some(job) = &self.job {
            if (self.hidden && !matches!(job.work, Work::Activate(_)))
                || (self.page != 1
                    && !matches!(
                        job.work,
                        Work::Activate(_) | Work::Measure(_) | Work::Scan | Work::Live
                    ))
                || (job.work == Work::Live && !self.live())
            {
                job.cancel()
            }
            if !job.stop.load(Ordering::Acquire)
                && let Ok(p) = job.rx.try_recv()
            {
                self.raw = Some(p.raw);
                self.progress = p.progress;
                self.coverage = p.coverage;
                if self.trail.len() == 90 {
                    self.trail.pop_front();
                }
                self.trail.push_back(p.raw);
            }
            if let Ok(result) = job.done.try_recv() {
                let activating = matches!(job.work, Work::Activate(_));
                let cancelled = job.stop.load(Ordering::Acquire);
                self.job = None;
                if !cancelled {
                    if let Ok(Outcome::Report(r)) = &result {
                        let w = app.waker();
                        self.watch = polygon_probe::notify::Watch::register(
                            &r.choice.instance,
                            self.removed.clone(),
                            Some(Box::new(move || w.wake())),
                        )
                        .ok();
                    }
                    self.finish(result)
                }
                if activating && !cancelled {
                    self.start_verified(app.waker());
                }
            }
        }
        self.advance_profile(app);
        if !self.auto.pending
            && self.job.is_none()
            && !self.hidden
            && let Some(work) = self
                .requested
                .take()
                .or_else(|| self.live().then_some(Work::Live))
        {
            self.job = Some(Job::start(
                self.selected.clone(),
                work,
                self.lib.fps,
                app.waker(),
            ))
        }
    }
    fn sidebar(&mut self, ui: &mut Ui<'_>) {
        ui.column()
            .w(192)
            .h_fill()
            .bg(SIDE)
            .px(14)
            .py(25)
            .gap(8)
            .children(|ui| {
                ui.row().px(6).items_center().gap(9).children(|ui| {
                    ui.image(&self.logo).size(34, 34);
                    ui.text("Polygon").text_size(23).font_bold();
                });
                ui.row().h(24).children(|_| {});
                for i in [0, 1, 2, 5, 3, 6, 7, 4] {
                    let (s, icon) = &TABS[i];
                    if i == 4 {
                        ui.row().h_fill().children(|_| {});
                        divider(ui);
                    }
                    ui.sidebar_item(&mut self.page, i, *s).icon(*icon);
                }
                ui.row().px(10).pt(12).items_center().gap(7).children(|ui| {
                    ui.icon(IconName::Lock).size(15).text_color(DIM);
                    small(
                        ui,
                        if self.output_count() > 0 {
                            "Output session"
                        } else {
                            "Output off"
                        },
                    );
                });
            });
    }
    fn header(&mut self, ui: &mut Ui<'_>) {
        ui.row()
            .w_fill()
            .items_center()
            .justify_between()
            .children(|ui| {
                ui.text(TABS[self.page].0).font_bold().text_size(26);
                ui.row().items_center().gap(10).children(|ui| {
                    if (self.page == 0 || self.page == 2) && self.selected.is_some() {
                        if self.page == 0
                            && self
                                .selected
                                .as_ref()
                                .is_some_and(|c| c.model == self.profile().controller_type)
                        {
                            let mut index = self.lib.last;
                            let items: Vec<_> = self
                                .lib
                                .profiles
                                .iter()
                                .enumerate()
                                .filter(|(_, p)| {
                                    self.selected
                                        .as_ref()
                                        .is_some_and(|c| p.controller_type == c.model)
                                })
                                .map(|(i, p)| (i, p.profile_name.as_str()))
                                .collect();
                            ui.select(&mut index, &items).w(242);
                            if index != self.lib.last {
                                self.lib.last = index;
                                self.changed_profile();
                                self.queue_profile();
                                ui.waker().wake();
                            }
                        }
                        if self.route.is_some() {
                            if ui.button("Stop output").clicked() {
                                self.stop_selected();
                            }
                        } else if self.page == 0
                            && self.profile().actions.enabled
                            && !self.auto.pending
                        {
                            if ui
                                .button("Apply profile")
                                .primary()
                                .disabled(self.offline)
                                .clicked()
                            {
                                self.queue_profile();
                                ui.waker().wake();
                            }
                        } else {
                            let label = if self.auto.pending {
                                "Applying…"
                            } else if self.busy() {
                                "Measuring..."
                            } else if self.page == 2 {
                                "Verify for 5 s"
                            } else {
                                "Refresh"
                            };
                            if ui
                                .button(label)
                                .icon(IconName::Refresh)
                                .outline()
                                .disabled(self.busy())
                                .clicked()
                            {
                                self.request(Work::Measure(if self.page == 2 { 5 } else { 2 }))
                            }
                        }
                    }
                    if (self.selected.is_some() || !matches!(self.page, 1 | 3 | 5) || self.offline)
                        && (self.page != 3 || self.new_model == self.profile().controller_type)
                        && (!matches!(self.page, 0 | 2 | 6 | 7) || self.lib != self.saved)
                    {
                        if self.saved != self.lib {
                            small(ui, "Unsaved changes");
                        }
                        if ui
                            .button(
                                if matches!(self.page, 1 | 3) && self.profile().actions.enabled {
                                    "Save and apply"
                                } else {
                                    "Save changes"
                                },
                            )
                            .disabled(self.auto.pending)
                            .primary()
                            .icon(IconName::Save)
                            .clicked()
                        {
                            self.save();
                            if matches!(self.page, 1 | 3)
                                && self.saved == self.lib
                                && (self.profile().actions.enabled
                                    || (self.page == 3 && self.route.is_some()))
                            {
                                self.queue_profile();
                                ui.waker().wake();
                            }
                        }
                    }
                });
            });
        if !self.notice.is_empty() {
            ui.text(&self.notice).text_color(AMBER);
        }
        if !self.error.is_empty() && self.page <= 2 {
            ui.column().gap(6).children(|ui| {
                for part in self.error.lines() {
                    ui.text(part).text_color(AMBER);
                }
                if ui.button("Retry").clicked() {
                    self.request(Work::Measure(2))
                }
            });
        }
    }
}
impl Polygon {
    fn handle_close(&mut self, tray_available: bool) -> bool {
        if (self.saved.close_tray || self.output_count() > 0 || self.auto.pending) && tray_available
        {
            self.shell.hide = true;
            if let Some(w) = &self.shell.waker {
                w.wake()
            }
            return false;
        }
        self.confirm = self.saved != self.lib;
        !self.confirm
    }
}
impl App for Polygon {
    fn close_requested(&mut self, _: Window) -> bool {
        self.handle_close(self.shell.tray.is_some())
    }
    fn update(&mut self, app: &mut AppControl<'_>) {
        if app.windows().is_empty() {
            app.quit();
            return;
        }
        if self.integrate(app) && !self.welcome {
            self.poll(app)
        }
        if let Some(r) = &self.route {
            r.updates.background.store(self.hidden, Ordering::Relaxed);
        }
    }
    fn ui(&mut self, ui: &mut Ui<'_>) {
        native::watch_window(ui);
        self.shell.geometry.observe(ui);
        if std::mem::take(&mut self.confirm) {
            ui.open_dialog("discard");
        }
        if ui
            .alert_dialog("discard", "Discard unsaved changes and exit?")
            .cancel("Keep editing")
            .confirm("Discard")
            .danger()
            .confirmed()
        {
            ui.quit();
            return;
        }
        if let Some(route) = &self.route
            && self.lib.live
            && matches!(self.page, 0 | 1)
            && !self.hidden
        {
            ui.request_repaint_after(std::time::Duration::from_millis(
                1000 / self.lib.fps.max(1) as u64,
            ));
            if let Some(raw) = route.status.axes() {
                self.raw = Some(raw);
                if self.trail.len() >= 90 {
                    self.trail.pop_front();
                }
                self.trail.push_back(raw);
            }
        }
        self.poll_setup(ui);
        if self.welcome {
            self.onboarding(ui);
            return;
        }
        let page = self.page;
        let work = self.requested;
        let live = self.live();
        ui.row().w_fill().h_fill().bg(BG).children(|ui| {
            self.sidebar(ui);
            self.setup.visit(self.page);
            ui.column().w(1).h_fill().bg(EDGE).children(|_| {});
            ui.column().w_fill().h_fill().children(|ui| {
                ui.key(self.page, |ui| {
                    ui.scroll().w_fill().h_fill().p(24).gap(18).children(|ui| {
                        self.header(ui);
                        if matches!(self.page, 0 | 2) {
                            self.connected(ui);
                        }
                        if matches!(self.page, 0 | 1 | 2 | 3 | 5) {
                            if let Some(c) = &self.selected {
                                if !matches!(self.page, 0 | 2) {
                                    ui.row().gap(12).items_center().children(|ui| {
                                        small(ui, controllers::label(c));
                                        if ui.button("Switch controller").link().clicked() {
                                            self.page = 0;
                                        }
                                    });
                                }
                            } else if !self.offline {
                                if !matches!(self.page, 0 | 2) {
                                    self.connected(ui);
                                }
                                self.activation_box(ui);
                                if self.setup.alert {
                                    self.setup_page(ui);
                                }
                                return;
                            }
                        }
                        self.activation_box(ui);
                        if self.setup.alert && self.page != 6 {
                            self.setup_page(ui);
                        }
                        match self.page {
                            0 => self.controller_page(ui),
                            1 => self.tuning(ui),
                            2 => self.usb(ui),
                            3 => self.profiles(ui),
                            5 => self.game_output(ui),
                            6 => self.setup_page(ui),
                            7 => self.updates(ui),
                            _ => self.settings(ui),
                        }
                    });
                });
            });
        });
        if self.page != page {
            self.notice.clear();
            self.drag = None;
            self.cal = None;
            self.trail.clear();
        }
        if self.page != page || work != self.requested || live != self.live() {
            ui.request_repaint();
            if !self.offline {
                ui.waker().wake()
            }
        }
    }
}
