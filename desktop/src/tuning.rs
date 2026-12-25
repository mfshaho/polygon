use super::*;
use cpui::{Color, Rect, Sizing};
use polygon_probe::stick::{Curve, Settings, Stick};
fn slider(ui: &mut Ui<'_>, name: &str, v: &mut f32, min: f32, max: f32) {
    ui.row().w_fill().gap(8).items_center().children(|ui| {
        ui.text(name).w(97);
        ui.slider(v, min..=max)
            .step(0.001)
            .w_fill()
            .aria_label(name);
        ui.number_input(v, min..=max)
            .step(0.001)
            .decimals(3)
            .no_steppers()
            .w(70)
            .aria_label(name);
    });
}
fn point(raw: [u8; 4], right: bool) -> [u8; 2] {
    let k = if right { 2 } else { 0 };
    [raw[k], raw[k + 1]]
}
fn raw_xy([a, b]: [u8; 2]) -> [f32; 2] {
    [a as f32 / 127.5 - 1., b as f32 / 127.5 - 1.]
}
impl Polygon {
    pub fn plots(&self, ui: &mut Ui<'_>, height: i32) {
        ui.row().w_fill().gap(10).children(|ui| {
            for right in [false, true] {
                let (name, cfg, stick) = if right {
                    ("Right", &self.profile().right_stick, self.compiled.1)
                } else {
                    ("Left", &self.profile().left_stick, self.compiled.0)
                };
                ui.column().w_fill().items_center().gap(5).children(|ui| {
                    ui.canvas(Sizing::FILL, height).aria_label(name).paint(|p| {
                        let (w, h) = p.size();
                        let r = w.min(h) * 0.44;
                        if r < 2. {
                            return;
                        }
                        let center = (w / 2., h / 2.);
                        let at = |x: f32, y: f32| (center.0 + r * x, center.1 + r * y);
                        disc(p, center, r, Color::hex(0x22352F));
                        disc(p, center, r * cfg.outer_deadzone, BG);
                        if cfg.inner_deadzone > 0. {
                            disc(p, center, r * cfg.inner_deadzone, Color::hex(0x47402B))
                        }
                        for f in [0.25, 0.5, 0.75] {
                            p.circle(center, r * f, 1., EDGE)
                        }
                        for i in 0..32 {
                            let (y, x) = (i as f32 * std::f32::consts::TAU / 32.).sin_cos();
                            let k = if i % 4 == 0 { 1.095 } else { 1.045 };
                            p.line(at(x, y), at(x * k, y * k), 1., Color::hex(0x536164));
                        }
                        p.line(at(-1., 0.), at(1., 0.), 1., EDGE);
                        p.line(at(0., -1.), at(0., 1.), 1., EDGE);
                        p.circle(center, r, 1.2, Color::hex(0x586669));
                        p.circle(center, r * cfg.outer_deadzone, 1., Color::hex(0x447260));
                        if self.page == 1 {
                            for sample in &self.trail {
                                let [x, y] = raw_xy(point(*sample, right));
                                disc(p, at(x, y), 1.5, Color::hex(0x507794));
                            }
                        }
                        if let Some(a) = self.raw {
                            let v = point(a, right);
                            let [x, y] = raw_xy(v);
                            p.circle(at(x, y), 6., 1.8, RAW);
                            if self.active() {
                                let [x, y] = stick.apply(v);
                                disc(p, at(x, y), 4., GREEN);
                            }
                        }
                    });
                    if let Some(a) = self.raw {
                        let [x, y] = point(a, right);
                        small(ui, format!("{name}    {x} / {y}"));
                    } else {
                        small(ui, name)
                    }
                });
            }
        });
    }
    pub fn tuning(&mut self, ui: &mut Ui<'_>) {
        let mut linked = self.profile().linked;
        ui.row()
            .w_fill()
            .justify_between()
            .items_center()
            .children(|ui| {
                ui.row().gap(8).items_center().children(|ui| {
                    ui.select(
                        &mut self.right,
                        &[(false, "Left stick"), (true, "Right stick")],
                    )
                    .w(118);
                    ui.switch(&mut linked, "Link settings");
                });
                ui.switch(&mut self.lib.live, "Live preview");
            });
        if self.route.is_some() {
            small(
                ui,
                "Live input comes from game output. Restart output after editing your curve.",
            );
        } else if !self.active() {
            ui.text("Select a USB controller and a matching profile to preview input.")
                .text_color(AMBER);
        }
        let mut s = if self.right {
            self.profile().right_stick.clone()
        } else {
            self.profile().left_stick.clone()
        };
        let before = s.clone();
        let stick = if self.right {
            self.compiled.1
        } else {
            self.compiled.0
        };
        ui.row().w_fill().gap(16).items_start().children(|ui| {
            panel(ui, |ui| {
                title(ui, "Deadzones");
                slider(
                    ui,
                    "Inner",
                    &mut s.inner_deadzone,
                    0.,
                    (s.outer_deadzone - 0.001).min(0.5),
                );
                slider(
                    ui,
                    "Outer",
                    &mut s.outer_deadzone,
                    (s.inner_deadzone + 0.001).max(0.5),
                    1.,
                );
                slider(ui, "Axial", &mut s.axial_deadzone, 0., 0.5);
                slider(ui, "Anti-deadzone", &mut s.anti_deadzone, 0., 1.);
                divider(ui);
                ui.row()
                    .items_center()
                    .justify_between()
                    .w_fill()
                    .children(|ui| {
                        title(ui, "Response");
                        let mut preset = match s.curve_type {
                            Curve::Linear => 0,
                            Curve::Power if s.curve_gamma.unwrap_or(1.) >= 1. => 1,
                            Curve::Power => 2,
                            Curve::Custom => 3,
                        };
                        if ui
                            .select(
                                &mut preset,
                                &[(0, "Linear"), (1, "Precise"), (2, "Dynamic"), (3, "Custom")],
                            )
                            .w(124)
                            .changed()
                        {
                            match preset {
                                0 => s.curve_type = Curve::Linear,
                                1 | 2 => {
                                    s.curve_type = Curve::Power;
                                    s.curve_gamma = Some(if preset == 1 { 1.6 } else { 0.7 });
                                }
                                _ => {
                                    s.curve_type = Curve::Custom;
                                    if s.curve_points.len() < 3 {
                                        s.curve_points = vec![
                                            [0., 0.],
                                            [0.25, 0.14],
                                            [0.5, 0.46],
                                            [0.75, 0.82],
                                            [1., 1.],
                                        ]
                                    }
                                }
                            }
                        }
                    });
                graph(
                    ui,
                    &mut s,
                    stick,
                    &mut self.drag,
                    self.raw.map(|a| point(a, self.right)),
                );
                if s.curve_type == Curve::Power {
                    slider(ui, "Exponent", s.curve_gamma.get_or_insert(1.5), 0.5, 4.)
                }
                if s.curve_type == Curve::Custom {
                    small(ui, "Drag points or enter X and Y from 0 to 1.");
                    for i in 1..s.curve_points.len() - 1 {
                        ui.key(i, |ui| {
                            ui.row().gap(6).items_center().children(|ui| {
                                small(ui, format!("P{i}"));
                                for axis in 0..2 {
                                    let d = if axis == 0 { 0.0011 } else { 0. };
                                    let lo = s.curve_points[i - 1][axis] + d;
                                    let hi = s.curve_points[i + 1][axis] - d;
                                    if lo < hi {
                                        ui.number_input(&mut s.curve_points[i][axis], lo..=hi)
                                            .step(0.01)
                                            .decimals(3)
                                            .no_steppers()
                                            .w(102)
                                            .aria_label(if axis == 0 { "X" } else { "Y" });
                                    }
                                }
                            })
                        });
                    }
                }
            });
            ui.column().w_fill().gap(14).children(|ui| {
                panel(ui, |ui| {
                    title(ui, "Input monitor");
                    self.plots(ui, 132);
                    ui.row().items_center().gap(8).children(|ui| {
                        dot(ui, RAW);
                        small(ui, "Raw");
                        dot(ui, GREEN);
                        small(ui, "Tuned preview");
                    });
                });
                panel(ui, |ui| self.calibration(ui));
            });
        });
        if s != before || linked != self.profile().linked {
            let mut p = self.profile().clone();
            p.linked = linked;
            match p.edit(self.right, s) {
                Ok(()) => {
                    *self.profile_mut() = p;
                    self.recompile();
                    ui.request_repaint()
                }
                Err(e) => self.notice = e.into(),
            }
        }
    }
    fn calibration(&mut self, ui: &mut Ui<'_>) {
        title(ui, "Calibration");
        let busy = self
            .job
            .as_ref()
            .is_some_and(|j| matches!(j.work, Work::Center | Work::Ring(_)));
        let l = self.profile().left_stick.center_offset;
        let r = self.profile().right_stick.center_offset;
        if busy {
            small(
                ui,
                if matches!(self.job.as_ref().map(|j| j.work), Some(Work::Center)) {
                    "Keep both sticks released"
                } else {
                    "Rotate both sticks around the outer rim"
                },
            );
            ui.progress(f64::from(self.progress.min(1.))).w_fill();
            if self.coverage != [0; 2] {
                small(
                    ui,
                    format!(
                        "Sectors    L {}/32    R {}/32",
                        self.coverage[0], self.coverage[1]
                    ),
                )
            }
            if ui.button("Cancel").clicked()
                && let Some(j) = &self.job
            {
                j.cancel()
            }
        } else if let Some(result) = &self.cal {
            match result {
                Outcome::Center(c) => {
                    small(
                        ui,
                        format!(
                            "Center L {:.1}, {:.1}   R {:.1}, {:.1}",
                            c.centers[0].x, c.centers[0].y, c.centers[1].x, c.centers[1].y
                        ),
                    );
                    small(
                        ui,
                        format!(
                            "Noise estimate   {:.3} / {:.3}",
                            c.suggested[0], c.suggested[1]
                        ),
                    );
                    small(ui, "Accepting resets previous ring gains.");
                }
                Outcome::Ring(r) => small(
                    ui,
                    format!(
                        "Circularity error   L {:.2}%   R {:.2}%",
                        r.error_percent[0], r.error_percent[1]
                    ),
                ),
                _ => (),
            }
            ui.row().gap(8).children(|ui| {
                if ui.button("Use in preview").primary().clicked() {
                    match self.cal.take() {
                        Some(Outcome::Center(c)) => {
                            let p = self.profile_mut();
                            p.left_stick.center_offset = c.centers[0];
                            p.right_stick.center_offset = c.centers[1];
                            p.left_stick.gains = None;
                            p.right_stick.gains = None;
                        }
                        Some(Outcome::Ring(r)) => {
                            let p = self.profile_mut();
                            p.left_stick.gains = Some(r.gains[0]);
                            p.right_stick.gains = Some(r.gains[1]);
                        }
                        _ => (),
                    }
                    self.recompile();
                }
                if ui.button("Discard").clicked() {
                    self.cal = None;
                }
            });
        } else {
            small(ui, "1   Release both sticks for 2 seconds.");
            small(ui, "2   Rotate both along the rim for 5 seconds.");
            ui.row().gap(8).children(|ui| {
                if ui
                    .button("Measure center")
                    .disabled(!self.active() || self.route.is_some())
                    .clicked()
                {
                    self.request(Work::Center)
                }
                if ui
                    .button("Measure ring")
                    .disabled(!self.active() || self.route.is_some())
                    .clicked()
                {
                    self.request(Work::Ring([l, r]))
                }
            });
            small(
                ui,
                format!(
                    "Centers   L {:.1}, {:.1}   R {:.1}, {:.1}",
                    l.x, l.y, r.x, r.y
                ),
            );
            small(
                ui,
                if self.profile().left_stick.gains.is_some() {
                    "Ring correction enabled"
                } else {
                    "Ring correction off"
                },
            );
        }
    }
}
fn graph(
    ui: &mut Ui<'_>,
    s: &mut Settings,
    stick: Stick,
    drag: &mut Option<usize>,
    raw: Option<[u8; 2]>,
) {
    let area = ui
        .canvas(Sizing::FILL, 132)
        .aria_label("Response curve")
        .track_pointer()
        .paint(|p| {
            let (w, h) = p.size();
            if w < 20. || h < 20. {
                return;
            }
            p.rounded(Rect::new(0., 0., w, h), 6., BG);
            let at = |x: f32, y: f32| (8. + x * (w - 16.), h - 8. - y * (h - 16.));
            for i in 0..=4 {
                let t = i as f32 / 4.;
                p.line(at(t, 0.), at(t, 1.), 1., EDGE);
                p.line(at(0., t), at(1., t), 1., EDGE);
            }
            p.line(at(0., 0.), at(1., 1.), 1., DIM);
            for i in 0..100 {
                let x = i as f32 / 100.;
                let v = (i + 1) as f32 / 100.;
                p.line(
                    at(x, stick.response(x)),
                    at(v, stick.response(v)),
                    2.,
                    GREEN,
                )
            }
            if s.curve_type == Curve::Custom {
                for &[x, y] in &s.curve_points {
                    disc(p, at(x, y), 5., GREEN);
                    disc(p, at(x, y), 2., BG)
                }
            }
            if let Some(raw) = raw {
                let r = stick.curve_input(raw);
                disc(p, at(r, stick.response(r)), 4., RAW)
            }
        });
    if area.pressed()
        && s.curve_type == Curve::Custom
        && let Some((x, y)) = ui.pointer()
    {
        let b = area.rect();
        let x = (x - b.x - 8.) / (b.w - 16.).max(1.);
        let y = 1. - (y - b.y - 8.) / (b.h - 16.).max(1.);
        if drag.is_none() {
            *drag = (1..s.curve_points.len() - 1).find(|&i| {
                let a = s.curve_points[i];
                (a[0] - x).abs() < 0.08 && (a[1] - y).abs() < 0.14
            })
        }
        if let Some(i) = *drag
            && i + 1 < s.curve_points.len()
        {
            let a = s.curve_points[i - 1];
            let b = s.curve_points[i + 1];
            if b[0] - a[0] > 0.0022 {
                s.curve_points[i] = [x.clamp(a[0] + 0.0011, b[0] - 0.0011), y.clamp(a[1], b[1])];
            }
        }
    } else {
        *drag = None
    }
    ui.row().w_fill().justify_between().children(|ui| {
        small(ui, "0%");
        small(ui, "Deflection / output");
        small(ui, "100%");
    });
}
