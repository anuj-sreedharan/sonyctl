//! Native paired-device discovery and control, with optional macOS battery data.
pub(super) mod power;

use std::{
    ffi::{CStr, CString},
    os::raw::{c_char, c_int},
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

use crate::{error::validate_mac, BatteryReading, BatterySource, Error, HeadsetSnapshot, Result};
use serde::Deserialize;
use serde_json::Value;

extern "C" {
    fn sonyctl_devices() -> *mut c_char;
    fn sonyctl_free(value: *mut c_char);
    fn sonyctl_connection(address: *const c_char, connect: c_int) -> c_int;
}

static NATIVE_BUSY: AtomicBool = AtomicBool::new(false);
const NATIVE_TIMEOUT: Duration = Duration::from_secs(8);

struct NativeGuard(&'static AtomicBool);

impl Drop for NativeGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

fn native_error(message: impl Into<String>) -> Error {
    Error::Subprocess {
        cmd: "IOBluetooth".into(),
        message: message.into(),
    }
}

/// IOBluetooth can hang while waiting for permissions or the system Bluetooth
/// service. A detached worker lets the runtime shut down after a timeout. Keep
/// at most one native call outstanding, including calls whose caller timed out.
async fn native_call<T: Send + 'static>(
    busy: &'static AtomicBool,
    timeout: Duration,
    operation: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T> {
    busy.compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
        .map_err(|_| native_error("a previous Bluetooth operation is still pending; check Bluetooth permissions in System Settings > Privacy & Security and the Bluetooth service, then retry"))?;
    let guard = NativeGuard(busy);
    let (tx, rx) = tokio::sync::oneshot::channel();
    std::thread::Builder::new()
        .name("sonyctl-bluetooth".into())
        .spawn(move || {
            let result = operation();
            drop(guard);
            let _ = tx.send(result);
        })
        .map_err(Error::Io)?;
    tokio::time::timeout(timeout, rx).await
        .map_err(|_| native_error("Bluetooth operation timed out; check Bluetooth permissions in System Settings > Privacy & Security and the Bluetooth service. A pending connection request may still complete"))?
        .map_err(|_| native_error("Bluetooth worker terminated unexpectedly"))?
}

#[derive(Deserialize)]
struct NativeDevice {
    address: String,
    name: String,
    connected: bool,
    audio: bool,
}

fn native_devices() -> Result<Vec<HeadsetSnapshot>> {
    // The bridge returns an owned NUL-terminated allocation, valid until freed.
    let data = unsafe {
        let ptr = sonyctl_devices();
        if ptr.is_null() {
            return Err(Error::Subprocess {
                cmd: "IOBluetooth".into(),
                message: "could not enumerate paired devices".into(),
            });
        }
        let bytes = CStr::from_ptr(ptr).to_bytes().to_vec();
        sonyctl_free(ptr);
        bytes
    };
    let devices: Vec<NativeDevice> = serde_json::from_slice(&data)?;
    Ok(devices
        .into_iter()
        .filter(|d| d.audio || sony_name(&d.name))
        .map(|d| {
            let mut snap = HeadsetSnapshot::new(format!("macos://{}", d.address));
            snap.address = Some(d.address.to_ascii_uppercase());
            snap.name = Some(d.name);
            snap.connected = Some(d.connected);
            snap.paired = Some(true);
            snap
        })
        .collect())
}

pub async fn list_devices() -> Result<Vec<HeadsetSnapshot>> {
    native_call(&NATIVE_BUSY, NATIVE_TIMEOUT, native_devices).await
}

#[derive(Debug, Clone)]
pub struct DeviceCandidate {
    pub mac: String,
    pub name: Option<String>,
}

fn sony_name(name: &str) -> bool {
    name.starts_with("WH-") || name.starts_with("WF-") || name.starts_with("LinkBuds")
}

pub async fn find_default_sony_device() -> Result<Option<DeviceCandidate>> {
    let mut devices = list_devices().await?;
    devices.retain(|d| d.name.as_deref().is_some_and(sony_name));
    devices.sort_by_key(|d| {
        (
            !d.name
                .as_deref()
                .unwrap_or_default()
                .starts_with("WH-1000XM"),
            d.connected != Some(true),
            d.address.clone(),
        )
    });
    Ok(devices
        .into_iter()
        .next()
        .and_then(|d| d.address.map(|mac| DeviceCandidate { mac, name: d.name })))
}

pub(crate) async fn connection(mac: &str, connect: bool) -> Result<()> {
    validate_mac(mac)?;
    let address = CString::new(mac).map_err(|_| Error::InvalidMac(mac.into()))?;
    let code = native_call(&NATIVE_BUSY, NATIVE_TIMEOUT, move || {
        // CString remains live throughout the synchronous IOBluetooth call.
        Ok(unsafe { sonyctl_connection(address.as_ptr(), i32::from(connect)) })
    })
    .await?;
    if code == 0 {
        Ok(())
    } else {
        Err(Error::Subprocess { cmd: "IOBluetooth".into(), message: format!("{} failed (IOReturn 0x{:08x}); pair the headset in System Settings and allow Bluetooth access", if connect { "connect" } else { "disconnect" }, code as u32) })
    }
}

pub(crate) async fn battery(
    mac: &str,
    unique_name: Option<&str>,
) -> Result<Option<BatteryReading>> {
    let profiler = profiler_battery(mac).await;
    if matches!(profiler, Ok(Some(_))) {
        return profiler;
    }
    if let Some(name) = unique_name {
        if let Some(reading) = power::battery(name).await? {
            return Ok(Some(reading));
        }
    }
    profiler
}

async fn profiler_battery(mac: &str) -> Result<Option<BatteryReading>> {
    let output = tokio::time::timeout(
        Duration::from_secs(15),
        tokio::process::Command::new("/usr/sbin/system_profiler")
            .args(["SPBluetoothDataType", "-json"])
            .env("LC_ALL", "C")
            .kill_on_drop(true)
            .output(),
    )
    .await
    .map_err(|_| Error::Subprocess {
        cmd: "system_profiler".into(),
        message: "Bluetooth query timed out after 15 seconds".into(),
    })??;
    if !output.status.success() {
        return Err(Error::Subprocess {
            cmd: "system_profiler".into(),
            message: String::from_utf8_lossy(&output.stderr).trim().into(),
        });
    }
    let json = serde_json::from_slice(&output.stdout)?;
    Ok(find_battery(&json, mac).map(|percent| BatteryReading {
        percent,
        source: BatterySource::MacOSSystemProfiler,
        approximate: false,
    }))
}

fn percentage(value: &Value) -> Option<u8> {
    let number = if let Some(s) = value.as_str() {
        s.trim().trim_end_matches('%').trim().parse::<u8>().ok()?
    } else {
        u8::try_from(value.as_u64()?).ok()?
    };
    (number <= 100).then_some(number)
}

fn find_battery(value: &Value, mac: &str) -> Option<u8> {
    match value {
        Value::Object(map) => {
            if map
                .get("device_address")
                .and_then(Value::as_str)
                .is_some_and(|address| address.replace('-', ":").eq_ignore_ascii_case(mac))
            {
                // Do not combine earbud/case values into an invented headset percentage.
                return ["device_batteryLevelMain", "device_batteryLevel"]
                    .iter()
                    .find_map(|key| map.get(*key).and_then(percentage));
            }
            map.values().find_map(|value| find_battery(value, mac))
        }
        Value::Array(values) => values.iter().find_map(|value| find_battery(value, mac)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[tokio::test]
    async fn native_timeout_is_bounded_single_flight_and_recovers() {
        static BUSY: AtomicBool = AtomicBool::new(false);
        let (release, wait) = std::sync::mpsc::channel();
        let result = tokio::time::timeout(
            Duration::from_secs(1),
            native_call(&BUSY, Duration::from_millis(10), move || {
                wait.recv().unwrap();
                Ok(())
            }),
        )
        .await
        .expect("blocked native work must not block the async runtime");
        assert!(result.unwrap_err().to_string().contains("timed out"));
        let busy = native_call(&BUSY, Duration::from_secs(1), || Ok(())).await;
        assert!(busy.unwrap_err().to_string().contains("still pending"));
        release.send(()).unwrap();
        tokio::time::timeout(Duration::from_secs(1), async {
            while BUSY.load(Ordering::Acquire) {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        assert_eq!(
            native_call(&BUSY, Duration::from_secs(1), || Ok(42))
                .await
                .unwrap(),
            42
        );
    }

    #[tokio::test]
    async fn native_panic_releases_single_flight_slot() {
        static BUSY: AtomicBool = AtomicBool::new(false);
        let result = native_call::<()>(&BUSY, Duration::from_secs(1), || {
            panic!("simulated native worker panic")
        })
        .await;
        assert!(result
            .unwrap_err()
            .to_string()
            .contains("terminated unexpectedly"));
        assert!(!BUSY.load(Ordering::Acquire));
    }

    #[test]
    fn timed_out_native_worker_does_not_hold_runtime_shutdown() {
        static BUSY: AtomicBool = AtomicBool::new(false);
        let (release, wait) = std::sync::mpsc::channel();
        let (finished, done) = std::sync::mpsc::channel();
        let runtime_thread = std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_time()
                .build()
                .unwrap();
            let result =
                runtime.block_on(native_call(&BUSY, Duration::from_millis(10), move || {
                    wait.recv().unwrap();
                    Ok(())
                }));
            drop(runtime);
            finished.send(result.is_err()).unwrap();
        });
        let result = done.recv_timeout(Duration::from_secs(1));
        // Release even on failure so a regression cannot hang the test process.
        release.send(()).unwrap();
        runtime_thread.join().unwrap();
        assert_eq!(result, Ok(true));
    }

    #[test]
    fn battery_is_matched_by_address_not_display_name() {
        let json = json!({"SPBluetoothDataType": [{"device_connected": [
            {"WH-1000XM5": {"device_address": "AA-BB-CC-DD-EE-01", "device_batteryLevelMain": "20%"}},
            {"WH-1000XM5": {"device_address": "aa-bb-cc-dd-ee-02", "device_batteryLevelMain": " 85 % "}}
        ]}]});
        assert_eq!(find_battery(&json, "AA:BB:CC:DD:EE:02"), Some(85));
        assert_eq!(find_battery(&json, "AA:BB:CC:DD:EE:03"), None);
    }

    #[test]
    fn percentages_are_strictly_bounded() {
        for invalid in [
            json!(101),
            json!(-1),
            json!(1.5),
            json!("unknown"),
            json!("300%"),
            Value::Null,
        ] {
            assert_eq!(percentage(&invalid), None);
        }
        assert_eq!(percentage(&json!(0)), Some(0));
        assert_eq!(percentage(&json!("100%")), Some(100));
    }

    #[test]
    fn separate_earbud_values_are_not_reported_as_headset_battery() {
        let json = json!({"device_address":"AA:BB:CC:DD:EE:FF", "device_batteryLevelLeft":"50%", "device_batteryLevelCase":"75%"});
        assert_eq!(find_battery(&json, "AA:BB:CC:DD:EE:FF"), None);
    }
}
