use super::*;
use cpui_desktop::{SingleInstance, Tray, TrayEvent, TrayItem, TrayMenu};
use serde::{Deserialize, Serialize};

#[derive(Default)]
pub struct Shell {
    pub instance: Option<SingleInstance>,
    pub tray: Option<Tray>,
    pub waker: Option<cpui::Waker>,
    pub hide: bool,
    pub refresh: bool,
    pub geometry: Geometry,
    pub startup: native::Startup,
    pub history: VecDeque<Event>,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    Disconnected,
    Profile,
    Hidden,
    TrayFailed,
    StartupChanged,
    NoticeFailed,
}
impl Event {
    fn should_notify(self, enabled: bool) -> bool {
        enabled && matches!(self, Self::Disconnected | Self::Hidden | Self::Profile)
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Disconnected => {
                "Controller disconnected. Open Polygon and refresh after reconnecting."
            }
            Self::Profile => "Profile selected.",
            Self::Hidden => "Polygon is in the tray. Use Open to return or Exit to quit.",
            Self::TrayFailed => "Tray unavailable. The window will stay accessible.",
            Self::StartupChanged => "Windows sign-in preference changed.",
            Self::NoticeFailed => "Windows notification request failed.",
        }
    }
}
impl Shell {
    fn record(&mut self, event: Event) {
        if self.history.len() == 32 {
            self.history.pop_front();
        }
        self.history.push_back(event);
    }
}
impl Polygon {
    pub fn event(&mut self, e: Event) {
        self.shell.record(e);
        if e.should_notify(self.saved.notifications)
            && self.shell.tray.is_some()
            && !native::notify(e.label())
        {
            self.shell.record(Event::NoticeFailed);
        }
    }
    fn menu(&self) -> TrayMenu {
        let mut profiles = TrayMenu::new();
        for (i, p) in self.saved.profiles.iter().enumerate() {
            if self
                .selected
                .as_ref()
                .is_some_and(|c| c.model != p.controller_type)
            {
                continue;
            }
            let label = if self.selected.is_none() {
                format!("{} · {}", p.controller_type.name(), p.profile_name)
            } else {
                p.profile_name.clone()
            };
            profiles = profiles
                .item(TrayItem::new(i, label.replace('&', "&&")).checked(self.lib.last == i));
        }
        TrayMenu::new()
            .item(TrayItem::new("open", "Open Polygon"))
            .item(
                TrayItem::new(
                    "status",
                    self.selected
                        .as_ref()
                        .map_or_else(|| "Select a controller".to_string(), controllers::label),
                )
                .disabled(true),
            )
            .separator()
            .submenu("Saved profiles", profiles)
            .separator()
            .item(TrayItem::new("exit", "Exit Polygon and stop all outputs"))
    }
    pub(super) fn switch_saved(&mut self, id: &str) -> bool {
        let Ok(i) = id.parse::<usize>() else {
            return false;
        };
        if self.selected.is_none() && !self.choices.is_empty()
            || i >= self.saved.profiles.len()
            || self
                .selected
                .as_ref()
                .is_some_and(|c| c.model != self.saved.profiles[i].controller_type)
            || self.selected.is_none() && !self.sessions.is_empty()
        {
            return false;
        }
        if self.lib != self.saved
            || self.cal.is_some()
            || self
                .job
                .as_ref()
                .is_some_and(|j| matches!(j.work, Work::Center | Work::Ring(_)))
        {
            self.notice = "Save or review pending edits before switching from the tray.".into();
            return false;
        }
        self.lib.last = i;
        self.changed_profile();
        if self.lib.restore {
            self.save()
        } else {
            self.saved.last = i;
        }
        self.shell.refresh = true;
        if self.saved != self.lib {
            return false;
        }
        self.queue_profile();
        if self.profile().actions.enabled
            && self
                .route
                .as_ref()
                .is_some_and(|r| &r.profile != self.profile())
            && !self.auto.pending
        {
            return false;
        }
        self.event(Event::Profile);
        true
    }
    pub fn integrate(&mut self, app: &mut AppControl<'_>) -> bool {
        let main = Window::MAIN;
        let mut open = false;
        if self.shell.waker.is_none() {
            let wake = app.waker();
            if let Some(i) = &self.shell.instance {
                i.wake_with(wake.clone());
            }
            self.shell.waker = Some(wake.clone());
            match Tray::new("Polygon.Desktop", &mark(32)) {
                Ok(t) => {
                    t.wake_with(wake);
                    t.set_tooltip("Polygon");
                    self.shell.tray = Some(t);
                    self.shell.refresh = true;
                }
                Err(_) => {
                    self.event(Event::TrayFailed);
                    self.notice = Event::TrayFailed.label().into();
                    open = true;
                }
            }
        }
        if let Some(i) = &self.shell.instance {
            for _ in i.activations() {
                open = true
            }
        }
        if let Some(events) = self.shell.tray.as_ref().map(Tray::events) {
            for e in events {
                match e {
                    TrayEvent::Clicked => open = true,
                    TrayEvent::Menu(id) if id == "open" => open = true,
                    TrayEvent::Menu(id) if id == "exit" => {
                        if self.lib == self.saved {
                            app.quit();
                            return false;
                        }
                        self.confirm = true;
                        open = true;
                    }
                    TrayEvent::Menu(id) => open |= self.welcome || !self.switch_saved(&id),
                    _ => {}
                }
            }
        }
        if self.shell.refresh
            && let Some(t) = &self.shell.tray
        {
            t.set_menu(&self.menu());
            self.shell.refresh = false;
        }
        let hide = std::mem::take(&mut self.shell.hide)
            || (self.saved.minimize_tray
                && app.is_window_visible(main)
                && app.is_window_minimized(main));
        if open {
            if app.is_window_minimized(main) {
                native::restore();
            }
            app.focus_window(main);
            app.waker().wake();
        } else if hide && self.shell.tray.is_some() {
            self.hidden = true;
            self.requested = None;
            if let Some(j) = &self.job
                && !matches!(j.work, Work::Activate(_))
            {
                j.cancel()
            }
            app.hide_window(main);
            self.event(Event::Hidden);
            return false;
        }
        true
    }
}

#[derive(Default, Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
struct Bounds {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    max: bool,
}
impl Bounds {
    fn valid(self) -> bool {
        self.x.abs() < 100000.
            && self.y.abs() < 100000.
            && (940.0..=16384.).contains(&self.w)
            && (610.0..=16384.).contains(&self.h)
    }
}
#[derive(Default)]
pub struct Geometry {
    dir: Option<PathBuf>,
    bounds: Option<Bounds>,
    observed: bool,
}
impl Geometry {
    pub fn load(dir: Option<PathBuf>) -> Self {
        use std::io::Read;
        let bounds = dir.as_ref().and_then(|d| {
            let f = std::fs::File::open(d.join("window.json")).ok()?;
            serde_json::from_reader::<_, Bounds>(f.take(1024))
                .ok()
                .filter(|b| b.valid())
        });
        Self {
            dir,
            bounds,
            observed: false,
        }
    }
    pub fn apply(&self, o: Options) -> Options {
        if let Some(b) = self.bounds {
            o.position(b.x, b.y).size(b.w, b.h).maximized(b.max)
        } else {
            o
        }
    }
    pub fn observe(&mut self, ui: &mut Ui<'_>) {
        if self.dir.is_none() {
            return;
        }
        let Some((x, y)) = ui.window_position() else {
            return;
        };
        let (w, h) = ui.window_size();
        let mut b = Bounds {
            x,
            y,
            w,
            h,
            max: ui.window_maximized(),
        };
        if b.max {
            b = self.bounds.unwrap_or(Bounds {
                x: 40.,
                y: 40.,
                w: 1100.,
                h: 730.,
                max: true,
            });
            b.max = true;
        } else if let Some(first) = ui.monitors().first()
            && !ui
                .monitors()
                .iter()
                .any(|m| m.work_area.contains(x + 60., y + 12.))
        {
            let area = first.work_area;
            b.x = area.x + 8.;
            b.y = area.y + 8.;
            ui.set_window_position(b.x, b.y);
        }
        if b.valid() {
            self.observed = true;
            self.bounds = Some(b)
        }
    }
}
impl Drop for Geometry {
    fn drop(&mut self) {
        if self.observed
            && let (Some(d), Some(b)) = (&self.dir, self.bounds)
            && std::fs::create_dir_all(d).is_ok()
            && let Ok(data) = serde_json::to_vec(&b)
        {
            let _ = std::fs::write(d.join("window.json"), data);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tray_selection_and_history() {
        assert!(!Event::Disconnected.should_notify(false));
        assert!(Event::Disconnected.should_notify(true));
        assert!(!Event::StartupChanged.should_notify(true));
        let mut a = Polygon::new(None);
        let mut p = a.profile().clone();
        p.profile_name = "Second".into();
        a.lib.profiles.push(p);
        a.saved = a.lib.clone();
        assert!(a.switch_saved("1"));
        assert_eq!(a.profile().profile_name, "Second");
        a.lib.live = false;
        assert!(!a.switch_saved("0"));
        assert_eq!(a.lib.last, 1);
        for _ in 0..50 {
            a.event(Event::Hidden)
        }
        assert_eq!(a.shell.history.len(), 32);
        assert!(!a.saved.notifications);
    }
    #[test]
    fn instance_forwarding() {
        use cpui_desktop::Acquired;
        let id = format!("Polygon.Tests.{}", std::process::id());
        let Acquired::Held(i) = SingleInstance::acquire(&id).unwrap() else {
            panic!()
        };
        assert!(matches!(
            SingleInstance::acquire(&id).unwrap(),
            Acquired::Forwarded
        ));
        assert_eq!(i.activations().count(), 1);
    }
    #[test]
    fn geometry_validation() {
        let b = Bounds {
            x: -1200.,
            y: 10.,
            w: 1100.,
            h: 730.,
            max: true,
        };
        assert!(b.valid());
        assert!(!Bounds { x: f32::NAN, ..b }.valid());
        assert!(!Bounds { w: 0., ..b }.valid());
    }
}
