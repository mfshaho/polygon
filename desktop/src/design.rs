use cpui::{Bitmap, Color, FillRule, Painter, Path, Rect, Sizing, StrokeStyle, Theme, Ui};
pub const GREEN: Color = Color::hex(0x42F58D);
pub const BG: Color = Color::hex(0x101315);
pub const SIDE: Color = Color::hex(0x14181B);
pub const SURFACE: Color = Color::hex(0x191E21);
pub const EDGE: Color = Color::hex(0x30383B);
pub const TEXT: Color = Color::hex(0xEFF5F2);
pub const DIM: Color = Color::hex(0xA5B3B0);
pub const RAW: Color = Color::hex(0x88BFFF);
pub const AMBER: Color = Color::hex(0xFFC56B);
pub fn theme() -> Theme {
    let mut t = Theme::dark().with_accent(GREEN);
    t.background = BG;
    t.danger = Color::hex(0xBA263C);
    t.danger_hover = Color::hex(0xD12D43);
    t.danger_active = Color::hex(0x991C30);
    t.danger_foreground = Color::hex(0xFFFFFF);
    t.surface = SURFACE;
    t.border = EDGE;
    t.border_strong = Color::hex(0x49565A);
    t.foreground = TEXT;
    t.muted_foreground = DIM;
    t.muted = Color::hex(0x232A2E);
    t.accent_foreground = Color::hex(0x08160F);
    t.ring = GREEN;
    t.radius = 6.;
    t.font_size = 14.;
    t.control_height = 34.;
    t.row_height = 39.;
    t.motion = 0.;
    t
}
pub fn controls(contrast: bool) -> Theme {
    let mut t = theme();
    if contrast {
        t.border = Color::hex(0x829490);
        t.muted_foreground = TEXT;
        t.muted = Color::hex(0x3C4849);
        t.border_strong = TEXT;
    }
    t
}
pub fn mark(n: u32) -> Bitmap {
    let bytes: &[u8] = match n {
        16 => include_bytes!(concat!(env!("OUT_DIR"), "/16.rgba")),
        20 => include_bytes!(concat!(env!("OUT_DIR"), "/20.rgba")),
        24 => include_bytes!(concat!(env!("OUT_DIR"), "/24.rgba")),
        32 => include_bytes!(concat!(env!("OUT_DIR"), "/32.rgba")),
        48 => include_bytes!(concat!(env!("OUT_DIR"), "/48.rgba")),
        64 => include_bytes!(concat!(env!("OUT_DIR"), "/64.rgba")),
        80 => include_bytes!(concat!(env!("OUT_DIR"), "/80.rgba")),
        _ => unreachable!("compiled icon size"),
    };
    Bitmap::from_rgba(n, n, bytes.to_vec()).unwrap()
}
pub fn small(ui: &mut Ui<'_>, s: impl std::fmt::Display) {
    ui.text(s).text_size(12).text_color(DIM);
}
pub fn title(ui: &mut Ui<'_>, s: impl std::fmt::Display) {
    ui.text(s).font_semibold().text_size(17);
}
pub fn label(ui: &mut Ui<'_>, s: impl std::fmt::Display) {
    ui.text(s).font_semibold().text_size(12).text_color(DIM);
}
pub fn stat(ui: &mut Ui<'_>, name: &str, val: impl std::fmt::Display) {
    ui.column().gap(4).children(|ui| {
        small(ui, name);
        ui.text(val).font_semibold().text_size(16);
    });
}
pub fn row(ui: &mut Ui<'_>, name: &str, val: impl std::fmt::Display) {
    ui.row()
        .w_fill()
        .items_center()
        .justify_between()
        .gap(6)
        .children(|ui| {
            ui.text(name).text_color(DIM);
            ui.text(val).font_medium();
        });
}
pub fn divider(ui: &mut Ui<'_>) {
    ui.row().w_fill().h(1).bg(EDGE).children(|_| {});
}
pub fn panel(ui: &mut Ui<'_>, f: impl FnOnce(&mut Ui<'_>)) {
    ui.column()
        .w_fill()
        .bg(SURFACE)
        .border(1, EDGE)
        .rounded(12)
        .p(20)
        .gap(14)
        .children(|ui| f(ui));
}
pub fn disc(p: &mut Painter<'_>, (x, y): (f32, f32), r: f32, c: Color) {
    p.rounded(Rect::new(x - r, y - r, 2. * r, 2. * r), r, c)
}
pub fn dot(ui: &mut Ui<'_>, c: Color) {
    ui.canvas(10, 10)
        .pointer_events_none()
        .paint(|p| disc(p, (5., 5.), 4., c));
}
pub fn controller(ui: &mut Ui<'_>) {
    ui.canvas(Sizing::FILL, 192)
        .aria_label("Controller illustration")
        .paint(|p| {
            let (w, h) = p.size();
            if w < 25. || h < 25. {
                return;
            }
            let s = (w / 330.).min(h / 175.);
            let (cx, cy) = (w / 2., h / 2.);
            for i in 0..(w / 17.) as i32 {
                for j in 0..11 {
                    disc(
                        p,
                        (i as f32 * 17. + 7., j as f32 * 17. + 10.),
                        0.8,
                        Color::hex(0x354740),
                    );
                }
            }
            for r in [86., 119., 152.] {
                p.circle((cx, cy), r * s, 1., Color::hex(0x274136));
            }
            let pt = |x: f32, y: f32| (cx + x * s, cy + y * s);
            let ink = Color::hex(0x101417);
            let plastic = Color::hex(0x262C30);
            let shell = Color::hex(0xD5DFDF);
            let edge = Color::hex(0x859394);
            for side in [-1., 1.] {
                let x = |a: f32| cx + side * a * s;
                let y = |a: f32| cy + a * s;
                p.rounded(
                    Rect::new(x(82.) - 21. * s, y(-73.), 42. * s, 21. * s),
                    9. * s,
                    ink,
                );
                p.line((x(68.), y(-72.)), (x(94.), y(-70.)), 2., edge);
            }
            for (dy, color) in [(5., ink), (2., edge), (0., shell)] {
                let x = |v: f32| cx + v * s;
                let y = |v: f32| cy + (v + dy) * s;
                let mut path = Path::new();
                path.move_to(x(-80.), y(-65.))
                    .cubic_to(x(-114.), y(-63.), x(-122.), y(-34.), x(-133.), y(37.))
                    .cubic_to(x(-141.), y(96.), x(-111.), y(94.), x(-85.), y(49.))
                    .line_to(x(-63.), y(20.))
                    .line_to(x(63.), y(20.))
                    .line_to(x(85.), y(49.))
                    .cubic_to(x(111.), y(94.), x(141.), y(96.), x(133.), y(37.))
                    .cubic_to(x(122.), y(-34.), x(114.), y(-63.), x(80.), y(-65.))
                    .quad_to(x(0.), y(-61.), x(-80.), y(-65.))
                    .close();
                p.fill_path(&path, FillRule::NonZero, color);
            }
            for side in [-1., 1.] {
                let x = |a: f32| cx + side * a * s;
                let y = |a: f32| cy + a * s;
                let mut path = Path::new();
                path.move_to(cx, y(-62.))
                    .line_to(x(62.), y(-63.))
                    .line_to(x(51.), y(-13.))
                    .cubic_to(x(50.), y(8.), x(91.), y(-1.), x(103.), y(67.))
                    .quad_to(x(71.), y(23.), x(59.), y(31.))
                    .quad_to(x(44.), y(46.), x(25.), y(35.))
                    .line_to(cx, y(35.))
                    .close();
                p.fill_path(&path, FillRule::NonZero, plastic);
                p.line((x(60.), y(-59.)), (x(49.), y(-14.)), 2. * s, GREEN);
                let center = (x(39.), y(13.));
                for (r, c) in [
                    (23., ink),
                    (18., Color::hex(0x55605F)),
                    (16., Color::hex(0x15191E)),
                    (13., Color::hex(0x343C3F)),
                ] {
                    disc(p, center, r * s, c)
                }
                p.circle(center, 20. * s, 1.4 * s, GREEN);
                p.rounded(
                    Rect::new(x(67.) - 2. * s, y(-50.), 4. * s, 12. * s),
                    2. * s,
                    edge,
                );
            }
            let mut touch = Path::new();
            touch
                .move_to(cx - 54. * s, cy - 60. * s)
                .line_to(cx + 54. * s, cy - 60. * s)
                .line_to(cx + 46. * s, cy - 18. * s)
                .quad_to(cx + 45. * s, cy - 12. * s, cx + 37. * s, cy - 12. * s)
                .line_to(cx - 37. * s, cy - 12. * s)
                .quad_to(cx - 45. * s, cy - 12. * s, cx - 46. * s, cy - 18. * s)
                .close();
            p.fill_path(&touch, FillRule::NonZero, Color::hex(0xB6C4C6));
            p.stroke_path(&touch, StrokeStyle::new(1.), edge);
            for i in -3..=3 {
                for j in 0..2 {
                    disc(p, pt(i as f32 * 3.5, -6. + j as f32 * 3.5), s, ink);
                }
            }
            for i in 0..4 {
                let (dx, dy) = [(0., -16.), (16., 0.), (0., 16.), (-16., 0.)][i];
                let (a, b) = pt(89. + dx, -22. + dy);
                disc(p, (a, b), 10. * s, edge);
                disc(p, (a, b - 1.), 9. * s, Color::hex(0xEDF4F3));
                let z = 4. * s;
                match i {
                    0 => {
                        for (u, v) in [
                            ((a - z, b + z), (a, b - z)),
                            ((a, b - z), (a + z, b + z)),
                            ((a - z, b + z), (a + z, b + z)),
                        ] {
                            p.line(u, v, 1.2, edge)
                        }
                    }
                    1 => p.circle((a, b), z, 1.3, edge),
                    2 => {
                        p.line((a - z, b - z), (a + z, b + z), 1.3, edge);
                        p.line((a + z, b - z), (a - z, b + z), 1.3, edge)
                    }
                    _ => {
                        p.rect(Rect::new(a - z, b - z, z * 2., z * 2.), edge);
                        p.rect(
                            Rect::new(a - z + 1., b - z + 1., z * 2. - 2., z * 2. - 2.),
                            shell,
                        )
                    }
                }
                let (a, b) = pt(-89. + dx * 0.92, -22. + dy * 0.92);
                p.rounded(
                    Rect::new(a - 7. * s, b - 7. * s, 14. * s, 14. * s),
                    3. * s,
                    edge,
                );
                p.rounded(
                    Rect::new(a - 6. * s, b - 7. * s, 12. * s, 12. * s),
                    3. * s,
                    TEXT,
                );
            }
            p.rounded(
                Rect::new(cx - 6. * s, cy + 18. * s, 12. * s, 3. * s),
                1.5,
                GREEN,
            );
        });
}

pub fn controllers() -> [(polygon_probe::hid::Model, Bitmap, Bitmap); 3] {
    use polygon_probe::hid::Model;
    macro_rules! art {
        ($model:ident,$file:literal) => {
            (
                Model::$model,
                Bitmap::from_rgba(
                    320,
                    180,
                    include_bytes!(concat!(env!("OUT_DIR"), "/", $file, "-320.rgba")).to_vec(),
                )
                .unwrap(),
                Bitmap::from_rgba(
                    32,
                    32,
                    include_bytes!(concat!(env!("OUT_DIR"), "/", $file, "-32.rgba")).to_vec(),
                )
                .unwrap(),
            )
        };
    }
    [
        art!(DualSense, "dualsense"),
        art!(DualShock4, "dualshock"),
        art!(DualSenseEdge, "dualsense-edge"),
    ]
}
