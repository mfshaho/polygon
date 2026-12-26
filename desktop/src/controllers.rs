//! The editor owns one source. Other running engines keep their reports and removal watches.
use super::*;

fn port(c: &Choice) -> &str {
    c.location
        .as_deref()
        .and_then(|v| v.rsplit_once("#USB("))
        .and_then(|(_, p)| p.strip_suffix(')'))
        .unwrap_or("?")
}
pub(super) fn label(c: &Choice) -> String {
    format!("{}   ·   USB port {}", c.model.name(), port(c))
}
pub(super) struct Session {
    pub choice: Choice,
    pub route: routing::Route,
    pub(super) report: Option<Box<Report>>,
    pub(super) watch: Option<polygon_probe::notify::Watch>,
    pub(super) removed: std::sync::Arc<std::sync::atomic::AtomicBool>,
}
impl Polygon {
    pub(super) fn output_count(&self) -> usize {
        self.sessions.len() + usize::from(self.route.is_some())
    }
    pub(super) fn can_choose(&self) -> bool {
        !self.auto.pending
            && !self.setup.installing()
            && self.requested.is_none()
            && self.job.as_ref().is_none_or(|j| j.work == Work::Live)
    }
    pub(super) fn poll_sessions(&mut self) {
        self.sessions.retain_mut(|s| {
            if s.removed.load(Ordering::Acquire) {
                s.route.status.cancel();
                self.choices.retain(|c| c != &s.choice);
            }
            if let Some(result) = s.route.finish() {
                self.notice = format!(
                    "{} output stopped. {}",
                    s.choice.model.name(),
                    result.err().map(|e| e.to_string()).unwrap_or_default()
                );
                self.shell.refresh = true;
                return false;
            }
            true
        });
    }
    pub(super) fn remember_profile(&mut self) {
        if let Some(c) = &self.selected
            && c.model == self.profile().controller_type
            && let Some(key) = pages::goal_key(c)
        {
            self.lib.remember(key, self.lib.last);
        }
    }
    pub(super) fn select_profile_for(&mut self, c: &Choice) {
        let name = self
            .route
            .as_ref()
            .map(|r| &r.profile.profile_name)
            .or_else(|| pages::goal_key(c).and_then(|key| self.lib.by_port.get(&key)));

        let index = self
            .lib
            .profiles
            .iter()
            .position(|p| p.controller_type == c.model && Some(&p.profile_name) == name)
            .or_else(|| self.lib.default_index(c.model))
            .or_else(|| {
                self.lib
                    .profiles
                    .iter()
                    .position(|p| p.controller_type == c.model)
            });
        let i = if let Some(i) = index {
            i
        } else {
            if self.lib.full() {
                self.notice = "Profile library full. Delete an unused profile first.".into();
                self.new_model = c.model;
                return;
            }
            let p = Profile {
                profile_name: "Default".into(),
                controller_type: c.model,
                ..Default::default()
            };
            if self.lib.profiles == self.saved.profiles {
                self.saved.profiles.push(p.clone());
            }
            self.lib.profiles.push(p);
            self.lib.profiles.len() - 1
        };
        self.lib.last = i;
        if self.lib.profiles == self.saved.profiles {
            self.saved.last = i;
        }
        self.changed_profile();
        if let Some(r) = &self.route {
            self.mode = r.mode;
            self.manual_hide = r.profile.actions.hide;
        }
        self.shell.refresh = true;
    }
    pub(super) fn choose(&mut self, c: Choice) {
        if self.selected.as_ref() == Some(&c) {
            return;
        }
        if self.lib.full()
            && !self
                .lib
                .profiles
                .iter()
                .any(|p| p.controller_type == c.model)
        {
            self.notice = "Make room for a profile before selecting this model.".into();
            return;
        }
        if let Some(j) = &self.job {
            j.cancel();
        }
        self.requested = None;
        self.auto = Default::default();
        self.setup.alert = false;
        self.drag = None;
        self.right = false;
        self.progress = 0.;
        self.coverage = [0; 2];
        self.error.clear();
        self.notice.clear();
        if let (Some(choice), Some(route)) = (self.selected.take(), self.route.take()) {
            route.updates.background.store(true, Ordering::Release);
            self.sessions.push(Session {
                choice,
                route,
                report: self.report.take(),
                watch: self.watch.take(),
                removed: std::mem::take(&mut self.removed),
            });
        }
        self.clear_target();
        self.selected = Some(c.clone());
        if let Some(i) = self.sessions.iter().position(|s| s.choice == c) {
            let s = self.sessions.swap_remove(i);
            self.report = s.report;
            self.watch = s.watch;
            self.removed = s.removed;
            self.raw = s.route.status.axes();
            s.route
                .updates
                .background
                .store(self.hidden, Ordering::Release);
            self.route = Some(s.route);
        }
        self.select_profile_for(&c);
        if self.route.is_none() {
            self.request(Work::Measure(2));
        }
    }
    pub(super) fn connected(&mut self, ui: &mut Ui<'_>) {
        let mut pick = None;
        let mut change = None;
        if self.output_count() > 0 {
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
                        format!("Connected controllers   ·   {} active", self.output_count()),
                    );
                    if ui
                        .button("Scan USB")
                        .icon(IconName::Refresh)
                        .disabled(!self.can_choose())
                        .clicked()
                    {
                        self.request(Work::Scan);
                        ui.waker().wake();
                    }
                });
            if self.choices.is_empty() {
                small(ui, "Connect a wired PlayStation controller, then scan USB.");
            }
            for (i, c) in self.choices.iter().enumerate() {
                let current = self.selected.as_ref() == Some(c);
                let r = if current {
                    self.route.as_ref()
                } else {
                    self.sessions
                        .iter()
                        .find(|s| &s.choice == c)
                        .map(|s| &s.route)
                };
                let ambiguous = self
                    .choices
                    .iter()
                    .filter(|d| d.selection_id() == c.selection_id())
                    .count()
                    != 1;
                let port = port(c);
                ui.row().w_fill().gap(12).items_center().children(|ui| {
                    if let Some((_, art, _)) = self.art.iter().find(|(m, _, _)| *m == c.model) {
                        ui.image(art).size(86, 49);
                    }
                    ui.column().w(190).children(|ui| {
                        title(ui, c.model.name());
                        small(ui, format!("USB port {port}   ·   Device {}", i + 1));
                    });
                    ui.column().w_fill().children(|ui| {
                        if let Some(r) = r {
                            ui.text(format!(
                                "{}  ·  {}",
                                r.mode.name(),
                                if r.status.delivered.load(Ordering::Acquire) > 0 {
                                    "Active"
                                } else {
                                    "Starting…"
                                }
                            ))
                            .text_color(GREEN);
                            small(
                                ui,
                                r.profile.profile_name.chars().take(24).collect::<String>(),
                            );
                        } else if ambiguous {
                            small(ui, "Ambiguous connection");
                        } else {
                            small(ui, "Output off");
                        }
                    });
                    if let Some(r) = r {
                        let stopping = r.status.stop.load(Ordering::Acquire);
                        let hidden = r.status.hidden.load(Ordering::Acquire);
                        if c.model != Model::DualSenseEdge {
                            let label = match (r.profile.actions.hide, hidden) {
                                (true, true) => "Unhide",
                                (true, false) => "Hiding…",
                                (false, true) => "Releasing…",
                                _ => "Hide",
                            };
                            if ui
                                .button(label)
                                .disabled(stopping || r.profile.actions.hide != hidden)
                                .clicked()
                            {
                                change = Some((c.clone(), Some(!hidden)));
                            }
                        }
                        if ui.button("Stop").disabled(stopping).clicked() {
                            change = Some((c.clone(), None));
                        }
                    }
                    if current {
                        ui.text("Selected").text_color(GREEN);
                    } else if ui
                        .button("Select")
                        .primary()
                        .disabled(!self.can_choose() || ambiguous)
                        .clicked()
                    {
                        pick = Some(i);
                    }
                });
            }
        });
        if let Some((c, hide)) = change {
            self.session_action(&c, hide);
            ui.waker().wake();
        }
        if let Some(i) = pick {
            self.choose(self.choices[i].clone());
            ui.waker().wake();
            ui.request_repaint();
        }
    }
}
