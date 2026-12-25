use serde::{Deserialize, Serialize};
use std::f32::consts::TAU;
pub type Point = [f32; 2];
pub const SECTORS: usize = 32;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Center {
    pub x: f32,
    pub y: f32,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Curve {
    Linear,
    Power,
    Custom,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    pub center_offset: Center,
    pub inner_deadzone: f32,
    pub outer_deadzone: f32,
    pub axial_deadzone: f32,
    pub anti_deadzone: f32,
    pub curve_type: Curve,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub curve_gamma: Option<f32>,
    #[serde(default)]
    pub curve_points: Vec<Point>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gains: Option<[f32; SECTORS]>,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            center_offset: Center { x: 127.5, y: 127.5 },
            inner_deadzone: 0.,
            outer_deadzone: 1.,
            axial_deadzone: 0.,
            anti_deadzone: 0.,
            curve_type: Curve::Linear,
            curve_gamma: None,
            curve_points: vec![[0., 0.], [1., 1.]],
            gains: None,
        }
    }
}

#[derive(Clone, Copy)]
pub struct Stick {
    center: Center,
    inner: f32,
    outer: f32,
    axial: f32,
    floor: f32,
    gains: Option<[f32; SECTORS]>,
    bypass: bool,
    curve: Curve,
    root: bool,
    knots: [f32; 5],
    segments: usize,
    lut: [f32; 1024],
}

impl Settings {
    pub fn compile(&self) -> Result<Stick, &'static str> {
        let c = self.center_offset;
        if ![c.x, c.y].into_iter().all(|x| (0.0..=255.).contains(&x))
            || !(0.0..=0.5).contains(&self.inner_deadzone)
            || !(0.5..=1.).contains(&self.outer_deadzone)
            || self.outer_deadzone <= self.inner_deadzone
            || !(0.0..=0.5).contains(&self.axial_deadzone)
            || !(0.0..=1.).contains(&self.anti_deadzone)
            || self
                .gains
                .is_some_and(|g| g.iter().any(|x| !(0.5..=2.).contains(x)))
        {
            return Err("invalid center, deadzone or ring gain");
        }
        let gamma = self.curve_gamma.unwrap_or(1.);
        if !(0.5..=4.).contains(&gamma)
            || (self.curve_type == Curve::Power && self.curve_gamma.is_none())
        {
            return Err("expected power gamma 0.5 to 4");
        }
        let p = &self.curve_points;
        if (self.curve_type == Curve::Custom && p.len() < 3)
            || (!p.is_empty()
                && (p.len() > 5
                    || p.first() != Some(&[0., 0.])
                    || p.last() != Some(&[1., 1.])
                    || p.windows(2)
                        .any(|w| !(w[1][0] - w[0][0] >= 0.001 && w[1][1] >= w[0][1]))))
        {
            return Err("expected monotone curve with fixed endpoints");
        }
        let mut s = Stick {
            center: c,
            inner: self.inner_deadzone,
            outer: self.outer_deadzone,
            axial: self.axial_deadzone,
            floor: self.anti_deadzone,
            gains: self.gains,
            curve: self.curve_type,
            root: gamma < 1.,
            segments: 1,
            knots: [0., 1., 1., 1., 1.],
            lut: [0.; 1024],
            bypass: self.inner_deadzone == 0.
                && self.outer_deadzone == 1.
                && self.anti_deadzone == 0.
                && self.axial_deadzone == 0.
                && self.gains.is_none()
                && self.curve_type == Curve::Linear,
        };
        match self.curve_type {
            Curve::Linear => (),
            Curve::Power => {
                let exp = if s.root { 2. * gamma } else { gamma };
                for (i, x) in s.lut.iter_mut().enumerate() {
                    *x = (i as f32 / 1023.).powf(exp)
                }
            }
            Curve::Custom => {
                s.segments = p.len() - 1;
                for (i, point) in p.iter().enumerate() {
                    s.knots[i] = point[0]
                }
                for (i, pair) in p.windows(2).enumerate() {
                    let (a, b) = (i * 1023 / s.segments, (i + 1) * 1023 / s.segments);
                    for (j, slot) in s.lut[a..=b].iter_mut().enumerate() {
                        *slot =
                            pair[0][1] + (pair[1][1] - pair[0][1]) * (j as f32 / (b - a) as f32);
                    }
                }
            }
        }
        Ok(s)
    }
}

impl Stick {
    pub fn response(&self, x: f32) -> f32 {
        self.shape(x.clamp(0., 1.))
    }
    fn shape(&self, x: f32) -> f32 {
        let pos = match self.curve {
            Curve::Linear => return x,
            Curve::Power => {
                if self.root {
                    x.sqrt() * 1023.
                } else {
                    x * 1023.
                }
            }
            Curve::Custom => {
                let mut i = 0;
                while i + 1 < self.segments && x > self.knots[i + 1] {
                    i += 1
                }
                let t = (x - self.knots[i]) / (self.knots[i + 1] - self.knots[i]);
                let a = i * 1023 / self.segments;
                a as f32 + t * (((i + 1) * 1023 / self.segments - a) as f32)
            }
        };
        let k = (pos as usize).min(1022);
        self.lut[k] + (pos - k as f32) * (self.lut[k + 1] - self.lut[k])
    }
    fn normalized(&self, raw: [u8; 2]) -> Point {
        let mut x = (f32::from(raw[0]) - self.center.x) / 127.5;
        let mut y = (f32::from(raw[1]) - self.center.y) / 127.5;
        if x.abs() < self.axial {
            x = 0.
        }
        if y.abs() < self.axial {
            y = 0.
        }
        [x, y]
    }
    fn scaled(&self, x: f32, y: f32, r: f32) -> f32 {
        let mut radius = r;
        if let Some(g) = &self.gains {
            let t = sector(x, y);
            let i = t as usize;
            radius *= g[i] + (g[(i + 1) % SECTORS] - g[i]) * (t - i as f32);
        }
        if radius <= self.inner {
            return 0.;
        }
        ((radius - self.inner) / (self.outer - self.inner)).min(1.)
    }
    /// Horizontal coordinate of the live marker in the response editor.
    pub fn curve_input(&self, raw: [u8; 2]) -> f32 {
        let [x, y] = self.normalized(raw);
        self.scaled(x, y, (x * x + y * y).sqrt())
    }
    pub fn apply(&self, raw: [u8; 2]) -> Point {
        let [x, y] = self.normalized(raw);
        let squared = x * x + y * y;
        if self.bypass && squared <= 1. {
            return [x, y];
        }
        let r = squared.sqrt();
        let scaled = self.scaled(x, y, r);
        if scaled == 0. {
            return [0.; 2];
        }
        let magnitude = self.floor + (1. - self.floor) * self.shape(scaled);
        [
            (x / r * magnitude).clamp(-1., 1.),
            (y / r * magnitude).clamp(-1., 1.),
        ]
    }
}
pub(crate) fn sector(x: f32, y: f32) -> f32 {
    (y.atan2(x).rem_euclid(TAU) * (SECTORS as f32 / TAU)) % SECTORS as f32
}

#[derive(Clone, Copy)]
pub struct Pair(pub Stick, pub Stick);
impl Pair {
    pub fn apply(&self, [x, y, u, v]: [u8; 4]) -> [Point; 2] {
        [self.0.apply([x, y]), self.1.apply([u, v])]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dense_accuracy() {
        for g in [0.5, 0.51, 0.7, 0.99, 1., 1.4, 2.5, 4.] {
            let s = Settings {
                curve_type: Curve::Power,
                curve_gamma: Some(g),
                ..Default::default()
            }
            .compile()
            .unwrap();
            for i in 0..=100000 {
                let x = (i as f32 / 100000.).powi(2);
                assert!((s.shape(x) as f64 - (x as f64).powf(g as f64)).abs() < 0.001);
            }
        }
        let p = vec![[0., 0.], [0.13, 0.05], [0.133, 0.78], [0.7, 0.89], [1., 1.]];
        let s = Settings {
            curve_type: Curve::Custom,
            curve_points: p.clone(),
            ..Default::default()
        }
        .compile()
        .unwrap();
        for w in p.windows(2) {
            for i in 0..=2000 {
                let t = i as f32 / 2000.;
                let x = w[0][0] + t * (w[1][0] - w[0][0]);
                assert!((s.shape(x) - (w[0][1] + t * (w[1][1] - w[0][1]))).abs() < 0.001);
            }
        }
    }
    #[test]
    fn exhaustive_vs_double() {
        for cfg in [
            Settings::default(),
            Settings {
                inner_deadzone: 0.1,
                outer_deadzone: 0.8,
                axial_deadzone: 0.04,
                anti_deadzone: 0.2,
                center_offset: Center { x: 119., y: 133. },
                curve_type: Curve::Power,
                curve_gamma: Some(1.4),
                ..Default::default()
            },
        ] {
            let s = cfg.compile().unwrap();
            for x in 0..=255u8 {
                for y in 0..=255u8 {
                    let component = |v: u8, c: f32| {
                        let a = (v as f64 - c as f64) / 127.5;
                        if a.abs() < cfg.axial_deadzone as f64 {
                            0.
                        } else {
                            a
                        }
                    };
                    let u = component(x, cfg.center_offset.x);
                    let v = component(y, cfg.center_offset.y);
                    let r = u.hypot(v);
                    let a = cfg.inner_deadzone as f64;
                    let b = cfg.outer_deadzone as f64;
                    let floor = cfg.anti_deadzone as f64;
                    let factor = if r <= a {
                        0.
                    } else {
                        (floor
                            + (1. - floor)
                                * ((r - a) / (b - a))
                                    .min(1.)
                                    .powf(cfg.curve_gamma.unwrap_or(1.) as f64))
                            / r
                    };
                    let [tx, ty] = s.apply([x, y]);
                    assert!((tx as f64 - u * factor).hypot(ty as f64 - v * factor) < 0.001)
                }
            }
        }
    }
    #[test]
    fn limits() {
        assert!(
            Settings {
                inner_deadzone: 0.5,
                outer_deadzone: 0.5,
                ..Default::default()
            }
            .compile()
            .is_err()
        );
        assert!(
            Settings {
                anti_deadzone: f32::NAN,
                ..Default::default()
            }
            .compile()
            .is_err()
        );
        let s = Settings {
            inner_deadzone: 0.2,
            outer_deadzone: 0.8,
            anti_deadzone: 0.5,
            center_offset: Center { x: 120., y: 120. },
            ..Default::default()
        }
        .compile()
        .unwrap();
        assert_eq!(s.apply([120, 120]), [0., 0.]);
        assert_eq!(s.apply([255, 120]), [1., 0.]);
        assert!(s.apply([146, 120])[0] >= 0.5);
    }
}
