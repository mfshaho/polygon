use std::io::{self, Error};
pub struct Sample {
    pub tick: i64,
    pub axis: [u8; 4],
    pub seq: Option<u8>,
}
fn quantile(sorted: &[f64], percent: usize) -> f64 {
    sorted[(percent * sorted.len()).div_ceil(100) - 1]
}
fn intervals(s: &[Sample], hz: i64) -> io::Result<Vec<f64>> {
    if hz <= 0 || s.len() < 2 {
        return Err(Error::other("insufficient timing data"));
    }
    let mut dt = Vec::with_capacity(s.len() - 1);
    for w in s.windows(2) {
        let ticks = w[1]
            .tick
            .checked_sub(w[0].tick)
            .ok_or(Error::other("QPC overflow"))?;
        if ticks <= 0 {
            return Err(Error::other("non-positive QPC interval"));
        }
        dt.push(1000. * ticks as f64 / hz as f64);
    }
    dt.sort_unstable_by(f64::total_cmp);
    Ok(dt)
}

#[derive(Debug, Clone)]
pub struct Stats {
    pub count: usize,
    pub mean: f64,
    pub sd: f64,
    pub p50: f64,
    pub p95: f64,
    pub p99: f64,
    pub max: f64,
    pub jitter: f64,
    pub late: usize,
    pub short: usize,
    pub has_counter: bool,
    pub repeats: usize,
    pub jumps: usize,
}
impl Stats {
    pub fn measure(s: &[Sample], hz: i64) -> io::Result<Self> {
        let mut dt = intervals(s, hz)?;
        let n = dt.len() as f64;
        let mean = dt.iter().sum::<f64>() / n;
        let sd = (dt.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / n).sqrt();
        let p50 = quantile(&dt, 50);
        let p95 = quantile(&dt, 95);
        let p99 = quantile(&dt, 99);
        let max = quantile(&dt, 100);
        let (mut late, mut short) = (0, 0);
        for v in &mut dt {
            late += usize::from(*v > 1.5 * p50);
            short += usize::from(*v < 0.5 * p50);
            *v = (*v - p50).abs();
        }
        dt.sort_unstable_by(f64::total_cmp);
        let (mut repeats, mut jumps) = (0, 0);
        for pair in s.windows(2) {
            let (Some(a), Some(b)) = (pair[0].seq, pair[1].seq) else {
                continue;
            };
            match b.wrapping_sub(a) {
                0 => repeats += 1,
                1 => {}
                _ => jumps += 1,
            }
        }
        Ok(Self {
            count: s.len(),
            has_counter: s.iter().all(|x| x.seq.is_some()),
            mean,
            sd,
            p50,
            p95,
            p99,
            max,
            jitter: quantile(&dt, 95),
            late,
            short,
            repeats,
            jumps,
        })
    }
    pub fn rate(&self) -> f64 {
        1000. / self.mean
    }
    fn display(&self) {
        println!(
            "HID delivery: {} reports, {:.3} Hz",
            self.count,
            self.rate()
        );
        println!(
            "Interval (ms): mean {:.6} SD {:.5} median {:.5} p95 {:.5} p99 {:.5} max {:.5}",
            self.mean, self.sd, self.p50, self.p95, self.p99, self.max
        );
        println!(
            "Jitter p95 {:.5} ms | late {} | short {} | counter {}",
            self.jitter,
            self.late,
            self.short,
            if self.has_counter {
                format!("repeats {} | jumps {}", self.repeats, self.jumps)
            } else {
                "unavailable".into()
            }
        );
    }
}
pub fn verify(s: &[Sample], hz: i64, e: crate::usb::Evidence) -> io::Result<()> {
    let m = Stats::measure(s, hz)?;
    let us = e
        .speed
        .period(e.pipe)
        .ok_or(Error::other("unsupported pipe interval"))?;
    let nominal = 1e6 / us as f64;
    m.display();
    println!(
        "Open pipe unchanged at both checks. Delivery versus nominal: {:+.6} Hz",
        m.rate() - nominal
    );
    println!("Bus transactions: unmeasured | sensor freshness: unknown | lost samples: unknown");
    if m.repeats + m.jumps != 0 || m.late * 100 > m.count - 1 {
        println!(
            "Irregular timing or counter discontinuity. Repeat on a direct motherboard port when convenient. No automatic changes."
        );
    }
    Ok(())
}

pub fn summarize(s: &[Sample], hz: i64) -> io::Result<()> {
    Stats::measure(s, hz)?.display();
    crate::axis_summary::print(s, hz);
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn burst_and_gap() {
        let s = [0, 10, 20, 21, 40].map(|tick| Sample {
            tick,
            axis: [0; 4],
            seq: Some(0),
        });
        let v = intervals(&s, 10000).unwrap();
        assert_eq!(v, [0.1, 1., 1., 1.9]);
        assert_eq!(quantile(&v, 95), 1.9);
        assert!(intervals(&s[..1], 10000).is_err());
    }
    #[test]
    fn wraps_gaps_and_unchanged_axes() {
        let mut s = [254u8, 255, 0, 1, 2].map(|seq| Sample {
            tick: 0,
            axis: [128; 4],
            seq: Some(seq),
        });
        for (i, a) in s.iter_mut().enumerate() {
            a.tick = i as i64 * 4;
        }
        let m = Stats::measure(&s, 1000).unwrap();
        assert_eq!(
            (m.rate(), m.sd, m.jitter, m.jumps, m.repeats),
            (250., 0., 0., 0, 0)
        );
        s[3].seq = Some(0);
        s[3].tick = 15;
        let m = Stats::measure(&s, 1000).unwrap();
        assert_eq!((m.late, m.short, m.jumps, m.repeats), (1, 1, 1, 1));
        assert_eq!(m.jitter, 3.);
        assert_eq!(m.sd, 4.5f64.sqrt());
        s[3].tick = 16;
        assert!(Stats::measure(&s, 1000).is_err());
        assert!(Stats::measure(&s, 0).is_err());
    }
}
