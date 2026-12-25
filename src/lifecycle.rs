//! In-memory safety model only. No Win32 bindings, filesystem or live inputs.
//! A fixture id is an opaque stand-in for a verified physical instance.
use polygon_probe::usb::{Evidence, RateCheck, Speed, Target as UsbTarget};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Target {
    vid: u16,
    pid: u16,
    port: u32,
    instance: u64,
    interface: u8,
    endpoint: u8,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
enum Action {
    Query,
    StageDualSense1000,
    Restore,
}
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    version: u8,
    operation: u64,
    expected_revision: u64,
    target: Target,
    action: Action,
}
impl Request {
    // Version 1 frame: little-endian u16 JSON byte length, followed by one
    // exact message. No paths, raw registry values or caller-supplied filter names.
    fn parse(frame: &[u8]) -> Result<Self, Fault> {
        let [lo, hi, payload @ ..] = frame else {
            return Err(Fault::Protocol);
        };
        if payload.len() > 512 || u16::from_le_bytes([*lo, *hi]) as usize != payload.len() {
            return Err(Fault::Protocol);
        }
        let r: Self = serde_json::from_slice(payload).map_err(|_| Fault::Protocol)?;
        if r.version != 1 || r.operation == 0 {
            return Err(Fault::Protocol);
        }
        Ok(r)
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
enum Stage {
    Idle,
    Snapshot,
    Package,
    Attached,
    Restarted,
    Verified,
    RestorePending,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Fault {
    Protocol,
    Stale,
    Denied,
    Conflict,
    Missing,
    WrongTarget,
    Untrusted,
    Interrupted,
    Unhealthy,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct State {
    filters: Option<Vec<String>>,
    package_present: bool,
    interval_us: u32,
}
#[derive(Clone, Serialize, Deserialize)]
struct Journal {
    target: Target,
    original: State,
    expected: State,
    stage: Stage,
}
struct Lab {
    observation: Option<(Target, Evidence, f64)>,
    target: Target,
    live: Option<Target>,
    state: State,
    journal: Option<Journal>,
    revision: u64,
    last_op: u64,
    authorized: bool,
    trusted: bool,
    healthy: bool,
}
const OWN: &str = "polygon-fixture";
impl Lab {
    fn fixture() -> Self {
        let target = Target {
            vid: 0x054c,
            pid: 0x0ce6,
            port: 3,
            instance: 1,
            interface: 3,
            endpoint: 0x84,
        };
        Self {
            observation: None,
            target,
            live: Some(target),
            state: State {
                filters: Some(vec!["first".into(), "second".into()]),
                package_present: false,
                interval_us: 4000,
            },
            revision: 0,
            last_op: 0,
            journal: None,
            authorized: true,
            trusted: true,
            healthy: true,
        }
    }
    fn stage(&self) -> Stage {
        self.journal.as_ref().map_or(Stage::Idle, |j| j.stage)
    }
    fn frame(&self, action: Action) -> Vec<u8> {
        let bytes = serde_json::to_vec(&Request {
            version: 1,
            operation: self.last_op + 1,
            expected_revision: self.revision,
            target: self.target,
            action,
        })
        .expect("fixed fixture");
        let mut frame = (bytes.len() as u16).to_le_bytes().to_vec();
        frame.extend(bytes);
        frame
    }
    fn check(&self, t: Target) -> Result<(), Fault> {
        if t != self.target || self.live.ok_or(Fault::Missing)? != t {
            return Err(Fault::WrongTarget);
        }
        if let Some(j) = &self.journal
            && (j.target != t || j.expected != self.state)
        {
            return Err(Fault::Conflict);
        }
        Ok(())
    }
    fn request(&mut self, frame: &[u8]) -> Result<Stage, Fault> {
        let r = Request::parse(frame)?;
        if r.operation <= self.last_op || r.expected_revision != self.revision {
            return Err(Fault::Stale);
        }
        self.last_op = r.operation;
        if r.target != self.target {
            return Err(Fault::WrongTarget);
        }
        if r.action == Action::Query {
            return Ok(self.stage());
        }
        if !self.authorized {
            return Err(Fault::Denied);
        }
        self.check(r.target)?;
        match r.action {
            Action::StageDualSense1000 => {
                if (
                    r.target.vid,
                    r.target.pid,
                    r.target.interface,
                    r.target.endpoint,
                ) != (0x054c, 0x0ce6, 3, 0x84)
                    || !(1..=255).contains(&r.target.port)
                    || self.state.interval_us != 4000
                {
                    return Err(Fault::WrongTarget);
                }
                if !self.trusted {
                    return Err(Fault::Untrusted);
                }
                if self.journal.is_some()
                    || self
                        .state
                        .filters
                        .iter()
                        .flatten()
                        .any(|s| s.eq_ignore_ascii_case("hidusbf") || s.eq_ignore_ascii_case(OWN))
                {
                    return Err(Fault::Conflict);
                }
                self.journal = Some(Journal {
                    target: r.target,
                    original: self.state.clone(),
                    expected: self.state.clone(),
                    stage: Stage::Snapshot,
                });
            }
            Action::Restore => {
                self.observation = None;
                let Some(j) = self.journal.as_mut() else {
                    return Ok(Stage::Idle);
                };
                self.state = j.original.clone();
                j.expected = self.state.clone();
                j.stage = Stage::RestorePending;
                self.revision += 1;
                if !self.healthy {
                    return Err(Fault::Unhealthy);
                }
                self.journal = None;
                return Ok(Stage::Idle);
            }
            Action::Query => unreachable!(),
        }
        self.revision += 1;
        Ok(self.stage())
    }
    fn step(&mut self, fail: bool) -> Result<Stage, Fault> {
        self.check(self.target)?;
        if !self.authorized {
            return Err(Fault::Denied);
        }
        if !self.trusted {
            return Err(Fault::Untrusted);
        }
        if fail {
            return Err(Fault::Interrupted);
        }
        let j = self.journal.as_mut().ok_or(Fault::Conflict)?;
        j.stage = match j.stage {
            Stage::Snapshot => {
                self.state.package_present = true;
                Stage::Package
            }
            Stage::Package => {
                self.state.filters.get_or_insert_default().push(OWN.into());
                Stage::Attached
            }
            Stage::Attached => {
                self.observation = None;
                self.state.interval_us = 1000;
                Stage::Restarted
            }
            Stage::Restarted => {
                if !self.healthy {
                    return Err(Fault::Unhealthy);
                }
                let (observed, e, hz) = self.observation.take().ok_or(Fault::Missing)?;
                if observed != self.target
                    || observed.port != e.port
                    || observed.endpoint != e.address
                {
                    return Err(Fault::WrongTarget);
                }
                let target = UsbTarget {
                    vid: observed.vid,
                    pid: observed.pid,
                    mi: observed.interface,
                };
                if e.dualsense_1khz(target, hz) != RateCheck::Consistent {
                    return Err(Fault::Unhealthy);
                }
                Stage::Verified
            }
            _ => return Err(Fault::Conflict),
        };
        self.revision += 1;
        j.expected = self.state.clone();
        Ok(j.stage)
    }
}

fn sample(target: Target, pipe: u8, hz: f64) -> (Target, Evidence, f64) {
    (
        target,
        Evidence {
            port: target.port,
            speed: Speed::High,
            config: 1,
            address: target.endpoint,
            packet: 64,
            advertised: 6,
            pipe,
        },
        hz,
    )
}
fn exercise() -> Result<(), Fault> {
    for fail_at in 0..=4 {
        let mut lab = Lab::fixture();
        let original = lab.state.clone();
        lab.request(&lab.frame(Action::StageDualSense1000))?;
        for i in 0..4 {
            if i == fail_at {
                if lab.step(true) != Err(Fault::Interrupted) {
                    return Err(Fault::Conflict);
                }
                break;
            }
            if i == 3 {
                lab.observation = Some(sample(lab.target, 4, 1000.));
            }
            lab.step(false)?;
        }
        let bytes = serde_json::to_vec(&lab.journal).map_err(|_| Fault::Protocol)?;
        lab.journal = serde_json::from_slice(&bytes).map_err(|_| Fault::Protocol)?;
        lab.request(&lab.frame(Action::Restore))?;
        if lab.state != original || lab.request(&lab.frame(Action::Query))? != Stage::Idle {
            return Err(Fault::Conflict);
        }
    }
    Ok(())
}
pub fn simulate() -> std::io::Result<()> {
    exercise().map_err(|f| std::io::Error::other(format!("simulation failed: {f:?}")))?;
    println!(
        "OFFLINE simulation: 4 interruption points and 1 success path restored to the original fixture. No live devices or drivers accessed."
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reject_other_models_before_snapshot() {
        for pid in [0x05c4, 0x09cc, 0x0df2] {
            let mut l = Lab::fixture();
            l.target.pid = pid;
            l.live = Some(l.target);
            let before = l.state.clone();
            assert_eq!(
                l.request(&l.frame(Action::StageDualSense1000)),
                Err(Fault::WrongTarget)
            );
            assert_eq!(l.state, before);
            assert_eq!(l.stage(), Stage::Idle);
        }
    }
    #[test]
    fn require_independent_matching_observations() {
        let mut l = Lab::fixture();
        let before = l.state.clone();
        l.request(&l.frame(Action::StageDualSense1000)).unwrap();
        for _ in 0..3 {
            l.step(false).unwrap();
        }
        assert_eq!(l.step(false), Err(Fault::Missing));
        for (pipe, hz) in [(6, 250.), (6, 1000.), (4, 250.), (4, f64::NAN)] {
            l.observation = Some(sample(l.target, pipe, hz));
            assert_eq!(l.step(false), Err(Fault::Unhealthy));
        }
        l.observation = Some(sample(
            Target {
                port: 4,
                ..l.target
            },
            4,
            1000.,
        ));
        assert_eq!(l.step(false), Err(Fault::WrongTarget));
        assert_eq!(l.stage(), Stage::Restarted);
        assert_eq!(l.request(&l.frame(Action::Restore)), Ok(Stage::Idle));
        assert_eq!(l.state, before);
    }
    #[test]
    fn rollback_each_transition() {
        exercise().unwrap()
    }
    #[test]
    fn reject_replay_bad_version_and_length() {
        let mut l = Lab::fixture();
        let mut f = l.frame(Action::Query);
        for n in 0..f.len() {
            assert_eq!(Request::parse(&f[..n]).unwrap_err(), Fault::Protocol)
        }
        assert_eq!(l.request(&f), Ok(Stage::Idle));
        assert_eq!(l.request(&f), Err(Fault::Stale));
        f[13] = b'2';
        assert_eq!(Request::parse(&f).unwrap_err(), Fault::Protocol);
        let stale = l.frame(Action::StageDualSense1000);
        l.revision += 1;
        assert_eq!(l.request(&stale), Err(Fault::Stale));
    }
    #[test]
    fn existing_driver_or_denied() {
        let mut l = Lab::fixture();
        l.authorized = false;
        assert_eq!(
            l.request(&l.frame(Action::StageDualSense1000)),
            Err(Fault::Denied)
        );
        l.authorized = true;
        l.trusted = false;
        assert_eq!(
            l.request(&l.frame(Action::StageDualSense1000)),
            Err(Fault::Untrusted)
        );
        l.trusted = true;
        l.state.filters = Some(vec!["HIDUSBF".into()]);
        let original = l.state.clone();
        assert_eq!(
            l.request(&l.frame(Action::StageDualSense1000)),
            Err(Fault::Conflict)
        );
        assert_eq!(l.state, original);
        assert_eq!(l.stage(), Stage::Idle)
    }
    #[test]
    fn reconnect_and_retry() {
        let mut l = Lab::fixture();
        l.state.filters = None;
        l.state.package_present = true;
        let original = l.state.clone();
        l.request(&l.frame(Action::StageDualSense1000)).unwrap();
        for _ in 0..3 {
            l.step(false).unwrap();
        }
        l.healthy = false;
        assert_eq!(l.step(false), Err(Fault::Unhealthy));
        l.live = None;
        assert_eq!(l.request(&l.frame(Action::Restore)), Err(Fault::Missing));
        l.live = Some(Target {
            instance: 2,
            ..l.target
        });
        assert_eq!(
            l.request(&l.frame(Action::Restore)),
            Err(Fault::WrongTarget)
        );
        l.live = Some(l.target);
        assert_eq!(l.request(&l.frame(Action::Restore)), Err(Fault::Unhealthy));
        assert_eq!(l.stage(), Stage::RestorePending);
        l.healthy = true;
        for _ in 0..2 {
            assert_eq!(l.request(&l.frame(Action::Restore)), Ok(Stage::Idle))
        }
        assert_eq!(l.state, original);
    }
    #[test]
    fn protect_external_edits() {
        let mut l = Lab::fixture();
        l.request(&l.frame(Action::StageDualSense1000)).unwrap();
        for i in 0..4 {
            if i == 3 {
                l.observation = Some(sample(l.target, 4, 1000.));
            }
            l.step(false).unwrap();
        }
        l.state.filters.as_mut().unwrap().push("unrelated".into());
        let prior = l.state.clone();
        assert_eq!(l.request(&l.frame(Action::Restore)), Err(Fault::Conflict));
        assert_eq!(prior, l.state);
        assert_eq!(l.stage(), Stage::Verified)
    }
}
