use super::*;
use std::{
    io::{BufRead, BufReader, Write},
    os::windows::process::CommandExt,
    process::{ChildStdin, Command, Stdio},
    thread::JoinHandle,
    time::Duration,
};

const VERSION: &str = env!("CARGO_PKG_VERSION");
const CHECK: &str = include_str!("check-release.ps1");
const INSTALL: &str = include_str!("install-release.ps1");
#[derive(Debug)]
struct Release {
    tag: String,
    file: String,
    hash: String,
}
fn version(tag: &str) -> Option<[u32; 3]> {
    let mut parts = tag.strip_prefix('v').unwrap_or(tag).split('.');
    let mut result = [0; 3];
    for part in &mut result {
        let s = parts.next()?;
        if !s.bytes().all(|c| c.is_ascii_digit())
            || s.len() > 9
            || (s.len() > 1 && s.starts_with('0'))
        {
            return None;
        }
        *part = s.parse().ok()?;
    }
    parts.next().is_none().then_some(result)
}
type Result<T> = std::result::Result<T, &'static str>;
fn parse(line: &str) -> Result<Release> {
    if line == "none" {
        return Err("No stable release has been published yet.");
    }
    let mut fields = line.split_ascii_whitespace();
    let tag = fields.next().ok_or("No response from GitHub.")?;
    if version(tag).ok_or("Unsupported release tag.")?
        <= version(VERSION).ok_or("Invalid local version.")?
    {
        return Err("You’re up to date.");
    }
    let file = fields.next().unwrap_or_default();
    let hash = fields.next().unwrap_or_default();
    if !matches!(
        file,
        "Polygon-Windows-x64.zip" | "Polygon-Windows-x64-preview.zip" | "polygon.exe"
    ) || hash.len() != 64
        || !hash.bytes().all(|b| b.is_ascii_hexdigit())
        || fields.next().is_some()
    {
        return Err("New release available without a verified Windows x64 package.");
    }
    Ok(Release {
        tag: tag.into(),
        file: file.into(),
        hash: hash.into(),
    })
}
enum Step {
    Available(Release),
    Ready(ChildStdin),
}
#[derive(Default)]
pub(super) struct Updater {
    job: Option<JoinHandle<Result<Step>>>,
    step: Option<Step>,
    message: String,
}
fn run(release: Option<Release>) -> Result<Step> {
    let mut command = Command::new(r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe");
    let installing = release.is_some();
    if let Some(r) = release {
        let exe = std::env::current_exe().map_err(|_| "Application path unavailable.")?;
        if exe.file_name().and_then(|x| x.to_str()) != Some("polygon.exe") {
            return Err("Use the standard polygon.exe build.");
        }
        command
            .env("POLYGON_EXE", exe)
            .env("POLYGON_PARENT", std::process::id().to_string())
            .env("POLYGON_TAG", r.tag)
            .env("POLYGON_ASSET", r.file)
            .env("POLYGON_HASH", r.hash);
    }
    let mut child = command
        .creation_flags(0x08000000)
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            if installing { INSTALL } else { CHECK },
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "Could not start Windows PowerShell.")?;
    let mut line = String::new();
    BufReader::new(child.stdout.take().ok_or("No update response.")?)
        .read_line(&mut line)
        .map_err(|_| "Could not read the update response.")?;
    if installing && line.trim() == "ready" {
        return Ok(Step::Ready(
            child.stdin.take().ok_or("Restart unavailable.")?,
        ));
    }
    drop(child.stdin.take());
    match child.wait().ok().and_then(|s| s.code()) {
        Some(0) if !installing => parse(line.trim()).map(Step::Available),
        Some(3) => Err("Unsupported GitHub release tag."),
        Some(4) => Err("Local installation has changed. Update cancelled."),
        Some(5) => Err("Package verification failed. Update cancelled."),
        Some(6) => Err("Windows could not verify the release signature or publisher."),
        _ if installing => Err("Download failed. Check connectivity and folder permissions."),
        _ => Err("GitHub unavailable. Check your connection or retry later."),
    }
}
impl Updater {
    pub(super) fn render(&mut self, ui: &mut Ui<'_>, blocked: bool) {
        if self.job.as_ref().is_some_and(|j| j.is_finished())
            && let Some(job) = self.job.take()
        {
            match job.join().unwrap_or(Err("Update check interrupted.")) {
                Ok(s) => {
                    self.message = match &s {
                        Step::Available(r) => format!("{} available", r.tag),
                        Step::Ready(_) => "Verified · ready to restart".into(),
                    };
                    self.step = Some(s);
                }
                Err(e) => self.message = e.into(),
            }
        }
        let waiting = self.job.is_some();
        if waiting {
            ui.request_repaint_after(Duration::from_millis(200));
        }
        let upgrading = self.step.is_some();
        ui.row()
            .w_fill()
            .items_center()
            .justify_between()
            .children(|ui| {
                ui.column().gap(4).children(|ui| {
                    title(ui, concat!("Polygon  ", env!("CARGO_PKG_VERSION")));
                    small(ui, "Windows x64");
                });
                if ui
                    .button(match &self.step {
                        None => "Check for updates",
                        Some(Step::Available(_)) => "Download update",
                        Some(Step::Ready(_)) => "Install and restart",
                    })
                    .primary()
                    .disabled(waiting || upgrading && blocked)
                    .clicked()
                {
                    match self.step.take() {
                        Some(Step::Ready(mut pipe)) => {
                            if pipe.write_all(b"install\n").is_ok() {
                                ui.quit();
                            } else {
                                self.message = "Installer exited. Check again.".into();
                            }
                        }
                        other => {
                            let release = match other {
                                Some(Step::Available(r)) => Some(r),
                                _ => None,
                            };
                            self.message = if release.is_some() {
                                "Downloading and verifying…"
                            } else {
                                "Checking GitHub…"
                            }
                            .into();
                            match std::thread::Builder::new()
                                .name("update".into())
                                .spawn(move || run(release))
                            {
                                Ok(j) => self.job = Some(j),
                                Err(_) => self.message = "Could not start update check.".into(),
                            }
                            ui.waker().wake();
                        }
                    }
                }
            });
        if !self.message.is_empty() {
            small(ui, &self.message);
        }
        if upgrading && blocked {
            small(
                ui,
                "Save edits, stop output and finish setup before updating.",
            );
        }
        if self.step.is_some() && ui.button("Cancel update").link().clicked() {
            self.step = None;
            self.message.clear();
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn release_validation() {
        let hash = "a".repeat(64);
        assert!(version("v0.10.0") > version("0.2.9"));
        assert!(parse(&format!("v0.2.0 Polygon-Windows-x64-preview.zip {hash}")).is_ok());
        for invalid in [
            "none",
            "v0.1.0",
            "0.0.9",
            "1.1.0-alpha",
            "v1.2",
            "1.2.3.4",
            "v1.2.3 bad.exe",
            "1.2.3 polygon.exe deadbeef",
            "v01.0.0",
        ] {
            assert!(parse(invalid).is_err());
        }
        assert!(parse(&format!("v2.0.0 ../polygon.exe {hash}")).is_err());
    }
    #[test]
    #[ignore = "read-only network check for the public Polygon release"]
    fn live_release_check() {
        match run(None) {
            Ok(Step::Available(r)) => println!("{}", r.tag),
            Err(e) => {
                println!("{e}");
                assert!(
                    e.contains("published")
                        || e.contains("up to date")
                        || e.contains("New release")
                );
            }
            _ => panic!(),
        }
    }
}
