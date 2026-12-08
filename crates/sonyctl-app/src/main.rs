#[cfg(any(target_os = "linux", target_os = "macos"))]
mod sound;

#[cfg(target_os = "linux")]
include!("linux.rs");

#[cfg(target_os = "macos")]
mod macos;

#[cfg(target_os = "macos")]
fn main() -> anyhow::Result<()> {
    let result = macos::run();
    if let Err(error) = &result {
        macos::show_error(&format!("{error:#}"));
    }
    result
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn main() {
    eprintln!("sonyctl-app supports Linux and macOS only");
    std::process::exit(1);
}
