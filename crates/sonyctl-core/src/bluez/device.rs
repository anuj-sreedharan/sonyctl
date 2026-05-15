use std::collections::HashMap;

use zbus::Connection;
use zvariant::OwnedValue;

use crate::error::Result;
use crate::model::HeadsetSnapshot;

use super::proxies::Device1Proxy;

/// Populate Device1 fields from a property bag (typed `OwnedValue` map).
pub fn populate(snap: &mut HeadsetSnapshot, props: &HashMap<String, OwnedValue>) {
    snap.address = string(props, "Address");
    snap.name = string(props, "Name");
    snap.alias = string(props, "Alias");
    snap.icon = string(props, "Icon");
    snap.modalias = string(props, "Modalias");
    snap.connected = bool_(props, "Connected");
    snap.paired = bool_(props, "Paired");
    snap.trusted = bool_(props, "Trusted");
    snap.wake_allowed = bool_(props, "WakeAllowed");
    if let Some(v) = props.get("UUIDs") {
        if let Ok(arr) = <Vec<String>>::try_from(v.clone()) {
            snap.uuids = arr;
        }
    }
}

fn string(map: &HashMap<String, OwnedValue>, key: &str) -> Option<String> {
    map.get(key).and_then(|v| String::try_from(v.clone()).ok())
}

fn bool_(map: &HashMap<String, OwnedValue>, key: &str) -> Option<bool> {
    map.get(key).and_then(|v| bool::try_from(v.clone()).ok())
}

/// Issue `org.bluez.Device1.Connect`. Returns once BlueZ accepts the request
/// (which is not the same as the headset being audible — the BR/EDR link
/// handshake is asynchronous).
pub async fn connect(connection: &Connection, device_path: &str) -> Result<()> {
    let proxy = Device1Proxy::builder(connection)
        .path(device_path.to_string())?
        .build()
        .await?;
    proxy.connect().await?;
    Ok(())
}

/// Issue `org.bluez.Device1.Disconnect`.
pub async fn disconnect(connection: &Connection, device_path: &str) -> Result<()> {
    let proxy = Device1Proxy::builder(connection)
        .path(device_path.to_string())?
        .build()
        .await?;
    proxy.disconnect().await?;
    Ok(())
}
