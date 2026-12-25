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
const PACKAGES: [(&str, &str); 3] = [
    (
        "vadimgrn/usbip-win2/releases/download/v.0.9.8.1/USBip-0.9.8.1-x64.exe",
        "38CAD6D4432B52D5BB9409D9AD03B72FDFFC4ADA4CD3A48FBECA1A2752A8518A",
    ),
    (
        "nefarius/ViGEmBus/releases/download/v1.22.0/ViGEmBus_1.22.0_x64_x86_arm64.exe",
        "89220A7865076B342892F98865F3499FB7C4CFD673159E89D352C360FD014C6A",
    ),
    (
        "nefarius/HidHide/releases/download/v1.5.230.0/HidHide_1.5.230_x64.exe",
        "F4BBBCB82E6258641B887C74BC81C4C5F66E4AA811808DFC304347687B7605F6",
    ),
];
const ITEMS: [(&str, &str); 5] = [
    ("USB/IP", "Native DualSense"),
    ("ViGEmBus", "Xbox 360 and DS4 · retired"),
    ("HidHide", "Hide physical input"),
    ("HIDUSBF", "Per-device USB rate"),
    ("USB helper", "Confirmed rate changes"),
];

type States = [&'static str; 5];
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
    let mut usb = query("usbip2_ude");
    let filter = query("usbip2_filter");
    if usb == "absent" && filter != "absent" {
        usb = "incomplete";
    }
    if usb == "running"
        && (filter != "running" || !Path::new(r"C:\Program Files\USBip\usbip.exe").is_file())
    {
        usb = "incomplete";
    }
    let mut hide = query("HidHide");
    if hide == "running"
        && !Path::new(r"C:\Program Files\Nefarius Software Solutions\HidHide\x64\HidHideCLI.exe")
            .is_file()
    {
        hide = "CLI missing";
    }
    [
        installed_state(
            usb,
            Path::new(r"C:\Program Files\USBip\unins000.exe").is_file()
                || Path::new(r"C:\Program Files\USBip\usbip.exe").is_file(),
        ),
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
fn required(mode: Mode, hide: bool) -> [bool; 5] {
    [
        mode == Mode::DualSense,
        mode != Mode::DualSense,
        hide,
        false,
        false,
    ]
}
fn ready(states: States, needs: [bool; 5]) -> bool {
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
    needs: [bool; 5],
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
    let name=match index{
 0=>return Some(r#"$ErrorActionPreference='Stop'
$file='C:\Program Files\USBip\unins000.exe'
$sig=Get-AuthenticodeSignature -LiteralPath $file
if($sig.Status -ne 'Valid' -or $sig.SignerCertificate.Subject -notlike '*CN=Cloudyne Systems (Scheibling Consulting AB),*'){exit 2}
$p=Start-Process -FilePath $file -WorkingDirectory 'C:\Program Files\USBip' -Wait -PassThru
exit $p.ExitCode"#.into()),
 1=>"ViGEm Bus Driver",
 2=>"HidHide",
 _=>return None,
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
    pub(super) fn visit(&mut self, page: usize) {
        if page == 6 && !self.on_page {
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
        let busy = self.busy();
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
                                        if i == 3 { FILTER_NOTE } else { HELPER_NOTE }.into();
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
            small(ui, "HIDUSBF and the protected helper require manual setup.");
        });
    }
    pub(super) fn updates(&mut self, ui: &mut Ui<'_>) {
        panel(ui, |ui| {
            let blocked = self.busy() || self.setup.installing() || self.lib != self.saved;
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
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn missing_driver_panel() {
        let mut app = Polygon::new(None);
        app.offline = true;
        app.page = 5;
        app.setup.alert = true;
        app.setup.states = Some(["running", "absent", "stopped", "absent", "absent"]);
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
        app.setup.states = Some(["running", "absent", "running", "running", "installed"]);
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
            states: Some(["running"; 5]),
            ..Default::default()
        };
        setup.visit(6);
        assert!(setup.states.is_none());
        setup.states = Some(["absent"; 5]);
        setup.visit(6);
        assert!(setup.states.is_some());
        setup.visit(4);
        setup.visit(6);
        assert!(setup.states.is_none());
    }
    #[test]
    fn removal_is_scoped() {
        for i in 0..3 {
            assert!(!managed(i, "absent"));
            assert!(!managed(i, "unknown"));
            assert!(managed(i, "running"));
            assert!(managed(i, "stopped"));
            let script = removal_script(i).unwrap();
            assert!(!script.contains("UninstallString"));
            assert!(!script.contains("/quiet"));
        }
        for i in [3, 4, usize::MAX] {
            assert!(!managed(i, "running"));
            assert!(removal_script(i).is_none());
        }
    }
    #[test]
    fn dependencies_are_scoped() {
        let mut states = ["running"; 5];
        states[1] = "absent";
        states[2] = "stopped";
        states[3] = "unknown";
        assert!(ready(states, required(Mode::DualSense, false)));
        assert!(!ready(states, required(Mode::DualSense, true)));
        for mode in [Mode::Xbox, Mode::DS4] {
            for state in ["absent", "unknown", "stopped", "transitioning"] {
                states[1] = state;
                assert!(!ready(states, required(mode, false)));
            }
            states[1] = "running";
            states[0] = "absent";
            assert!(ready(states, required(mode, false)));
        }
    }
}
