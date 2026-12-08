//! Exercise the actual Objective-C serializer without Bluetooth hardware.
#![cfg(target_os = "macos")]

#[test]
fn native_device_flags_serialize_as_json_booleans() {
    let directory = std::env::temp_dir().join(format!("sonyctl-json-test-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let binary = directory.join("macos-json");
    let status = std::process::Command::new("xcrun")
        .args([
            "clang",
            "-fobjc-arc",
            "-framework",
            "Foundation",
            "-framework",
            "IOBluetooth",
        ])
        .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/macos_json.m"))
        .arg("-o")
        .arg(&binary)
        .status()
        .unwrap();
    assert!(status.success());
    let output = std::process::Command::new(&binary).output().unwrap();
    std::fs::remove_dir_all(&directory).unwrap();
    assert!(output.status.success());
    let records: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    for (index, expected) in [true, false].into_iter().enumerate() {
        assert_eq!(records[index]["connected"].as_bool(), Some(expected));
        assert_eq!(records[index]["audio"].as_bool(), Some(expected));
    }
    assert_eq!(records[0]["address"], "AA:BB:CC:DD:EE:FF");
    assert_eq!(records[1]["name"], "Headset");
}
