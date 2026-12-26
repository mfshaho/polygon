//! Explicit native lifecycle check. No library writes, registry changes or HID reads.
include!("application.rs");
// Link the shared adapter without requesting elevation in the isolated test.
const _: fn() -> std::io::Result<bool> = native::administrator_start;
use cpui_desktop::{Acquired, SingleInstance};
use std::sync::{Arc, atomic::AtomicUsize};
use windows_sys::{
    Win32::UI::{Shell::*, WindowsAndMessaging::*},
    core::w,
};
const ID: &str = "Polygon.Lifetime.Test";
struct Check {
    inner: Polygon,
    phase: Arc<AtomicUsize>,
    last: usize,
    frames: usize,
    idle: usize,
    movements: usize,
    pointer: Option<(f32, f32)>,
}
fn icon(op: u32) -> bool {
    let h = native::tray_window();
    assert!(!h.is_null());
    let data = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: h,
        uID: 1,
        ..Default::default()
    };
    // SAFETY: only the test process icon is addressed. Shell reads the live struct synchronously.
    unsafe { Shell_NotifyIconW(op, &data) != 0 }
}
fn recover() {
    assert!(icon(NIM_DELETE));
    assert!(!icon(NIM_MODIFY));
    // SAFETY: static name, no pointer payload. Only the process-local test tray receives the message.
    unsafe {
        let msg = RegisterWindowMessageW(w!("TaskbarCreated"));
        assert_ne!(msg, 0);
        SendMessageW(native::tray_window(), msg, 0, 0);
    }
    assert!(icon(NIM_MODIFY));
}
impl App for Check {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        self.frames += 1;
        if self.pointer != ui.pointer() {
            self.movements += 1;
            self.pointer = ui.pointer()
        }
        self.inner.ui(ui)
    }
    fn close_requested(&mut self, w: Window) -> bool {
        self.inner.close_requested(w)
    }
    fn update(&mut self, a: &mut AppControl<'_>) {
        let phase = self.phase.load(Ordering::Acquire);
        self.inner.update(a);
        if phase == self.last {
            return;
        }
        self.last = phase;
        let w = Window::MAIN;
        let visible = a.is_window_visible(w);
        println!(
            "stage {phase} visible {visible} minimized {} frames {} pointer changes {}",
            a.is_window_minimized(w),
            self.frames,
            self.movements
        );
        match phase {
            0 => {
                let signal = self.phase.clone();
                let wake = a.waker();
                std::thread::spawn(move || {
                    let profile = std::env::args().any(|v| v == "--profile");
                    for n in 1..=9 {
                        if n == 2 && std::env::args().any(|v| v == "--idle") {
                            std::thread::sleep(std::time::Duration::from_secs(33));
                        }
                        if profile && matches!(n, 2 | 4) {
                            std::thread::sleep(std::time::Duration::from_secs(65));
                        }
                        std::thread::sleep(std::time::Duration::from_millis(600));
                        signal.store(n, Ordering::Release);
                        wake.wake();
                    }
                });
            }
            1 | 3 | 7 => {
                assert!(!visible);
                assert!(self.inner.job.is_none());
                if phase == 1 {
                    assert_eq!(self.frames, 0);
                    recover();
                }
                if phase == 3 {
                    self.idle = self.frames;
                    return;
                }
                assert!(matches!(
                    SingleInstance::acquire(ID).unwrap(),
                    Acquired::Forwarded
                ));
            }
            2 => {
                assert!(visible);
                a.request_close(w);
            }
            4 => {
                assert!(!visible);
                assert_eq!(self.frames, self.idle);
                a.focus_window(w);
            }
            5 => {
                assert!(visible);
                a.minimize_window(w);
            }
            6 => assert!(!visible || a.is_window_minimized(w)),
            8 => {
                assert!(visible);
                assert!(!a.is_window_minimized(w));
                assert!(self.inner.switch_saved("1"));
                assert_eq!(self.inner.lib.last, 1);
                a.quit();
            }
            _ => panic!("lifecycle stalled"),
        }
    }
}
fn main() {
    let _engine_entry: fn() -> std::io::Result<()> = engine::serve;
    let mut inner = Polygon::new(None);
    inner.offer_preset();
    inner.resume_saved();
    assert!(!inner.auto.pending);
    assert!(inner.dir.is_none());
    let _ = storage::directory();
    inner.shell.startup = native::startup();
    inner.shell.geometry = shell::Geometry::load(None);
    let Acquired::Held(instance) = SingleInstance::acquire(ID).unwrap() else {
        panic!()
    };
    inner.shell.instance = Some(instance);
    // Keep the tray fixture independent of USB inventory and output workers.
    inner.offline = true;
    inner.lib.check = false;
    let source = Choice {
        target: polygon_probe::usb::Target {
            vid: 0x054c,
            pid: 0x0ce6,
            mi: 3,
        },
        model: Model::DualSense,
        instance: "fixture".into(),
        location: Some("USBROOT(0)#USB(3)".into()),
    };
    inner.choices.push(source.clone());
    assert!(!inner.switch_saved("1"));
    inner.choose(source);
    inner.lib.close_tray = true;
    inner.lib.minimize_tray = true;
    let mut p = inner.profile().clone();
    p.profile_name = "Test".into();
    inner.lib.profiles.push(p);
    inner.saved = inner.lib.clone();
    let o = inner.shell.geometry.apply(
        Options::new("Polygon lifecycle check")
            .appearance(Appearance::Dark)
            .size(1100, 730)
            .visible(false),
    );
    let phase = Arc::new(AtomicUsize::new(0));
    cpui::run(
        o,
        Check {
            inner,
            phase: phase.clone(),
            last: usize::MAX,
            frames: 0,
            idle: 0,
            movements: 0,
            pointer: None,
        },
    )
    .unwrap();
    assert_eq!(phase.load(Ordering::Acquire), 8);
    assert!(native::tray_window().is_null());
}
