use std::{env, path::PathBuf, process::Command};
fn main() {
    println!("cargo:rerun-if-changed=../assets");
    println!("cargo:rerun-if-changed=icons.ps1");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let ok = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-File", "icons.ps1"])
        .arg(&out)
        .status()
        .expect("Windows PowerShell");
    assert!(ok.success(), "Failed to prepare Polygon icons");
    let rc = Command::new("rc.exe")
        .current_dir(&out)
        .args(["/nologo", "polygon.rc"])
        .status()
        .expect("Use a VS developer shell with Windows SDK rc.exe");
    assert!(rc.success(), "Resource compilation failed");
    println!(
        "cargo:rustc-link-arg-bin=polygon={}",
        out.join("polygon.res").display()
    );
}
