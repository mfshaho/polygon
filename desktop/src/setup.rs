use super::*;
use routing::Mode;
use std::{
    os::windows::process::CommandExt,
    path::Path,
    process::{Child, Command},
};

const FILTER_NOTE: &str = "Use the approved HIDUSBF build for the selected DualSense. Restore its rate before removing the filter.";
const HELPER_NOTE: &str = "Protected helper for port 3. Keep it installed while recovery is pending. No public installer is available.";
pub(super) const REPO: &str = "https://github.com/mfshaho/polygon";
const PACKAGES: [(&str, &str); 2] = [
    (
        "nefarius/ViGEmBus/releases/download/v1.22.0/ViGEmBus_1.22.0_x64_x86_arm64.exe",
        "89220A7865076B342892F98865F3499FB7C4CFD673159E89D352C360FD014C6A",
    ),
    (
        "nefarius/HidHide/releases/download/v1.5.230.0/HidHide_1.5.230_x64.exe",
        "F4BBBCB82E6258641B887C74BC81C4C5F66E4AA811808DFC304347687B7605F6",
    ),
];
const ITEMS: [(&str, &str); 4] = [
    ("ViGEmBus", "Xbox 360 and DS4 · retired"),
    ("HidHide", "Hide physical input"),
    ("HIDUSBF", "Per-device USB rate"),
    ("USB helper", "Confirmed rate changes"),
];

type States = [&'static str; 4];
// A removed PnP driver can leave a disabled service until reboot.
fn installed_state(service: &'static str, files: bool) -> &'static str {
    match (service, files) {
        ("stopped" | "incomplete", false) => "absent",
        ("absent", true) => "incomplete",
        _ => service,
    }
}
fn inspect() -> States {
    let query = |name| polygon_probe::service_state(name).unwrap_or("unknown");
    let mut hide = query("HidHide");
    if hide == "running"
        && !Path::new(r"C:\Program Files\Nefarius Software Solutions\HidHide\x64\HidHideCLI.exe")
            .is_file()
    {
        hide = "CLI missing";
    }
    [
        installed_state(
            query("ViGEmBus"),
            Path::new(r"C:\Windows\System32\drivers\ViGEmBus.sys").is_file(),
        ),
        installed_state(
            hide,
            Path::new(r"C:\Windows\System32\drivers\HidHide.sys").is_file()
                || Path::new(
                    r"C:\Program Files\Nefarius Software Solutions\HidHide\x64\HidHideCLI.exe",
                )
                .is_file(),
        ),
        query("hidusbf"),
        if native::usb_installed() {
            "installed"
        } else {
            "absent"
        },
    ]
}
fn required(_mode: Mode, hide: bool) -> [bool; 4] {
    [true, hide, false, false]
}
fn ready(states: States, needs: [bool; 4]) -> bool {
    states
        .into_iter()
        .zip(needs)
        .all(|(state, needed)| !needed || state == "running")
}
pub(super) fn output_ready(mode: Mode, hide: bool) -> bool {
    ready(inspect(), required(mode, hide))
}
#[derive(Default)]
pub(super) struct Setup {
    pub alert: bool,
    step: usize,
    probe: Option<std::thread::JoinHandle<std::io::Result<&'static str>>>,
    access: Option<Result<&'static str, String>>,
    needs: [bool; 4],
    on_page: bool,
    confirm: Option<usize>,
    states: Option<States>,
    child: Option<Child>,
    message: String,
}
fn install(index: usize) -> std::io::Result<Child> {
    let (asset, hash) = PACKAGES
        .get(index)
        .ok_or_else(|| std::io::Error::other("Manual setup only"))?;
    // Only compiled constants enter the command. The vendor owns its UI and elevation.
    let script = format!(
        r#"
$ErrorActionPreference='Stop'
$ProgressPreference='SilentlyContinue'
$dir=New-Item -ItemType Directory -Path (Join-Path ([IO.Path]::GetTempPath()) ([guid]::NewGuid().ToString()))
$file=Join-Path $dir.FullName 'setup.exe'
try {{
 Invoke-WebRequest -UseBasicParsing -Uri 'https://github.com/{asset}' -OutFile $file -TimeoutSec 180
 if ((Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash -ne '{hash}' -or (Get-AuthenticodeSignature -LiteralPath $file).Status -ne 'Valid') {{ exit 2 }}
 $proc=Start-Process -FilePath $file -WorkingDirectory $dir.FullName -Wait -PassThru
 exit $proc.ExitCode
}} finally {{
 if(Test-Path -LiteralPath $file){{Remove-Item -LiteralPath $file}}
 Remove-Item -LiteralPath $dir.FullName
}}"#
    );
    run_script(&script)
}

fn run_script(script: &str) -> std::io::Result<Child> {
    Command::new(r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .creation_flags(0x08000000)
        .spawn()
}

// Do not execute uninstall strings or accept a product ID from profile data.
fn removal_script(index: usize) -> Option<String> {
    let name = match index {
        0 => "ViGEm Bus Driver",
        1 => "HidHide",
        _ => return None,
    };
    Some(format!(
        r#"$ErrorActionPreference='Stop'
$products=@(Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\*' | Where-Object {{
 $_.DisplayName -eq '{name}' -and $_.Publisher -eq 'Nefarius Software Solutions e.U.' -and $_.WindowsInstaller -eq 1
}})
if ($products.Count -ne 1) {{exit 2}}
$id=[guid]::ParseExact($products[0].PSChildName,'B').ToString('B')
$p=Start-Process -FilePath 'C:\Windows\System32\msiexec.exe' -ArgumentList '/x',$id,'/norestart' -Wait -PassThru
exit $p.ExitCode"#
    ))
}

fn managed(index: usize, state: &str) -> bool {
    index < PACKAGES.len()
        && matches!(
            state,
            "running" | "stopped" | "paused" | "CLI missing" | "incomplete"
        )
}
impl Setup {
    fn check_access(&mut self) {
        if self.probe.is_some() {
            return;
        }
        self.access = None;
        let states = *self.states.get_or_insert_with(inspect);
        if states[1] != "running" {
            self.access = Some(Err(
                "HidHide unavailable. Install or repair it to hide physical input.".into(),
            ));
            return;
        }
        self.probe = Some(std::thread::spawn(access::inspect));
    }

    pub(super) fn visit(&mut self, page: usize) {
        if page == 6 && !self.on_page {
            self.access = None;
            self.states = None;
            self.confirm = None;
            if !self.installing() {
                self.message.clear();
            }
        }
        self.on_page = page == 6;
    }
    fn launch(&mut self, index: usize, remove: bool) {
        self.confirm = None;
        self.access = None;
        let states = inspect();
        self.states = Some(states);
        if index >= PACKAGES.len()
            || self.installing()
            || if remove {
                !managed(index, states[index])
            } else {
                states[index] != "absent"
            }
        {
            self.message = "Component status changed. Review the refreshed list.".into();
            return;
        }
        let result = if remove {
            removal_script(index)
                .ok_or_else(|| std::io::Error::other("Manual setup only"))
                .and_then(|script| run_script(&script))
        } else {
            install(index)
        };
        match result {
            Ok(child) => {
                self.child = Some(child);
                self.message = format!(
                    "{} {}…",
                    if remove {
                        "Waiting for removal of"
                    } else {
                        "Downloading and verifying"
                    },
                    ITEMS[index].0
                );
            }
            Err(_) => self.message = "Could not launch Windows setup.".into(),
        }
    }

    pub(super) fn installing(&self) -> bool {
        self.child.is_some()
    }
}
impl Polygon {
    pub(super) fn preflight(&mut self, mode: Mode, hide: bool) -> bool {
        let states = inspect();
        self.setup.states = Some(states);
        self.setup.needs = required(mode, hide);
        self.setup.alert = !ready(states, self.setup.needs) || self.setup.child.is_some();
        !self.setup.alert
    }
    pub(super) fn poll_setup(&mut self, ui: &mut Ui<'_>) {
        let s = &mut self.setup;
        if let Some(t) = s.probe.take() {
            if t.is_finished() {
                s.access = Some(
                    t.join()
                        .map_err(|_| "HidHide check failed".to_string())
                        .and_then(|r| r.map_err(|e| e.to_string())),
                );
            } else {
                s.probe = Some(t);
                ui.request_repaint_after(std::time::Duration::from_millis(100));
            }
        }
        if let Some(child) = &mut s.child {
            match child.try_wait() {
                Ok(None) => ui.request_repaint_after(std::time::Duration::from_millis(500)),
                result => {
                    s.child = None;
                    s.states = None;
                    s.message = if matches!(result,Ok(Some(status)) if status.success()) {
                        "Wizard closed. Status refreshed. Restart if requested."
                    } else {
                        "Operation cancelled or failed. Check Windows Installed apps and refresh."
                    }
                    .into();
                }
            }
        }
    }
    pub(super) fn setup_page(&mut self, ui: &mut Ui<'_>) {
        let busy = self.busy()
            || self.startup_restore.measuring()
            || !self.sessions.is_empty()
            || self.setup.probe.is_some();
        let welcome = self.welcome;
        let guide_allowed =
            !busy && self.page == 6 && self.lib == self.saved && !self.setup.installing();
        let mut restart_guide = false;
        let s = &mut self.setup;
        panel(ui, |ui| {
            ui.row()
                .w_fill()
                .items_center()
                .justify_between()
                .children(|ui| {
                    title(
                        ui,
                        if s.alert {
                            "Output paused · check requirements"
                        } else {
                            "Controller components"
                        },
                    );
                    if ui.button("Refresh").clicked() {
                        s.states = None;
                        s.access = None;
                        s.confirm = None;
                    }
                    if s.alert && ui.button("Dismiss").clicked() {
                        s.alert = false;
                    }
                });
            small(
                ui,
                "Choose a component. Windows may ask for administrator approval.",
            );
            if busy {
                small(
                    ui,
                    "Stop output and wait for checks to finish before making changes.",
                );
            }
            if !s.message.is_empty() {
                small(ui, &s.message);
            }
            let states = *s.states.get_or_insert_with(inspect);
            for (i, (name, feature)) in ITEMS.iter().enumerate() {
                divider(ui);
                ui.row()
                    .w_fill()
                    .items_center()
                    .justify_between()
                    .children(|ui| {
                        ui.column().w(212).children(|ui| {
                            title(ui, name);
                            small(ui, feature);
                        });
                        let state = states[i];
                        let good = matches!(state, "running" | "installed");
                        let needed = s.alert && s.needs[i] && !good;
                        ui.text(format!(
                            "{}{}",
                            if needed { "Required · " } else { "" },
                            if state == "absent" {
                                "Not installed"
                            } else {
                                state
                            }
                        ))
                        .text_color(if good { GREEN } else { AMBER });
                        ui.column().w(114).children(|ui| {
                            if i >= PACKAGES.len() {
                                if ui.button("Details").link().clicked() {
                                    s.message =
                                        if i == 2 { FILTER_NOTE } else { HELPER_NOTE }.into();
                                }
                            } else if state == "absent" {
                                if ui
                                    .button("Install")
                                    .primary()
                                    .disabled(busy || s.installing())
                                    .clicked()
                                {
                                    s.launch(i, false);
                                    ui.waker().wake();
                                }
                            } else if welcome && good {
                                ui.text("Ready").text_color(GREEN);
                            } else if managed(i, state) {
                                if ui
                                    .button("Uninstall")
                                    .danger()
                                    .disabled(busy || s.installing())
                                    .clicked()
                                {
                                    s.confirm = Some(i);
                                    ui.open_dialog("uninstall");
                                }
                            } else {
                                small(ui, "Refresh to retry");
                            }
                        });
                    });
            }
            if let Some(i)=s.confirm && let Some((name,_))=ITEMS.get(i)
 && ui.alert_dialog("uninstall",format!("Uninstall {name}?"))
 .description("This removes the component for all users. Close games and controller tools first. Windows may require a restart.")
 .cancel("Cancel").confirm("Uninstall").danger().confirmed() && !busy {
 s.launch(i,true);ui.waker().wake();
 }
            small(
                ui,
                "HIDUSBF and the protected helper are optional. Rate changes require manual setup.",
            );
            if !welcome {
                if ui
                    .button("Check HidHide access")
                    .disabled(busy || s.installing())
                    .clicked()
                {
                    s.states = None;
                    s.check_access();
                    ui.request_repaint();
                }
                access_result(ui, s);
                if ui
                    .button("Run setup guide")
                    .link()
                    .disabled(!guide_allowed)
                    .clicked()
                {
                    restart_guide = true;
                }
            }
        });
        if restart_guide {
            self.setup = Setup::default();
            self.welcome = true;
            ui.request_repaint();
        }
    }
    pub(super) fn onboarding(&mut self, ui: &mut Ui<'_>) {
        ui.scroll()
            .w_fill()
            .h_fill()
            .bg(BG)
            .p(30)
            .gap(14)
            .children(|ui| self.welcome_content(ui));
    }
    fn welcome_content(&mut self, ui: &mut Ui<'_>) {
        let step = self.setup.step;
        ui.row().items_center().gap(12).children(|ui| {
            ui.image(&self.logo).size(42, 42);
            ui.text("Welcome to Polygon").font_semibold().text_size(26);
        });
        ui.row().items_center().gap(28).children(|ui| {
            for (i, label) in [
                "1   Components",
                "2   Controller access",
                "3   First profile",
            ]
            .iter()
            .enumerate()
            {
                ui.text(*label)
                    .text_color(if i <= step { GREEN } else { DIM });
            }
        });
        match step {
            0 => {
                small(
                    ui,
                    "Install ViGEmBus for game output. WZ Pro v1 also uses HidHide to prevent duplicate input.",
                );
                self.setup_page(ui);
            }
            1 => panel(ui, |ui| {
                title(ui, "Connect your controller with a USB data cable");
                small(
                    ui,
                    "If HidHide hides your controller, Polygon adds this executable to Applications and checks the entry.",
                );
                small(
                    ui,
                    "Your hidden devices and global settings stay unchanged.",
                );
                divider(ui);
                access_result(ui, &self.setup);
                ui.row().gap(12).children(|ui| {
                    if ui
                        .button("Check again")
                        .disabled(self.setup.probe.is_some())
                        .clicked()
                    {
                        self.setup.states = None;
                        self.setup.check_access();
                        ui.request_repaint();
                    }
                    if ui.button("Open HidHide Client").link().clicked()
                        && native::hidhide().is_err()
                    {
                        self.setup.access = Some(Err(
                            "Client unavailable. Check the HidHide installation.".into(),
                        ));
                    }
                });
            }),
            _ => panel(ui, |ui| {
                title(ui, "Choose a profile on the Controller");
                small(
                    ui,
                    "Default starts in preview mode. Move either stick to compare raw and tuned input.",
                );
                divider(ui);
                title(ui, "WZ Pro v1   ·   DualSense");
                small(
                    ui,
                    "Xbox 360 output   /   Hide physical controller   /   Green lightbar   /   Keep USB rate",
                );
                small(
                    ui,
                    "Select WZ Pro v1 before opening your game. You can edit or delete it in Profiles.",
                );
                small(
                    ui,
                    "Profiles and preferences stay in %LOCALAPPDATA%\\Polygon.",
                );
            }),
        }
        if !self.notice.is_empty() {
            small(ui, &self.notice);
        }
        self.welcome_controls(ui);
    }
    fn welcome_controls(&mut self, ui: &mut Ui<'_>) {
        let step = self.setup.step;
        ui.row().items_center().gap(12).children(|ui| {
            let busy = self.setup.installing() || self.setup.probe.is_some();
            if step > 0 && ui.button("Back").disabled(busy).clicked() {
                self.setup.step -= 1;
                self.setup.states = None;
                ui.request_repaint();
            }
            let label = if step == 2 {
                "Open Controller"
            } else if step == 0
                && self
                    .setup
                    .states
                    .is_some_and(|s| s[0] != "running" || s[1] != "running")
            {
                "Continue without all drivers"
            } else {
                "Continue"
            };
            if ui.button(label).primary().disabled(busy).clicked() {
                if step == 2 {
                    self.lib.onboarded = true;
                    self.save();
                    if self.lib == self.saved {
                        self.welcome = false;
                        self.page = 0;
                        self.notice.clear();
                        ui.waker().wake();
                    } else {
                        self.lib.onboarded = self.saved.onboarded;
                    }
                } else {
                    self.setup.step += 1;
                    if step == 0 {
                        self.setup.states = None;
                        self.setup.check_access();
                    }
                }
                ui.request_repaint();
            }
        });
    }
    pub(super) fn updates(&mut self, ui: &mut Ui<'_>) {
        panel(ui, |ui| {
            let blocked = self.busy()
                || self.startup_restore.measuring()
                || !self.sessions.is_empty()
                || self.setup.installing()
                || self.lib != self.saved;
            self.updater.render(ui, blocked);
            divider(ui);
            let links = [
                ("GitHub", ""),
                ("Commits", "/commits/main/"),
                ("Issues", "/issues"),
                (
                    "Request a feature",
                    "/issues/new?title=Feature%20request%3A%20&body=What%20would%20you%20like%20to%20do%3F%0A",
                ),
                (
                    "Report a bug",
                    concat!(
                        "/issues/new?title=Bug%3A%20&body=Steps%20to%20reproduce%3A%0A%0AExpected%3A%0A%0AActual%3A%0A%0APolygon%20version%3A%20",
                        env!("CARGO_PKG_VERSION"),
                        "%0A"
                    ),
                ),
            ];
            ui.row().gap(12).items_center().children(|ui| {
                for (label, path) in links {
                    if ui.button(label).link().clicked()
                        && native::browse(&format!("{REPO}{path}")).is_err()
                    {
                        self.notice = "Browser unavailable".into();
                    }
                }
            });
        });
        panel(ui, |ui| {
            title(ui, "Changelog");
            for section in include_str!("../../CHANGELOG.md").split("\n## ").skip(1) {
                let mut lines = section.lines();
                divider(ui);
                title(ui, lines.next().unwrap_or_default());
                for line in lines.filter(|l| !l.trim().is_empty()) {
                    small(ui, line);
                }
            }
        });
    }
}
fn access_result(ui: &mut Ui<'_>, s: &Setup) {
    if s.probe.is_some() {
        small(ui, "Checking HidHide…");
    } else if let Some(r) = &s.access {
        match r {
            Ok(msg) => small(ui, msg),
            Err(e) => {
                ui.text(e).text_color(AMBER);
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn welcome_and_output_screens() {
        let mut app = Polygon::new(None);
        app.offline = true;
        app.offer_preset();
        app.welcome = true;
        app.setup.states = Some(["absent"; 4]);
        for step in 0..3 {
            app.setup.step = step;
            app.page = 9 + step;
            app.setup.access = Some(Ok("Polygon already has HidHide access."));
            crate::tests::draw(&mut app, 940, 610, 1., false);
            crate::tests::draw(&mut app, 1100, 730, 1., true);
            assert!(app.route.is_none() && !app.setup.installing() && app.job.is_none());
        }
        app.welcome = false;
        app.lib.last = 1;
        app.saved = app.lib.clone();
        app.changed_profile();
        app.setup.visit(6);
        app.setup.states = Some(["running", "running", "absent", "absent"]);
        app.setup.access = None;
        for page in [6, 5, 3, 4, 7] {
            app.page = page;
            crate::tests::draw(&mut app, 1100, if page == 4 { 1700 } else { 900 }, 1., true);
        }
    }
    #[test]
    fn missing_driver_panel() {
        let mut app = Polygon::new(None);
        app.offline = true;
        app.page = 5;
        app.setup.alert = true;
        app.setup.states = Some(["absent", "stopped", "absent", "absent"]);
        app.setup.needs = required(Mode::Xbox, true);
        crate::tests::draw(&mut app, 940, 610, 1., true);
        assert!(!app.setup.installing() && app.route.is_none());
    }
    #[test]
    fn uninstall_opens_confirmation() {
        let mut app = Polygon::new(None);
        app.page = 6;
        app.offline = true;
        app.setup.visit(6);
        app.setup.states = Some(["running", "absent", "running", "installed"]);
        let mut ctx = cpui::Context::new(theme());
        let mut screen = cpui::Offscreen::new(940., 610., 1.).unwrap();
        for _ in 0..4 {
            ctx.frame(&mut screen, &mut app);
        }
        crate::tests::click(&mut ctx, &mut screen, &mut app, 820., 209.);
        assert_eq!(app.setup.confirm, Some(0));
        assert!(!app.setup.installing());
        let pixels = screen
            .snapshot()
            .pixels
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect::<Vec<_>>();
        std::fs::write("target/page8-940.raw", pixels).unwrap();
    }
    #[test]
    fn setup_rechecks_and_recognizes_stale_services() {
        assert_eq!(installed_state("stopped", false), "absent");
        assert_eq!(installed_state("stopped", true), "stopped");
        assert_eq!(installed_state("unknown", false), "unknown");
        let mut setup = Setup {
            states: Some(["running"; 4]),
            ..Default::default()
        };
        setup.visit(6);
        assert!(setup.states.is_none());
        setup.states = Some(["absent"; 4]);
        setup.visit(6);
        assert!(setup.states.is_some());
        setup.visit(4);
        setup.visit(6);
        assert!(setup.states.is_none());
    }
    #[test]
    fn removal_is_scoped() {
        for i in 0..2 {
            assert!(!managed(i, "absent"));
            assert!(!managed(i, "unknown"));
            assert!(managed(i, "running"));
            assert!(managed(i, "stopped"));
            let script = removal_script(i).unwrap();
            assert!(!script.contains("UninstallString"));
            assert!(!script.contains("/quiet"));
        }
        for i in [2, 3, usize::MAX] {
            assert!(!managed(i, "running"));
            assert!(removal_script(i).is_none());
        }
    }
    #[test]
    fn dependencies_are_scoped() {
        let mut states = ["running"; 4];
        states[1] = "stopped";
        assert!(ready(states, required(Mode::Xbox, false)));
        assert!(!ready(states, required(Mode::Xbox, true)));
        for mode in [Mode::Xbox, Mode::DS4] {
            for state in ["absent", "unknown", "stopped", "transitioning"] {
                states[0] = state;
                assert!(!ready(states, required(mode, false)));
            }
            states[0] = "running";
            assert!(ready(states, required(mode, false)));
        }
    }
}
