use std::{env, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=src/macos/bluetooth.m");
    println!("cargo:rerun-if-env-changed=MACOSX_DEPLOYMENT_TARGET");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let arch = match env::var("CARGO_CFG_TARGET_ARCH").unwrap().as_str() {
        "aarch64" => "arm64",
        "x86_64" => "x86_64",
        other => panic!("unsupported macOS architecture: {other}"),
    };
    let status = Command::new("xcrun")
        .args([
            "--sdk",
            "macosx",
            "clang",
            "-arch",
            arch,
            "-fobjc-arc",
            "-c",
        ])
        .arg(format!(
            "-mmacosx-version-min={}",
            env::var("MACOSX_DEPLOYMENT_TARGET").unwrap_or_else(|_| "11.0".into())
        ))
        .arg("src/macos/bluetooth.m")
        .arg("-o")
        .arg(out.join("bluetooth.o"))
        .status()
        .expect("install Xcode Command Line Tools with xcode-select --install");
    assert!(status.success(), "failed to compile macOS Bluetooth bridge");
    let status = Command::new("xcrun")
        .args(["ar", "crs"])
        .arg(out.join("libsonyctl_bluetooth.a"))
        .arg(out.join("bluetooth.o"))
        .status()
        .expect("failed to run ar");
    assert!(status.success(), "failed to archive macOS Bluetooth bridge");
    println!("cargo:rustc-link-search=native={}", out.display());
    println!("cargo:rustc-link-lib=static=sonyctl_bluetooth");
    println!("cargo:rustc-link-lib=framework=Foundation");
    println!("cargo:rustc-link-lib=framework=IOBluetooth");
}
