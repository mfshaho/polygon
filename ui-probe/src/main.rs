use cpui::{App, AppControl, Bitmap, Options, Ui, Window};
use cpui_desktop::Tray;
use std::{
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

#[derive(Default)]
struct Probe {
    phase: Arc<AtomicUsize>,
    last: usize,
    frames: Arc<AtomicUsize>,
    tray: Option<Tray>,
}
impl App for Probe {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        self.frames.fetch_add(1, Ordering::Relaxed);
        ui.text("Polygon   /   Windows validation");
        ui.text("Testing idle, hide and restore. This window closes automatically.");
    }
    fn update(&mut self, app: &mut AppControl<'_>) {
        if self.tray.is_none() {
            let icon = Bitmap::from_rgba(16, 16, [66, 245, 141, 255].repeat(256)).unwrap();
            let tray = match Tray::new("Polygon.Validation", &icon) {
                Ok(t) => t,
                Err(e) => {
                    eprintln!("Tray failed: {e:?}");
                    app.quit();
                    return;
                }
            };
            tray.set_tooltip("Polygon validation");
            tray.wake_with(app.waker());
            self.tray = Some(tray);
            let phase = self.phase.clone();
            let frames = self.frames.clone();
            let waker = app.waker();
            std::thread::spawn(move || {
                for (i, seconds) in [2, 5, 1, 5, 2].into_iter().enumerate() {
                    std::thread::sleep(Duration::from_secs(seconds));
                    println!(
                        "sample {} before wake: {} UI calls",
                        i + 1,
                        frames.load(Ordering::Relaxed)
                    );
                    if i == 0 || i == 2 {
                        continue;
                    }
                    phase.store(i + 1, Ordering::Release);
                    waker.wake();
                }
            });
        }
        let phase = self.phase.load(Ordering::Acquire);
        if self.last == phase {
            return;
        }
        self.last = phase;
        println!(
            "stage={phase} visible={} frames={}",
            app.is_window_visible(Window::MAIN),
            self.frames.load(Ordering::Relaxed)
        );
        match phase {
            2 => app.hide_window(Window::MAIN),
            4 => app.show_window(Window::MAIN),
            5 => app.quit(),
            _ => {}
        }
    }
}
fn main() -> Result<(), cpui::Error> {
    cpui::run(
        Options::new("Polygon validation").size(480, 140),
        Probe::default(),
    )
}
