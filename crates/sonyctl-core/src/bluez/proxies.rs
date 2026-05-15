//! `#[zbus::proxy]` traits for the BlueZ interfaces we use.

use std::collections::HashMap;

use zbus::proxy;
use zbus::zvariant::OwnedObjectPath;
use zvariant::OwnedValue;

/// Per-interface property map: `interface_name -> property_name -> value`.
pub type InterfaceProps = HashMap<String, HashMap<String, OwnedValue>>;

/// `ObjectManager.GetManagedObjects` reply: every D-Bus path the service
/// owns, mapped to its `InterfaceProps`.
pub type ManagedObjects = HashMap<OwnedObjectPath, InterfaceProps>;

#[proxy(
    interface = "org.freedesktop.DBus.ObjectManager",
    default_service = "org.bluez",
    default_path = "/"
)]
pub trait ObjectManager {
    fn get_managed_objects(&self) -> zbus::Result<ManagedObjects>;

    #[zbus(signal)]
    fn interfaces_added(
        &self,
        path: OwnedObjectPath,
        ifaces: InterfaceProps,
    ) -> zbus::Result<()>;

    #[zbus(signal)]
    fn interfaces_removed(
        &self,
        path: OwnedObjectPath,
        ifaces: Vec<String>,
    ) -> zbus::Result<()>;
}

#[proxy(interface = "org.bluez.Device1", default_service = "org.bluez")]
pub trait Device1 {
    fn connect(&self) -> zbus::Result<()>;
    fn disconnect(&self) -> zbus::Result<()>;
    fn connect_profile(&self, uuid: &str) -> zbus::Result<()>;
    fn disconnect_profile(&self, uuid: &str) -> zbus::Result<()>;
    #[zbus(property)]
    fn connected(&self) -> zbus::Result<bool>;
}

#[proxy(interface = "org.bluez.Battery1", default_service = "org.bluez")]
pub trait Battery1 {
    #[zbus(property)]
    fn percentage(&self) -> zbus::Result<u8>;
}

#[proxy(
    interface = "org.bluez.Adapter1",
    default_service = "org.bluez",
    default_path = "/org/bluez/hci0"
)]
pub trait Adapter1 {
    #[zbus(property)]
    fn experimental_features(&self) -> zbus::Result<Vec<String>>;
    #[zbus(property)]
    fn address(&self) -> zbus::Result<String>;
}
