use std::{env, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=src/macos.m");
    println!("cargo:rerun-if-changed=src/macos_icons.h");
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
            "clang",
            "-arch",
            arch,
            "-fobjc-arc",
            "-c",
            "src/macos.m",
            "-o",
        ])
        .arg(out.join("macos.o"))
        .arg(format!(
            "-mmacosx-version-min={}",
            env::var("MACOSX_DEPLOYMENT_TARGET").unwrap_or_else(|_| "11.0".into())
        ))
        .status()
        .expect("install Xcode Command Line Tools with xcode-select --install");
    assert!(status.success(), "failed to compile the AppKit interface");
    assert!(Command::new("ar")
        .arg("crs")
        .arg(out.join("libsonyctl_app.a"))
        .arg(out.join("macos.o"))
        .status()
        .unwrap()
        .success());
    println!("cargo:rustc-link-search=native={}", out.display());
    println!("cargo:rustc-link-lib=static=sonyctl_app");
    println!("cargo:rustc-link-lib=framework=AppKit");
}
