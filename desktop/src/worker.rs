use cpui::Waker;
use polygon_probe::device::qualification::{DUALSENSE, Snapshot, Status};
use polygon_probe::{
    calibration::{Rest, RestResult, Ring, RingResult},
    device,
    stick::Center,
    stream,
    timing::{Sample, Stats},
    usb::Evidence,
};
use std::{
    io::{self, Error},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver},
    },
    thread::JoinHandle,
    time::Instant,
};
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Work {
    Activate(
        (
            polygon_probe::hid::Model,
            polygon_probe::profile::Actions,
            bool,
        ),
    ),
    Measure(u32),
    Scan,
    Live,
    Center,
    Ring([Center; 2]),
}
pub struct Report {
    pub connected: Vec<device::Choice>,
    pub topology: Status,
    pub choice: device::Choice,
    pub stats: Stats,
    pub pipe: Option<Evidence>,
    pub filter: String,
    pub service: String,
    pub rows: Vec<String>,
    pub trace: Vec<f32>,
    pub raw: [u8; 4],
    pub time: Instant,
    pub warning: String,
}
pub enum Outcome {
    Choices(Vec<device::Choice>),
    Rejected(&'static str),
    Report(Box<Report>),
    Center(RestResult),
    Ring(Box<RingResult>),
    Stopped,
}
#[derive(Clone, Copy)]
pub struct Plot {
    pub raw: [u8; 4],
    pub progress: f32,
    pub coverage: [usize; 2],
}
pub struct Job {
    pub work: Work,
    pub rx: Receiver<Plot>,
    pub done: Receiver<io::Result<Outcome>>,
    pub stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}
impl Job {
    pub fn start(choice: Option<device::Choice>, work: Work, fps: u32, wake: Waker) -> Self {
        let (tx, rx) = mpsc::sync_channel(1);
        let (finish, done) = mpsc::sync_channel(1);
        let stop = Arc::new(AtomicBool::new(false));
        let cancel = stop.clone();
        let thread = std::thread::spawn(move || {
            let result = run(choice.as_ref(), work, fps, &cancel, |p| {
                if tx.try_send(p).is_ok() {
                    wake.wake()
                }
            });
            if finish.try_send(result).is_ok() {
                wake.wake()
            }
        });
        Self {
            work,
            rx,
            done,
            stop,
            thread: Some(thread),
        }
    }
    pub fn cancel(&self) {
        self.stop.store(true, Ordering::Release)
    }
}
impl Drop for Job {
    fn drop(&mut self) {
        self.cancel();
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}
pub fn run(
    choice: Option<&device::Choice>,
    work: Work,
    fps: u32,
    stop: &AtomicBool,
    plot: impl FnMut(Plot),
) -> io::Result<Outcome> {
    run_checked(choice, work, fps, stop, plot).map_err(|e| match e.raw_os_error() {
        Some(5) => Error::other(
            "Windows denied USB inspection (5). Check device permissions and reconnect.",
        ),
        Some(code) => Error::other(format!(
            "USB check failed ({code}). Reconnect your controller and retry."
        )),
        None => e,
    })
}
fn run_checked(
    choice: Option<&device::Choice>,
    work: Work,
    fps: u32,
    stop: &AtomicBool,
    mut plot: impl FnMut(Plot),
) -> io::Result<Outcome> {
    if let Work::Activate((model, actions, resume)) = work {
        if resume {
            for _ in 0..45 {
                if stop.load(Ordering::Acquire) {
                    return Ok(Outcome::Stopped);
                }
                if super::setup::output_ready(actions.mode, actions.hide)
                    && device::controllers().is_ok_and(|v| {
                        v.iter()
                            .any(|c| c.model == model && polygon_probe::output::supported_source(c))
                    })
                {
                    return super::automation::measure(choice, model, actions.hz, stop);
                }
                for _ in 0..10 {
                    if stop.load(Ordering::Acquire) {
                        return Ok(Outcome::Stopped);
                    }
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }
            }
            return Err(Error::other(
                "Startup timed out. Check the controller and Setup, then reapply your profile.",
            ));
        }
        return super::automation::measure(choice, model, actions.hz, stop);
    }
    let physical = || -> io::Result<Vec<device::Choice>> {
        Ok(device::controllers()?
            .into_iter()
            .filter(polygon_probe::output::supported_source)
            .collect())
    };
    let pad = if work == Work::Scan {
        return Ok(Outcome::Choices(physical()?));
    } else if let Some(c) = choice {
        super::access::open(c)?
    } else if matches!(work, Work::Measure(_)) {
        let choices = physical()?;
        if let [one] = choices.as_slice() {
            super::access::open(one)?
        } else {
            return Ok(Outcome::Choices(choices));
        }
    } else {
        return Err(Error::other(
            "Select a controller on the USB polling page first",
        ));
    };
    let before = if matches!(work, Work::Measure(_)) && pad.choice.target == DUALSENSE {
        Snapshot::read(&pad).ok()
    } else {
        None
    };
    let mut samples = Vec::new();
    let mut rest = Rest::default();
    let mut ring = None;
    let seconds = match work {
        Work::Scan | Work::Activate(_) => unreachable!(),
        Work::Measure(n) => {
            samples.reserve_exact((n as usize + 1) * 8100);
            n
        }
        Work::Center => 2,
        Work::Ring(c) => {
            ring = Some(Ring::new(c));
            5
        }
        Work::Live => 0,
    };
    let mut first = None;
    let mut last = 0;
    let mut freq = 0;
    let mut prev = None;
    let mut elapsed = 0.;
    let mut overflow = false;
    stream::observe(&pad, |s: Sample, hz| {
        if stop.load(Ordering::Acquire) {
            return false;
        }
        freq = hz;
        elapsed = (s.tick - *first.get_or_insert(s.tick)) as f64 / hz as f64;
        if matches!(work, Work::Measure(_)) {
            if samples.len() == samples.capacity() {
                overflow = true;
                return false;
            }
            samples.push(s);
        } else {
            if work == Work::Center {
                rest.push(s.axis)
            }
            if let Some(r) = &mut ring {
                r.push(s.axis)
            }
            if s.tick - last >= hz / i64::from(fps.max(1)) && (prev != Some(s.axis) || seconds != 0)
            {
                last = s.tick;
                prev = Some(s.axis);
                plot(Plot {
                    raw: s.axis,
                    progress: elapsed as f32 / seconds.max(1) as f32,
                    coverage: ring.as_ref().map_or([0, 0], Ring::coverage),
                });
            }
        }
        seconds == 0 || elapsed < seconds as f64
    })?;
    if stop.load(Ordering::Acquire) {
        return Ok(Outcome::Stopped);
    }
    if overflow {
        return Err(Error::other("Report limit exceeded"));
    }
    match work {
        Work::Scan | Work::Activate(_) => unreachable!(),
        Work::Center => Ok(rest
            .finish(elapsed)
            .map_or_else(Outcome::Rejected, Outcome::Center)),
        Work::Ring(_) => Ok(ring
            .unwrap()
            .finish(elapsed)
            .map_or_else(Outcome::Rejected, |r| Outcome::Ring(Box::new(r)))),
        Work::Live => Ok(Outcome::Stopped),
        Work::Measure(_) => {
            let topology = if let Some(first) = before {
                let state = first.compare(&Snapshot::read(&pad)?);
                if state == Status::Changed {
                    return Err(Error::other(state.description()));
                }
                state
            } else {
                Status::Unknown
            };
            let pipe = pad.evidence.map(|_| pad.confirm()).transpose()?;
            let stats = Stats::measure(&samples, freq)?;
            let warning = if pipe.is_none() {
                "Endpoint unavailable"
            } else if stats.repeats + stats.jumps > 0 || stats.late * 100 > stats.count - 1 {
                "Irregular reports detected"
            } else if pipe.is_some_and(|p| {
                p.speed
                    .period(p.pipe)
                    .is_some_and(|us| (stats.rate() * us as f64 / 1e6 - 1.).abs() > 0.05)
            }) {
                "Delivery differs from the open interval. Physical bus timing is unknown."
            } else if pipe.is_some_and(|p| p.advertised != p.pipe) {
                "Advertised and open intervals differ"
            } else {
                ""
            }
            .to_string();
            let trace = samples[samples.len().saturating_sub(129)..]
                .windows(2)
                .map(|w| ((w[1].tick - w[0].tick) as f64 * 1000. / freq as f64) as f32)
                .collect();
            Ok(Outcome::Report(Box::new(Report {
                connected: physical().unwrap_or_default(),
                topology,
                choice: pad.choice,
                stats,
                pipe,
                filter: pad.lower_filters,
                service: pad.service,
                raw: samples.last().unwrap().axis,
                trace,
                time: Instant::now(),
                rows: device::inventory_rows().unwrap_or_default(),
                warning,
            })))
        }
    }
}
