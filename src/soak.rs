//! Bounded streaming qualification. Only interval counts survive the test.
use polygon_probe::{device::Pad, stream, timing::Sample};
use std::io::{self, Error};

#[derive(Default)]
struct Monitor {
    first: Option<i64>,
    last: i64,
    count: u64,
    max: i64,
    previous: Option<u8>,
    discontinuities: u64,
}
impl Monitor {
    fn push(&mut self, s: Sample) -> Option<i64> {
        let first = *self.first.get_or_insert(s.tick);
        if self.count > 0 {
            let delta = s.tick.checked_sub(self.last).filter(|v| *v > 0)?;
            self.max = self.max.max(delta);
            if let (Some(a), Some(b)) = (self.previous, s.seq)
                && b.wrapping_sub(a) != 1
            {
                self.discontinuities += 1;
            }
        }
        self.previous = s.seq;
        self.count += 1;
        self.last = s.tick;
        self.last.checked_sub(first)
    }
}
pub fn run(pad: &Pad, seconds: u32) -> io::Result<()> {
    let mut m = Monitor::default();
    let mut result = None;
    let pair = polygon_probe::profile::Profile::default()
        .compile()
        .map_err(Error::other)?;
    stream::observe(pad, |s, hz| {
        std::hint::black_box(pair.apply(s.axis));
        let Some(ticks) = m.push(s) else { return false };
        if ticks as f64 >= f64::from(seconds) * hz as f64 {
            result = Some((ticks as f64 / hz as f64, hz));
            return false;
        }
        true
    })?;
    let (elapsed, hz) = result.ok_or(Error::other("Timing discontinuity"))?;
    pad.confirm()?;
    let counter = if m.previous.is_some() {
        m.discontinuities.to_string()
    } else {
        "unavailable".into()
    };
    println!(
        "Continuous capture {:.3} s | {} reports | {:.3} Hz | max interval {:.3} ms | counter discontinuities {counter}",
        elapsed,
        m.count,
        (m.count - 1) as f64 / elapsed,
        m.max as f64 * 1000. / hz as f64
    );
    Ok(())
}
#[test]
fn wraps_and_rejects_stale_time() {
    let mut m = Monitor::default();
    for (tick, seq) in [(2, 255), (5, 0), (6, 2)] {
        assert_eq!(
            m.push(Sample {
                tick,
                axis: [0; 4],
                seq: Some(seq)
            }),
            Some(tick - 2)
        );
    }
    assert_eq!((m.max, m.count, m.discontinuities), (3, 3, 1));
    assert!(
        m.push(Sample {
            tick: 5,
            axis: [0; 4],
            seq: None
        })
        .is_none()
    );
}
