use std::path::PathBuf;
use std::process::Command;

fn main() {
    // Scanned statements are read by macOS; elsewhere they are refused.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        swift();
    }
    tauri_build::build()
}

/// `scan/scan.swift` as a static library inside the app.
fn swift() {
    println!("cargo:rerun-if-changed=scan/scan.swift");
    println!("cargo:rerun-if-env-changed=MACOSX_DEPLOYMENT_TARGET");
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR"));
    let arch = match std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("aarch64") => "arm64",
        _ => "x86_64",
    };
    let target = format!(
        "{arch}-apple-macosx{}",
        std::env::var("MACOSX_DEPLOYMENT_TARGET").unwrap_or_else(|_| "11.0".into())
    );
    let status = Command::new("swiftc")
        .args(["-emit-library", "-static", "-parse-as-library", "-O"])
        .args(["-module-name", "zantoscan", "-target", &target, "-o"])
        .arg(out.join("libzantoscan.a"))
        .arg("scan/scan.swift")
        .status()
        .expect("Building zanto on a Mac needs Apple's Swift compiler (xcode-select --install).");
    assert!(status.success(), "swiftc failed");
    println!("cargo:rustc-link-search=native={}", out.display());
    println!("cargo:rustc-link-lib=static=zantoscan");
    // Where the compiler keeps the parts of the Swift runtime that are linked in.
    let info = Command::new("swiftc")
        .args(["-print-target-info", "-target", &target])
        .output()
        .expect("swiftc -print-target-info");
    let info: serde_json::Value = serde_json::from_slice(&info.stdout).expect("target info");
    let paths = info["paths"]["runtimeLibraryPaths"].as_array();
    for path in paths.into_iter().flatten().filter_map(|p| p.as_str()) {
        println!("cargo:rustc-link-search=native={path}");
    }
    println!("cargo:rustc-link-arg=-Wl,-rpath,/usr/lib/swift");
}
