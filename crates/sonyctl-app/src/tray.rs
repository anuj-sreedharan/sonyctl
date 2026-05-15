//! StatusNotifierItem tray indicator backed by `ksni`.
//!
//! On GNOME the `AppIndicator/KStatusNotifierItem Support` extension
//! surfaces this. On KDE/Plasma it is native. If neither is present the
//! service still runs (no error) but no icon is visible.

use std::sync::{Arc, Mutex};
use std::thread;

use gtk4::prelude::ApplicationExt;
use ksni::menu::{StandardItem, SubMenu};
use ksni::MenuItem;
use sonyctl_core::{HeadsetSnapshot, ProfileKind};

use crate::ui::icons;
use crate::{Control, SnapshotRx};

/// Returned to `main`; dropping it shuts the tray down.
pub struct TrayHandle {
    _join: thread::JoinHandle<()>,
    _pump: thread::JoinHandle<()>,
}

pub fn start(snap_rx: SnapshotRx, control: Control) -> TrayHandle {
    let initial = snap_rx.borrow().clone();
    let state: Arc<Mutex<HeadsetSnapshot>> = Arc::new(Mutex::new(initial));

    let tray = HeadsetTray {
        state: state.clone(),
        control: control.clone(),
    };

    let service = ksni::TrayService::new(tray);
    let handle = service.handle();

    // Pump snapshots into the tray's Arc<Mutex<>> and re-render on each
    // change. Runs on a dedicated thread with a current-thread tokio
    // runtime; cheap because it only services the watch receiver.
    let pump = {
        let push_state = state.clone();
        let mut rx = snap_rx;
        thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("tray runtime");
            rt.block_on(async move {
                while rx.changed().await.is_ok() {
                    *push_state.lock().expect("tray mutex") = rx.borrow().clone();
                    // Empty-mutation update — just ask ksni to re-render
                    // with our `Tray` accessor methods (which read the
                    // shared Mutex on demand).
                    handle.update(|_t: &mut HeadsetTray| {});
                }
            });
        })
    };

    let join = thread::spawn(move || {
        if let Err(e) = service.run() {
            tracing::warn!(error = ?e, "tray service exited");
        }
    });

    TrayHandle {
        _join: join,
        _pump: pump,
    }
}

struct HeadsetTray {
    state: Arc<Mutex<HeadsetSnapshot>>,
    control: Control,
}

impl ksni::Tray for HeadsetTray {
    fn id(&self) -> String {
        "io.sevsev9.SonyCtl".into()
    }

    fn title(&self) -> String {
        let snap = self.state.lock().expect("tray state");
        snap.label().to_string()
    }

    fn tool_tip(&self) -> ksni::ToolTip {
        let snap = self.state.lock().expect("tray state");
        ksni::ToolTip {
            icon_name: icons::battery_icon(&snap).into(),
            icon_pixmap: vec![],
            title: snap.label().to_string(),
            description: icons::tray_tooltip(&snap),
        }
    }

    fn icon_name(&self) -> String {
        let snap = self.state.lock().expect("tray state");
        icons::battery_icon(&snap).into()
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        let snap = self.state.lock().expect("tray state").clone();
        let connected = snap.connected.unwrap_or(false);

        let connect_item = StandardItem {
            label: "Connect".into(),
            enabled: !connected,
            activate: Box::new(|t: &mut Self| t.control.connect()),
            ..Default::default()
        };
        let disconnect_item = StandardItem {
            label: "Disconnect".into(),
            enabled: connected,
            activate: Box::new(|t: &mut Self| t.control.disconnect()),
            ..Default::default()
        };

        // Profile submenu, sorted with HFP first then A2DP.
        let mut profile_children: Vec<MenuItem<Self>> = Vec::new();
        let mut profiles = snap.available_profiles.clone();
        profiles.sort_by_key(|p| match p.kind {
            ProfileKind::HeadsetHeadUnit => 0,
            ProfileKind::A2dpSink => 1,
            ProfileKind::Other => 2,
            ProfileKind::Off => 3,
        });
        for p in profiles.into_iter().filter(|p| p.available) {
            let name = p.name.clone();
            let label = if p.description.is_empty() {
                p.name.clone()
            } else {
                format!("{} — {}", p.name, p.description)
            };
            profile_children.push(MenuItem::Standard(StandardItem {
                label,
                activate: Box::new(move |t: &mut Self| t.control.set_profile(name.clone())),
                ..Default::default()
            }));
        }
        let profile_menu = MenuItem::SubMenu(SubMenu {
            label: "Audio profile".into(),
            submenu: profile_children,
            ..Default::default()
        });

        let label_battery = match &snap.battery {
            Some(b) => format!("Battery: {}%", b.percent),
            None => "Battery: —".into(),
        };

        vec![
            MenuItem::Standard(StandardItem {
                label: label_battery,
                enabled: false,
                ..Default::default()
            }),
            MenuItem::Separator,
            MenuItem::Standard(connect_item),
            MenuItem::Standard(disconnect_item),
            profile_menu,
            MenuItem::Separator,
            MenuItem::Standard(StandardItem {
                label: "Quit".into(),
                activate: Box::new(|_t: &mut Self| {
                    if let Some(app) = gtk4::gio::Application::default() {
                        app.quit();
                    }
                }),
                ..Default::default()
            }),
        ]
    }
}
