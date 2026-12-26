#![cfg_attr(not(test), windows_subsystem = "windows")]
include!("application.rs");
mod guard;
#[cfg(test)]
mod tests;
fn main() -> Result<(), Box<dyn std::error::Error>> {
    if std::env::args().nth(1).as_deref() == Some("--output-engine") {
        return Ok(engine::serve()?);
    }
    if std::env::args().nth(1).as_deref() == Some("--visibility-guard") {
        let result = guard::run(Some(
            std::env::args().nth(2).ok_or("No selection")?.parse()?,
        ));
        if let Err(e) = &result {
            use std::io::Write;
            let code = match e.to_string().as_str() {
                "Use normal HidHide cloaking mode" => "MODE",
                "HidHide recovery pending" => "RECOVERY",
                "Source missing" | "Ambiguous source" => "SOURCE",
                _ => "FAILED",
            };
            let _ = writeln!(std::io::stdout(), "{code}");
        }
        return Ok(result?);
    }
    if !native::administrator_start()? {
        return Ok(());
    }
    use cpui_desktop::{Acquired, SingleInstance};
    let instance =
        match SingleInstance::acquire_with("Polygon.Desktop", std::iter::empty::<String>())? {
            Acquired::Held(i) => i,
            Acquired::Forwarded => return Ok(()),
        };
    let mut app = Polygon::new(storage::directory());
    if app
        .dir
        .as_ref()
        .is_some_and(|d| d.join("visibility.json").exists())
        && guard::run(None).is_err()
    {
        app.error =
            "HidHide recovery pending. Check the physical controller in HidHide Client.".into();
    }
    app.offer_preset();
    app.welcome = !app.lib.onboarded
        && app
            .dir
            .as_ref()
            .is_some_and(|d| !d.join("library.json").exists());
    if !app.welcome {
        app.resume_saved();
    }
    app.shell.instance = Some(instance);
    app.shell.startup = native::startup();
    app.shell.geometry = shell::Geometry::load(app.dir.clone());
    let options = Options::new("Polygon")
        .size(1100, 730)
        .min_size(940, 610)
        .centered()
        .icon(mark(64))
        .appearance(Appearance::Dark)
        .theme(controls(app.lib.high_contrast));
    let options = app
        .shell
        .geometry
        .apply(options)
        .visible(app.welcome || !app.lib.start_hidden);
    cpui::run(options, app)?;
    Ok(())
}
