use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=icons/app.rc");
    println!("cargo:rerun-if-changed=icons/outlook-pst-viewer.ico");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let rc_path = manifest_dir.join("icons").join("app.rc");
    let obj_path = out_dir.join("app_icon.o");
    let inc_dir = manifest_dir.join("icons");

    let target_arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    let windres = match target_arch.as_str() {
        "x86_64" => "x86_64-w64-mingw32-windres",
        "x86" => "i686-w64-mingw32-windres",
        _ => "windres",
    };

    let status = Command::new(windres)
        .args([
            "-I",
            inc_dir.to_str().expect("UTF-8 icon dir"),
            "-i",
            rc_path.to_str().expect("UTF-8 rc path"),
            "-O",
            "coff",
            "-o",
            obj_path.to_str().expect("UTF-8 obj path"),
        ])
        .status()
        .unwrap_or_else(|e| panic!("Failed to invoke {windres} to embed Windows icon: {e}"));

    if !status.success() {
        panic!("{windres} failed with status {status}");
    }

    println!(
        "cargo:rustc-link-arg-bin=outlook-pst-viewer={}",
        obj_path.display()
    );
}
