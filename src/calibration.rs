use crate::stick::{Center, SECTORS, sector};
#[derive(Default)]
pub struct Rest {
    count: u32,
    mean: [f64; 4],
    m2: [f64; 4],
    span: [u8; 4],
    max: [u8; 4],
}
#[derive(Debug, Clone, Copy)]
pub struct RestResult {
    pub centers: [Center; 2],
    pub sigma: [f64; 4],
    pub suggested: [f32; 2],
}
impl Rest {
    pub fn push(&mut self, raw: [u8; 4]) {
        if self.count == 0 {
            self.span = raw
        }
        self.count += 1;
        for (i, v) in raw.into_iter().enumerate() {
            self.span[i] = self.span[i].min(v);
            self.max[i] = self.max[i].max(v);
            let d = f64::from(v) - self.mean[i];
            self.mean[i] += d / self.count as f64;
            self.m2[i] += d * (f64::from(v) - self.mean[i]);
        }
    }
    pub fn finish(&self, seconds: f64) -> Result<RestResult, &'static str> {
        if !seconds.is_finite() || seconds < 2. || self.count < 100 {
            return Err("need two seconds and 100 reports");
        }
        if (0..4).any(|i| self.max[i] - self.span[i] > 24 || (self.mean[i] - 127.5).abs() > 32.) {
            return Err("unstable or displaced sticks; release and retry");
        }
        let sigma = self.m2.map(|v| (v / self.count as f64).sqrt());
        let [x, y, u, v] = self.mean.map(|x| x as f32);
        let suggested = [0, 2].map(|i| (3. * sigma[i].max(sigma[i + 1]) / 127.5) as f32);
        Ok(RestResult {
            centers: [Center { x, y }, Center { x: u, y: v }],
            sigma,
            suggested,
        })
    }
}

pub struct Ring {
    centers: [Center; 2],
    peaks: [[f32; SECTORS]; 2],
}
#[derive(Debug)]
pub struct RingResult {
    pub error_percent: [f32; 2],
    pub gains: [[f32; SECTORS]; 2],
}
impl Ring {
    pub fn new(centers: [Center; 2]) -> Self {
        Self {
            centers,
            peaks: [[0.; SECTORS]; 2],
        }
    }
    pub fn push(&mut self, raw: [u8; 4]) {
        for (i, c) in self.centers.iter().enumerate() {
            let x = (raw[i * 2] as f32 - c.x) / 127.5;
            let y = (raw[i * 2 + 1] as f32 - c.y) / 127.5;
            let k = sector(x, y).round() as usize % SECTORS;
            self.peaks[i][k] = self.peaks[i][k].max(x.hypot(y));
        }
    }
    pub fn coverage(&self) -> [usize; 2] {
        self.peaks.map(|p| p.iter().filter(|x| **x >= 0.5).count())
    }
    pub fn finish(&self, seconds: f64) -> Result<RingResult, &'static str> {
        if !seconds.is_finite()
            || seconds < 5.
            || self.peaks.iter().flatten().any(|r| !(0.5..=2.).contains(r))
        {
            return Err("need five seconds and full outer rotation for both sticks");
        }
        Ok(RingResult {
            error_percent: self
                .peaks
                .map(|p| 100. * p.iter().map(|r| (r - 1.).abs()).sum::<f32>() / SECTORS as f32),
            gains: self.peaks.map(|p| p.map(f32::recip)),
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stable_and_unstable() {
        let mut a = Rest::default();
        for _ in 0..49 {
            a.push([127; 4]);
            a.push([129; 4])
        }
        assert!(a.finish(2.).is_err());
        a.push([127; 4]);
        a.push([129; 4]);
        assert!(a.finish(1.9).is_err());
        let r = a.finish(2.).unwrap();
        assert_eq!(r.centers[0].x, 128.);
        assert!((r.sigma[0] - 1.).abs() < 1e-10);
        assert!((r.suggested[0] - 3. / 127.5).abs() < 1e-6);
        a.push([255; 4]);
        assert!(a.finish(2.).is_err());
    }
    #[test]
    fn rotation() {
        let c = Center { x: 128., y: 128. };
        let mut r = Ring::new([c; 2]);
        assert!(r.finish(5.).is_err());
        for i in 0..SECTORS {
            let a = i as f32 * std::f32::consts::TAU / SECTORS as f32;
            let x = (128. + 110. * a.cos()).round() as u8;
            let y = (128. + 110. * a.sin()).round() as u8;
            r.push([x, y, x, y]);
        }
        assert!(r.finish(4.9).is_err());
        let cal = r.finish(5.).unwrap();
        assert!((cal.error_percent[0] - 100. * (1. - 110. / 127.5)).abs() < 0.5);
        let s = crate::stick::Settings {
            center_offset: c,
            gains: Some(cal.gains[0]),
            ..Default::default()
        }
        .compile()
        .unwrap();
        assert_eq!(s.apply([238, 128]), [1., 0.]);
        for y in [127, 129] {
            assert!((s.apply([238, y])[0] - 1.).abs() < 0.001);
        }
    }
}
