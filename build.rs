//! Gives the program its file icon (drawn by the same code as the tray icon) and its application manifest
//! (no elevation, DPI awareness, UTF-8).

#[allow(dead_code)]
#[path = "src/icon.rs"]
mod icon;

use std::path::{Path, PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/icon.rs");
    println!("cargo:rerun-if-changed=mecapad.exe.manifest");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let root = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let manifest = root.join("mecapad.exe.manifest");
    let ico = out.join("mecapad.ico");
    let rc = out.join("mecapad.rc");
    let quoted = |p: &Path| p.display().to_string().replace('\\', "\\\\");
    let written = std::fs::write(&ico, icon::ico_file(&[16, 20, 24, 32, 40, 48, 64, 128], icon::GREEN)).is_ok()
        && std::fs::write(&rc, format!("1 ICON \"{}\"\n1 24 \"{}\"\n", quoted(&ico), quoted(&manifest))).is_ok();
    if written && embed_resource::compile(&rc, embed_resource::NONE).manifest_optional().is_ok() {
        return;
    }
    // no resource compiler on this machine: the program still gets its manifest, only the file icon is missing
    println!("cargo:warning=resource compiler not available: mecapad.exe is built without its file icon");
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
        println!("cargo:rustc-link-arg-bins=/MANIFESTINPUT:{}", manifest.display());
    }
}
