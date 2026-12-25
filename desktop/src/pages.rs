use super::*;
use cpui::{Color, FileDialog, Rect, Sizing};

fn trace(ui: &mut Ui<'_>, r: &Report, height: i32) {
    ui.canvas(Sizing::FILL, height)
        .aria_label("Recent delivery intervals")
        .paint(|p| {
            let (w, h) = p.size();
            let m = r.stats.p50 as f32;
            let span = r
                .trace
                .iter()
                .map(|x| (x - m).abs())
                .fold(0.01f32, f32::max)
                * 1.2;
            for i in 0..5 {
                let y = 2. + (h - 4.) * i as f32 / 4.;
                p.line((0., y), (w, y), 1., EDGE);
            }
            let mut last = None;
            for (i, v) in r.trace.iter().enumerate() {
                let x = w * i as f32 / (r.trace.len() - 1).max(1) as f32;
                let y = h * 0.5 - (v - m) / span * (h * 0.48);
                p.rect(Rect::new(x, y, 1., h - y), Color::hex(0x214334));
                if let Some(a) = last {
                    p.line(a, (x, y), 1.5, GREEN);
                }
                last = Some((x, y));
            }
        });
}
fn frequency(ui: &mut Ui<'_>, r: Option<&Report>) {
    ui.row().items_center().gap(8).children(|ui| {
        let val = r.map_or_else(|| "--".into(), |r| format!("{:.1}", r.stats.rate()));
        ui.text(val).text_size(36).font_bold().text_color(GREEN);
        ui.text("Hz").text_size(17).font_semibold().text_color(DIM);
    });
}
impl Polygon {
    pub fn dashboard(&mut self, ui: &mut Ui<'_>) {
        if !self.choices.is_empty() {
            panel(ui, |ui| {
                title(ui, "Choose a USB controller");
                self.picker(ui);
                small(
                    ui,
                    "Only the selected controller will be measured. Use USB polling to switch ports.",
                );
            });
            return;
        }
        let ready = self.report.is_some();
        ui.row()
            .bg(SURFACE)
            .border(1, EDGE)
            .rounded(12)
            .w_fill()
            .px(24)
            .py(12)
            .items_center()
            .gap(12)
            .children(|ui| {
                ui.column().w(300).gap(12).children(|ui| {
                    ui.row().gap(7).items_center().children(|ui| {
                        dot(ui, if ready { GREEN } else { DIM });
                        ui.text(if ready {
                            "USB CONNECTED"
                        } else if self.busy() {
                            "CHECKING USB"
                        } else {
                            "NO CURRENT READING"
                        })
                        .text_color(if ready { GREEN } else { DIM })
                        .text_size(12)
                        .font_semibold();
                    });
                    ui.text(
                        self.report
                            .as_ref()
                            .map_or("USB controller", |r| r.choice.model.name()),
                    )
                    .font_bold()
                    .text_size(30);
                    ui.text(self.report.as_ref().map_or_else(
                        || "Choose a device in USB polling".into(),
                        |r| {
                            format!(
                                "Sony   /   054C:{:04X}   /   MI_{:02X}",
                                r.choice.target.pid, r.choice.target.mi
                            )
                        },
                    ))
                    .text_color(DIM);
                    ui.row().h(3).children(|_| {});
                    ui.row().gap(9).children(|ui| {
                        if ui
                            .button("Tune sticks")
                            .disabled(!ready)
                            .icon(IconName::Settings)
                            .primary()
                            .clicked()
                        {
                            self.page = 1
                        }
                        if ui.button("USB details").outline().clicked() {
                            self.page = 2
                        }
                    });
                });
                if let Some(report) = &self.report
                    && let Some((model, image, _)) =
                        self.art.iter().find(|(m, _, _)| *m == report.choice.model)
                {
                    let (pressed, response) = ui
                        .column()
                        .w_fill()
                        .items_center()
                        .children_with_response(|ui| {
                            ui.image(image).size(256, 144);
                            ui.button(format!("{} profiles", model.name())).clicked()
                        });
                    if pressed || response.clicked() {
                        self.new_model = *model;
                        self.page = 3;
                    }
                } else {
                    controller(ui);
                }
            });
        ui.row().gap(16).w_fill().items_stretch().children(|ui| {
            panel(ui, |ui| {
                ui.row()
                    .w_fill()
                    .items_center()
                    .justify_between()
                    .children(|ui| {
                        title(ui, "Stick positions");
                        small(
                            ui,
                            if self.lib.live && self.active() {
                                "Live input"
                            } else {
                                "Last sample"
                            },
                        );
                    });
                self.plots(ui, 180);
                ui.row()
                    .w_fill()
                    .justify_center()
                    .items_center()
                    .gap(8)
                    .children(|ui| {
                        dot(ui, RAW);
                        small(ui, "Raw input");
                        ui.row().w(10).children(|_| {});
                        dot(ui, GREEN);
                        small(ui, "Tuned preview");
                    });
            });
            panel(ui, |ui| {
                ui.row()
                    .w_fill()
                    .items_center()
                    .justify_between()
                    .children(|ui| {
                        title(ui, "Report frequency");
                        small(ui, "Measured");
                    });
                frequency(ui, self.report.as_deref());
                if let Some(r) = self.report.as_deref() {
                    trace(ui, r, 67);
                    small(ui, "Interval variation   /   last 128 reports");
                    divider(ui);
                    ui.row().w_fill().justify_between().children(|ui| {
                        stat(ui, "Mean interval", format!("{:.3} ms", r.stats.mean));
                        stat(ui, "Jitter p95", format!("{:.3} ms", r.stats.jitter));
                    });
                } else {
                    small(ui, "Refresh to collect a two-second sample.");
                }
            });
        });
        ui.row()
            .bg(SURFACE)
            .border(1, EDGE)
            .rounded(12)
            .w_fill()
            .px(20)
            .py(16)
            .justify_between()
            .items_center()
            .gap(12)
            .children(|ui| {
                stat(
                    ui,
                    "Preview profile",
                    if self.active() {
                        short(&self.profile().profile_name)
                    } else {
                        "Inactive".into()
                    },
                );
                stat(
                    ui,
                    "Parent filter",
                    self.report
                        .as_ref()
                        .map_or_else(|| "--".into(), |r| short(&r.filter)),
                );
                stat(
                    ui,
                    "Game output",
                    self.route.as_ref().map_or("Off", |r| r.mode.name()),
                );
                if ui
                    .button("Profiles")
                    .icon(IconName::Layers)
                    .outline()
                    .clicked()
                {
                    self.page = 3
                }
            });
        if self.selected.is_some() && !self.active() {
            ui.text("Choose a matching model in Profiles and check your device and game labels.")
                .text_color(AMBER);
        }
        if let Some(r) = &self.report
            && !r.warning.is_empty()
        {
            ui.text(&r.warning).text_color(AMBER);
        }
    }
    fn picker(&mut self, ui: &mut Ui<'_>) {
        let mut pick = None;
        for (i, c) in self.choices.iter().enumerate() {
            let ambiguous = self
                .choices
                .iter()
                .filter(|other| other.location == c.location && other.target == c.target)
                .count()
                > 1;
            ui.row().items_center().gap(14).w_fill().children(|ui| {
                if let Some((_, art, _)) = self.art.iter().find(|(m, _, _)| *m == c.model) {
                    let (_, response) = ui.column().items_center().children_with_response(|ui| {
                        ui.image(art).size(144, 81);
                        if ui
                            .button(c.model.name())
                            .icon(IconName::Usb)
                            .w(196)
                            .disabled(self.busy() || ambiguous)
                            .clicked()
                        {
                            pick = Some(i)
                        }
                    });
                    if response.clicked() && !self.busy() && !ambiguous {
                        pick = Some(i);
                    }
                }
                ui.column().w_fill().gap(2).children(|ui| {
                    let port = c
                        .location
                        .as_deref()
                        .and_then(|s| s.rsplit_once("#USB("))
                        .and_then(|(_, s)| s.strip_suffix(')'))
                        .unwrap_or("?");
                    ui.text(format!(
                        "Hub port {port}   /   054C:{:04X}   /   MI_{:02X}",
                        c.target.pid, c.target.mi
                    ))
                    .font_semibold();
                    small(
                        ui,
                        if ambiguous {
                            "Cannot distinguish these devices"
                        } else {
                            c.location.as_deref().unwrap_or("Location unavailable")
                        },
                    );
                });
            });
        }
        if let Some(i) = pick {
            self.choose(self.choices[i].clone())
        }
    }
    pub fn usb(&mut self, ui: &mut Ui<'_>) {
        panel(ui, |ui| {
            ui.row()
                .w_fill()
                .items_center()
                .justify_between()
                .children(|ui| {
                    title(ui, "Controller and USB port");
                    if ui
                        .button("Scan USB")
                        .icon(IconName::Refresh)
                        .disabled(self.busy())
                        .clicked()
                    {
                        self.request(Work::Scan)
                    }
                });
            self.picker(ui);
            if let Some(r) = self.report.as_ref() {
                let c = &r.choice;
                small(ui, c.title());
                if c.model == Model::DualSense {
                    small(ui, r.topology.description());
                    if r.pipe.is_some_and(|e| {
                        e.dualsense_1khz(c.target, r.stats.rate())
                            == polygon_probe::usb::RateCheck::Consistent
                    }) {
                        ui.text("1000 Hz observed   ·   1 ms open pipe")
                            .text_color(GREEN);
                    }
                    if r.topology == polygon_probe::device::qualification::Status::ExistingHidusbf
                        && r.pipe
                            .is_some_and(|e| e.port == 3 && e.is_dualsense_layout(c.target))
                    {
                        let disabled =
                            self.busy() || !native::usb_installed() || self.setup.installing();
                        let mut action = None;
                        ui.row().items_center().gap(8).children(|ui| {
                            ui.text("Apply via HIDUSBF");
                            for (label, value) in [
                                ("250 Hz", "250"),
                                ("500 Hz", "500"),
                                ("1000 Hz", "1000"),
                                ("Restore", "restore"),
                            ] {
                                if ui.button(label).disabled(disabled).clicked() {
                                    action = Some(value);
                                }
                            }
                        });
                        small(
                            ui,
                            if native::usb_installed() {
                                "Requires UAC and restart confirmation. Input and audio pause. Scan USB after the result."
                            } else {
                                "Install the protected Polygon USB test helper to enable rate changes."
                            },
                        );
                        if let Some(value) = action {
                            self.notice = native::request_usb(value, c.selection_id());
                        }
                    }
                }
                if let Some(key) = goal_key(c) {
                    let mut goal = *self.lib.goals.get(&key).unwrap_or(&0);
                    let before = goal;
                    ui.row().items_center().gap(14).children(|ui| {
                        ui.text("Verification target");
                        ui.select(
                            &mut goal,
                            &[
                                (0, "Off"),
                                (125, "125 Hz"),
                                (250, "250 Hz"),
                                (500, "500 Hz"),
                                (1000, "1000 Hz"),
                            ],
                        )
                        .w(120);
                        if goal == 1000 && c.model == Model::DualSense {
                            use polygon_probe::usb::RateCheck;
                            let check = r.pipe.map_or(RateCheck::Unsupported, |e| {
                                e.dualsense_1khz(c.target, r.stats.rate())
                            });
                            ui.text(match check {
                                RateCheck::Unsupported => "Cannot verify this endpoint",
                                RateCheck::OutsideTarget => "Pipe and delivery outside target",
                                RateCheck::Disagreement => "Pipe and delivery disagree",
                                RateCheck::Consistent => "1 ms pipe and delivery within 2%",
                            })
                            .text_color(
                                if check == RateCheck::Consistent {
                                    GREEN
                                } else {
                                    AMBER
                                },
                            );
                        } else if goal > 0 {
                            let diff = (r.stats.rate() / goal as f64 - 1.).abs();
                            ui.text(if diff <= 0.02 {
                                "Delivery within 2%"
                            } else {
                                "Delivery outside 2%"
                            })
                            .text_color(if diff <= 0.02 {
                                GREEN
                            } else {
                                AMBER
                            });
                        }
                    });
                    if goal != before {
                        if goal == 0 {
                            self.lib.goals.remove(&key);
                        } else {
                            self.lib.goals.insert(key, goal);
                        }
                    }
                    small(
                        ui,
                        "Saved per model and port. Compares Windows reports only. No USB settings change.",
                    );
                }
                if c.model != self.profile().controller_type
                    && ui.button("Create matching preview profile").clicked()
                {
                    let model = c.model;
                    self.add(Profile {
                        controller_type: model,
                        profile_name: model.name().into(),
                        ..Profile::default()
                    });
                }
            }
        });

        if let Some(r) = self.report.as_deref() {
            panel(ui, |ui| {
                ui.row()
                    .w_fill()
                    .justify_between()
                    .items_center()
                    .children(|ui| {
                        frequency(ui, Some(r));
                        stat(ui, "Delivered", format!("{} reports", r.stats.count));
                        stat(ui, "Average", format!("{:.4} ms", r.stats.mean));
                        stat(ui, "Jitter p95", format!("{:.4} ms", r.stats.jitter));
                    });
                trace(ui, r, 85);
                small(
                    ui,
                    "Last 128 intervals, scaled around the median. Sensor freshness and physical bus timing are unknown.",
                );
                if !r.warning.is_empty() {
                    ui.text(&r.warning).text_color(AMBER);
                }
            });
            ui.row().w_fill().gap(16).items_start().children(|ui| {
                panel(ui, |ui| {
                    title(ui, "USB endpoint");
                    row(ui, "Controller", r.choice.model.name());
                    if let Some(e) = r.pipe {
                        row(ui, "Speed / port", format!("{:?}  /  {}", e.speed, e.port));
                        row(
                            ui,
                            "Interface / IN",
                            format!("{:02X}  /  0x{:02X}", r.choice.target.mi, e.address),
                        );
                        for (key, n) in [("Advertised", e.advertised), ("Open pipe", e.pipe)] {
                            row(
                                ui,
                                key,
                                format!(
                                    "bInterval {n}   /   {:.3} ms",
                                    e.speed.period(n).unwrap_or(0) as f32 / 1000.
                                ),
                            );
                        }
                    } else {
                        small(ui, "USB descriptor unavailable");
                    }
                    row(ui, "Parent filter", &r.filter);
                    row(ui, "hidusbf service", &r.service);
                });
                panel(ui, |ui| {
                    title(ui, "Delivery timing");
                    for (k, v) in [
                        ("Median", r.stats.p50),
                        ("Standard deviation", r.stats.sd),
                        ("99th percentile", r.stats.p99),
                        ("Maximum", r.stats.max),
                    ] {
                        row(ui, k, format!("{v:.5} ms"))
                    }
                    row(
                        ui,
                        "Late / short",
                        format!("{}  /  {}", r.stats.late, r.stats.short),
                    );
                    row(
                        ui,
                        "Counter repeats / jumps",
                        if r.stats.has_counter {
                            format!("{}  /  {}", r.stats.repeats, r.stats.jumps)
                        } else {
                            "Unavailable".into()
                        },
                    );
                    small(ui, "Counter jumps alone cannot prove lost samples.");
                });
            });
            panel(ui, |ui| {
                title(ui, "Read-only diagnostics");
                small(
                    ui,
                    "Service state alone cannot confirm an override. Compare the open pipe with measured reports.",
                );
                if ui
                    .button(format!("USB HID collections ({})", r.rows.len()))
                    .icon(IconName::Usb)
                    .clicked()
                {
                    self.list = !self.list
                }
                if self.list {
                    for line in &r.rows {
                        small(ui, line)
                    }
                }
            });
        } else {
            small(
                ui,
                "Choose a controller above or scan for a USB connection.",
            )
        }
    }
    pub(crate) fn add(&mut self, mut p: Profile) {
        if self.lib.profiles.len() >= 64 {
            self.notice = "Library limit reached".into();
            return;
        }

        p.profile_name = self.lib.unique(&p.profile_name);
        self.lib.last = self.lib.profiles.len();
        self.lib.profiles.push(p);
        self.changed_profile();
        self.queue_profile();
        self.notice = "Draft added. Save changes to keep it.".into();
    }
    pub(super) fn quick_profile(&mut self, mode: routing::Mode) {
        self.add(Profile {
            profile_name: format!("{} output", mode.name()),
            actions: polygon_probe::profile::Actions {
                enabled: true,
                mode,
                ..Default::default()
            },
            ..Default::default()
        });
    }
    pub(super) fn create_for_model(&mut self) {
        if self.new_model == Model::DualSense {
            self.quick_profile(routing::Mode::DualSense);
        } else {
            self.add(Profile {
                controller_type: self.new_model,
                profile_name: format!("{} tuning", self.new_model.name()),
                actions: polygon_probe::profile::Actions {
                    enabled: true,
                    mode: routing::Mode::Xbox,
                    ..Default::default()
                },
                ..Default::default()
            });
        }
    }
    pub(super) fn delete_profile(&mut self) -> std::io::Result<()> {
        let i = self.lib.last;
        if i == 0 || self.auto.pending || self.route.is_some() {
            return Err(std::io::Error::other(
                "Stop output first. Default cannot be deleted.",
            ));
        }
        // Drafts are always appended. Persist only the deletion so unrelated
        // unsaved changes do not become active through the tray.
        if i < self.saved.profiles.len() {
            let mut saved = self.saved.clone();
            let removed = saved.profiles.remove(i);
            saved.preset_removed |= removed
                .profile_name
                .eq_ignore_ascii_case("Dualsense NoDeadzone 1000");
            saved.last = 0;
            saved.save(
                self.dir
                    .as_deref()
                    .ok_or(std::io::Error::other("Local folder unavailable"))?,
            )?;
            self.lib.preset_removed = saved.preset_removed;
            self.saved = saved;
        }
        self.lib.profiles.remove(i);
        self.lib.last = 0;
        self.changed_profile();
        self.auto = Default::default();
        self.shell.refresh = true;
        Ok(())
    }
    pub fn profiles(&mut self, ui: &mut Ui<'_>) {
        if let Some(path) = ui.file_dialog_result("import").and_then(|p| p.first()) {
            match Profile::load(path) {
                Ok(mut p) => {
                    p.actions.enabled = false;
                    self.add(p)
                }
                Err(e) => self.notice = format!("Import failed: {e}"),
            }
        }
        if let Some(path) = ui.file_dialog_result("export").and_then(|p| p.first()) {
            self.notice = match self.profile().save(path) {
                Ok(()) => "Exported JSON".into(),
                Err(e) => format!("Export failed: {e}"),
            }
        }
        ui.row().w_fill().gap(12).children(|ui| {
            for (model, image, _) in &self.art {
                let active = self.new_model == *model;
                let (pressed, card) = ui
                    .column()
                    .w_fill()
                    .items_center()
                    .p(8)
                    .gap(4)
                    .rounded(12)
                    .bg(SURFACE)
                    .border(1, if active { GREEN } else { EDGE })
                    .hover(|s| s.border(1, GREEN))
                    .children_with_response(|ui| {
                        ui.image(image).size(160, 90);
                        ui.button(model.name()).w_fill().clicked()
                    });
                if card.hovered() {
                    ui.set_cursor(cpui::CursorIcon::Pointer);
                }
                if pressed || card.clicked() {
                    self.new_model = *model;
                }
            }
        });
        ui.row().w_fill().gap(14).items_start().children(|ui| {
            ui.column().w(308).gap(10).children(|ui| {
                panel(ui, |ui| {
                    title(ui, "My profiles");
                    if ui
                        .button("New profile")
                        .icon(IconName::Plus)
                        .w_fill()
                        .clicked()
                    {
                        self.create_for_model();
                    }
                    let mut pick = None;
                    for (model, _, icon) in &self.art {
                        if *model != self.new_model {
                            continue;
                        }
                        for (i, p) in self
                            .lib
                            .profiles
                            .iter()
                            .enumerate()
                            .filter(|(_, p)| p.controller_type == *model)
                        {
                            ui.row().items_center().gap(6).w_fill().children(|ui| {
                                ui.image(icon).size(26, 26);
                                let [r, g, b] = p.light_color.rgb();
                                dot(ui, Color::hex(u32::from_be_bytes([0, r, g, b])));
                                let mut index = self.lib.last;
                                if ui.sidebar_item(&mut index, i, &p.profile_name).changed() {
                                    pick = Some(i);
                                }
                            });
                        }
                    }
                    if let Some(i) = pick {
                        self.lib.last = i;
                        self.changed_profile();
                        self.queue_profile();
                        ui.waker().wake();
                    }
                    divider(ui);
                    if ui
                        .button("Import JSON")
                        .icon(IconName::Upload)
                        .w_fill()
                        .clicked()
                    {
                        ui.show_file_dialog(
                            "import",
                            FileDialog::open_file().filter("JSON", &["json"]),
                        );
                    }
                });
            });
            panel(ui, |ui| {
                if self.profile().controller_type != self.new_model {
                    title(ui, self.new_model.name());
                    small(
                        ui,
                        if self
                            .lib
                            .profiles
                            .iter()
                            .any(|p| p.controller_type == self.new_model)
                        {
                            "Choose a profile to use it, or create a new one."
                        } else {
                            "Choose New profile to start tuning both sticks."
                        },
                    );
                    if let Some(route) = &self.route
                        && ui.button("Stop output").clicked()
                    {
                        route.status.cancel();
                    }
                    return;
                }
                ui.row()
                    .w_fill()
                    .items_center()
                    .justify_between()
                    .children(|ui| {
                        title(ui, "Profile name");
                        if let Some(route) = &self.route
                            && ui.button("Stop output").clicked()
                        {
                            route.status.cancel();
                        }
                    });
                if self.lib.last == 0 {
                    ui.text(&self.profile().profile_name).font_semibold();
                } else {
                    ui.text_input(&mut self.profile_mut().profile_name)
                        .w_fill()
                        .aria_label("Profile name");
                }
                ui.row().items_center().gap(10).children(|ui| {
                    let [r, g, b] = self.profile().light_color.rgb();
                    dot(ui, Color::hex(u32::from_be_bytes([0, r, g, b])));
                    label(
                        ui,
                        if self.new_model == Model::DualSense {
                            "Lightbar"
                        } else {
                            "Profile color"
                        },
                    );
                    ui.select(
                        &mut self.profile_mut().light_color,
                        &polygon_probe::profile::LightColor::OPTIONS,
                    )
                    .w(130);
                });
                if ui.button("Tune sticks").primary().w_fill().clicked() {
                    self.page = 1;
                }
                if self.new_model != Model::DualSense {
                    small(ui, "Connect one matching controller over USB.");
                }
                self.profile_actions(ui);
                ui.switch(&mut self.advanced, "Device and game filters");
                if self.advanced {
                    row(ui, "Model", self.profile().controller_type.name());
                    label(ui, "Device alias");
                    if ui
                        .text_input(&mut self.device_field)
                        .w_fill()
                        .placeholder("Any device of this model")
                        .changed()
                    {
                        self.profile_mut().device = optional(&self.device_field)
                    }
                    label(ui, "Game label");
                    if ui
                        .text_input(&mut self.game_field)
                        .w_fill()
                        .placeholder("All games")
                        .changed()
                    {
                        self.profile_mut().game = optional(&self.game_field)
                    }
                    small(
                        ui,
                        "Matching uses the manual labels in Settings. No game detection runs.",
                    );
                }
                ui.row().gap(8).children(|ui| {
                    if ui.button("Duplicate").icon(IconName::Copy).clicked() {
                        self.add(self.profile().clone())
                    }
                    if ui.button("Export JSON").icon(IconName::Download).clicked() {
                        ui.show_file_dialog(
                            "export",
                            FileDialog::save_file()
                                .file_name("profile.json")
                                .filter("JSON", &["json"]),
                        )
                    }
                });
                if self.lib.last != 0 {
                    let blocked = self.auto.pending || self.route.is_some();
                    if ui
                        .button("Delete profile")
                        .danger()
                        .disabled(blocked)
                        .clicked()
                    {
                        ui.open_dialog("delete-profile");
                    }
                    if blocked {
                        small(ui, "Stop output before deleting a profile.");
                    }
                    if ui
                        .alert_dialog(
                            "delete-profile",
                            format!("Delete {}?", self.profile().profile_name),
                        )
                        .description(
                            "This removes the profile from Polygon and returns to Default.",
                        )
                        .cancel("Cancel")
                        .confirm("Delete")
                        .danger()
                        .confirmed()
                    {
                        self.notice = match self.delete_profile() {
                            Ok(()) => "Profile deleted".into(),
                            Err(e) => format!("Delete failed: {e}"),
                        };
                    }
                }
            });
        });
    }
    pub fn settings(&mut self, ui: &mut Ui<'_>) {
        panel(ui, |ui| {
            title(ui, "Preview behavior");
            ui.switch(&mut self.lib.check, "Measure for two seconds on launch");
            ui.switch(
                &mut self.lib.restore,
                "Restore the last saved profile on launch",
            );
            if self.lib.restore {
                ui.switch(
                    &mut self.lib.resume_output,
                    "Apply saved game output and HidHide on launch",
                );
                small(
                    ui,
                    "Uses the last profile’s settings. USB rate changes still require confirmation.",
                );
            }
            ui.switch(&mut self.lib.live, "Live plots in Stick tuning");
            if ui
                .switch(&mut self.lib.high_contrast, "Increase control contrast")
                .changed()
            {
                ui.set_theme(controls(self.lib.high_contrast))
            }
            ui.row().items_center().gap(15).children(|ui| {
                ui.text("Plot limit");
                ui.select(
                    &mut self.lib.fps,
                    &[
                        (10, "10 fps"),
                        (20, "20 fps"),
                        (30, "30 fps"),
                        (60, "60 fps"),
                    ],
                )
                .w(110);
                small(ui, "Plot refresh only. USB polling stays unchanged.");
            });
        });
        panel(ui, |ui| {
            title(ui, "Windows integration");
            ui.switch(&mut self.lib.minimize_tray, "Minimize to tray");
            ui.switch(&mut self.lib.close_tray, "Close to tray instead of exiting");
            ui.switch(&mut self.lib.start_hidden, "Start hidden in the tray");
            ui.switch(&mut self.lib.notifications, "Allow Windows notifications");
            small(
                ui,
                "Save changes to apply. Use Open or Exit from the tray menu.",
            );
            ui.row().items_center().gap(12).children(|ui| {
                let enabled = self.shell.startup == native::Startup::On;
                if ui
                    .button(if enabled {
                        "Remove from startup"
                    } else {
                        "Start with Windows"
                    })
                    .disabled(self.shell.startup == native::Startup::Unavailable || self.offline)
                    .clicked()
                {
                    self.notice = match native::set_startup(!enabled) {
                        Ok(()) => {
                            self.event(shell::Event::StartupChanged);
                            "Sign-in setting updated".into()
                        }
                        Err(e) => format!("Startup unchanged or unverified. {e}"),
                    };
                    self.shell.startup = native::startup();
                }
                small(
                    ui,
                    match self.shell.startup {
                        native::Startup::Unavailable => "Unavailable or registered by another copy",
                        native::Startup::On => "Registered for this user · changes immediately",
                        native::Startup::Off => "Off · registers this copy immediately",
                    },
                );
            });
        });
        panel(ui, |ui| {
            title(ui, "Manual profile matching");
            ui.row().w_fill().gap(12).children(|ui| {
                ui.text_input(&mut self.lib.alias)
                    .placeholder("Device alias")
                    .aria_label("Current device")
                    .w_fill();
                ui.text_input(&mut self.lib.game)
                    .placeholder("Game label")
                    .aria_label("Current game")
                    .w_fill();
            });
            small(
                ui,
                "Use the same labels as your profile. An alias does not identify a physical device.",
            );
        });
        panel(ui, |ui| {
            title(ui, "Diagnostics");
            row(ui, "Interface", "CPUI 0.4.3   /   CPU rendered");
            row(
                ui,
                "Game output",
                if self.route.is_some() {
                    "Session open"
                } else {
                    "Off"
                },
            );
            if let Some(r) = &self.report {
                row(ui, "hidusbf service", &r.service);
                if ui.button("Copy diagnostics").icon(IconName::Copy).clicked() {
                    ui.copy_text(format!("Polygon {} | {} USB | {:?} | hidusbf {} | {} reports | {:.3} Hz | p95 jitter {:.5} ms | age {} s",env!("CARGO_PKG_VERSION"),r.choice.model.name(),r.pipe,r.service,r.stats.count,r.stats.rate(),r.stats.jitter,r.time.elapsed().as_secs()));
                    self.notice = "Copied without controller serial or axis history".into();
                }
            }
            small(ui, "Session events · most recent first · 32 maximum");
            if self.shell.history.is_empty() {
                small(ui, "No events yet");
            }
            for e in self.shell.history.iter().rev() {
                small(ui, e.label());
            }
        });
        self.about(ui);
    }
    pub(super) fn about(&mut self, ui: &mut Ui<'_>) {
        panel(ui, |ui| {
            title(ui, "About");
            ui.row().items_center().gap(14).children(|ui| {
                ui.image(&self.logo).size(54, 54);
                ui.column().gap(4).children(|ui| {
                    ui.text(concat!("Polygon   v", env!("CARGO_PKG_VERSION")))
                        .font_bold()
                        .text_size(20);
                    small(
                        ui,
                        "Windows 10 / 11   ·   x64 preview   ·   Created by mfshaho",
                    );
                });
            });
            divider(ui);
            row(ui, "License", "GNU GPL v3 only");
            row(ui, "Interface", "CPUI by Chenyme and DEEIX AI");
            row(ui, "Virtual controllers", "USB/IP for Windows and ViGEmBus");
            row(ui, "Controller visibility", "HidHide by Nefarius");
            row(ui, "USB polling", "HIDUSBF by LordOfMice");
            small(
                ui,
                "Independent project. PlayStation and Xbox trademarks belong to their respective owners.",
            );
            ui.row().items_center().gap(14).children(|ui| {
                for (name, path) in [
                    ("GitHub", ""),
                    ("Credits and licenses", "/blob/main/THIRD_PARTY_NOTICES.md"),
                    ("Report an issue", "/issues/new"),
                ] {
                    if ui.button(name).link().clicked()
                        && native::browse(&format!("{}{path}", setup::REPO)).is_err()
                    {
                        self.notice = "Browser unavailable".into();
                    }
                }
                if ui.button("Updates").link().clicked() {
                    self.page = 7;
                }
            });
        });
    }
}
fn optional(s: &str) -> Option<String> {
    (!s.trim().is_empty()).then(|| s.trim().to_owned())
}
pub(super) fn short(s: &str) -> String {
    if s.chars().count() > 19 {
        format!("{}...", s.chars().take(16).collect::<String>())
    } else {
        s.to_owned()
    }
}
pub(super) fn goal_key(c: &Choice) -> Option<String> {
    Some(format!(
        "{:04X}:{:04X}:{:02X}@{}",
        c.target.vid,
        c.target.pid,
        c.target.mi,
        c.location.as_ref()?
    ))
}

impl Polygon {
    pub fn game_output(&mut self, ui: &mut Ui<'_>) {
        use routing::Mode;
        if let Some(r) = &self.route {
            ui.request_repaint_after(std::time::Duration::from_millis(500));
            panel(ui, |ui| {
                let n = r.status.delivered.load(Ordering::Relaxed);
                let stopping = r.status.stop.load(Ordering::Acquire);
                ui.row()
                    .items_center()
                    .w_fill()
                    .justify_between()
                    .children(|ui| {
                        title(
                            ui,
                            if stopping {
                                "Stopping output"
                            } else if n == 0 {
                                "Connecting controller"
                            } else {
                                "Sending tuned input"
                            },
                        );
                        if ui.button("Stop output").disabled(stopping).clicked() {
                            r.status.cancel();
                        }
                    });
                row(ui, "Virtual controller", r.mode.name());
                row(ui, "Session profile", &r.profile.profile_name);
                if r.status.light_failed.load(Ordering::Acquire) {
                    small(
                        ui,
                        "Lightbar unavailable. Check the wired DualSense on port 3.",
                    );
                }
                row(ui, "Reports submitted", n.to_string());
                if r.profile.actions.hide {
                    row(
                        ui,
                        "Physical controller",
                        if r.status.hidden.load(Ordering::Acquire) {
                            "Hidden"
                        } else {
                            "Waiting for HidHide"
                        },
                    );
                }
                if r.profile.actions.audio {
                    row(
                        ui,
                        "Audio haptics",
                        if r.status.audio_ready.load(Ordering::Acquire) {
                            format!("{} frames sent", r.status.rendered.load(Ordering::Relaxed))
                        } else {
                            "Waiting for DualSense playback".into()
                        },
                    );
                }
                if r.mode == Mode::DualSense {
                    row(
                        ui,
                        "Reports skipped",
                        r.status.skipped.load(Ordering::Relaxed).to_string(),
                    );
                    row(
                        ui,
                        "Game feedback received",
                        r.status.feedback.load(Ordering::Relaxed).to_string(),
                    );
                    row(
                        ui,
                        "Feedback forwarded",
                        r.status.relayed.load(Ordering::Relaxed).to_string(),
                    );
                }
                if self.profile().left_stick != r.profile.left_stick
                    || self.profile().right_stick != r.profile.right_stick
                {
                    ui.text("Profile changed. Stop and restart to use the new settings.")
                        .text_color(AMBER);
                }
                small(
                    ui,
                    "Output continues while minimized. Stop before USB changes or calibration.",
                );
            });
        } else {
            panel(ui, |ui| {
                title(ui, "Physical input");
                if let Some(c) = &self.selected {
                    small(ui, c.title());
                } else {
                    small(ui, "Select your wired controller on the USB polling page.");
                }
                row(ui, "Profile", &self.profile().profile_name);
                if ui
                    .button("Select controller")
                    .disabled(self.busy())
                    .clicked()
                {
                    self.page = 2;
                    self.request(Work::Scan);
                }
            });
            panel(ui, |ui| {
                title(ui, "Virtual controller");
                let native = self.profile().controller_type == Model::DualSense;
                if !native && self.mode == Mode::DualSense {
                    self.mode = self.profile().actions.mode;
                    if self.mode == Mode::DualSense {
                        self.mode = Mode::Xbox;
                    }
                }
                ui.row().items_center().gap(14).children(|ui| {
                    ui.select(
                        &mut self.mode,
                        if !native {
                            &[(Mode::Xbox, "Xbox 360"), (Mode::DS4, "DualShock 4")]
                        } else {
                            &[
                                (Mode::DualSense, "DualSense"),
                                (Mode::Xbox, "Xbox 360"),
                                (Mode::DS4, "DualShock 4"),
                            ]
                        },
                    )
                    .w(190);
                    small(
                        ui,
                        if self.mode == Mode::DualSense {
                            "USB/IP  ·  Local HID"
                        } else {
                            "ViGEmBus  ·  Legacy"
                        },
                    );
                });
                if self.mode == Mode::DualSense {
                    ui.switch(
                        &mut self.feedback,
                        "Send game rumble and supported trigger effects to the DualSense",
                    );
                    ui.switch(
                        &mut self.manual_audio,
                        "Audio haptics · four-channel DualSense playback",
                    );
                } else {
                    self.feedback = false;
                    self.manual_audio = false;
                    small(
                        ui,
                        "Standard buttons, sticks and triggers. No game feedback in compatibility mode.",
                    );
                }
                if native {
                    ui.switch(
                        &mut self.manual_hide,
                        "Hide physical controller during output",
                    );
                } else {
                    self.manual_hide = false;
                }
                let ready = !self.offline
                    && !self.busy()
                    && self
                        .selected
                        .as_ref()
                        .is_some_and(polygon_probe::output::supported_source)
                    && self.active();
                if !ready {
                    small(
                        ui,
                        "Measure a wired controller and select a matching profile.",
                    );
                }
                if ui
                    .button("Start game output")
                    .primary()
                    .disabled(!ready)
                    .clicked()
                    && let Some(c) = self.selected.clone()
                {
                    if !self.preflight(self.mode, self.manual_hide) {
                        return;
                    }
                    let mut session = self.profile().clone();
                    session.actions = polygon_probe::profile::Actions {
                        mode: self.mode,
                        feedback: self.feedback,
                        hide: self.manual_hide,
                        audio: self.manual_audio,
                        ..Default::default()
                    };
                    self.auto = Default::default();
                    match routing::Route::start(
                        c,
                        session,
                        self.mode,
                        self.feedback,
                        ui.waker().clone(),
                    ) {
                        Ok(r) => {
                            self.route = Some(r);
                            self.notice.clear();
                            ui.request_repaint();
                        }
                        Err(e) => self.notice = format!("Cannot start output. {e}"),
                    }
                }
                small(
                    ui,
                    "Start uses the current profile snapshot. Stop and restart after edits.",
                );
            });
        }
        panel(ui, |ui| {
            title(ui, "Avoid duplicate input");
            small(
                ui,
                "Hiding requires HidHide with normal cloaking on. Only this session’s changes are undone.",
            );
            if ui
                .button("Open HidHide Client")
                .disabled(self.offline)
                .clicked()
                && let Err(e) = native::hidhide()
            {
                self.notice = format!("HidHide Client unavailable. {e}");
            }
            small(
                ui,
                "Keep the virtual device visible. Stop output before manually editing HidHide.",
            );
        });
    }
}
