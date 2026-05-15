use serde_json::Value;
use tokio::process::Command;

use crate::error::{Error, Result};
use crate::model::{HeadsetSnapshot, Profile};

/// Stateless PipeWire probe — every call shells out to `pw-dump`.
#[derive(Default, Clone)]
pub struct PipewireProbe;

impl PipewireProbe {
    pub fn new() -> Self {
        Self
    }

    /// Read pw-dump and fill in `pipewire_profile`, `pipewire_codec`, and
    /// `available_profiles` for the device with this MAC.
    pub async fn enrich(&self, snap: &mut HeadsetSnapshot, mac: &str) {
        if let Err(e) = self.enrich_inner(snap, mac).await {
            snap.record_error("pipewire", e);
        }
    }

    async fn enrich_inner(&self, snap: &mut HeadsetSnapshot, mac: &str) -> Result<()> {
        let dump = pw_dump().await?;
        let nodes = filter_for_mac(&dump, mac);
        if let Some(card) = nodes
            .iter()
            .find(|o| {
                value_str(&o["info"]["props"]["device.api"]).as_deref() == Some("bluez5")
                    && value_str(&o["info"]["props"]["media.class"]).as_deref()
                        == Some("Audio/Device")
            })
            .or_else(|| nodes.first())
        {
            let props = &card["info"]["props"];
            snap.pipewire_profile = value_str(&props["api.bluez5.profile"])
                .or_else(|| value_str(&props["bluez5.profile"]));
            snap.pipewire_codec = value_str(&props["api.bluez5.codec"]);

            // Profiles are exposed via card "params" → EnumProfile / Profile.
            // pw-dump structures these as info.params.EnumProfile = [{...}, ...].
            if let Some(arr) = card["info"]["params"]["EnumProfile"].as_array() {
                let mut out = Vec::with_capacity(arr.len());
                for p in arr {
                    if let Some(name) = value_str(&p["name"]) {
                        let description = value_str(&p["description"]).unwrap_or_default();
                        let available = value_str(&p["available"]).as_deref() != Some("no");
                        out.push(Profile {
                            kind: Profile::classify(&name),
                            name,
                            description,
                            available,
                        });
                    }
                }
                snap.available_profiles = out;
            }
        }
        Ok(())
    }
}

fn value_str(v: &Value) -> Option<String> {
    v.as_str().map(|s| s.to_string())
}

/// Run `pw-dump` and return the parsed JSON array.
pub async fn pw_dump() -> Result<Value> {
    let output = Command::new("pw-dump").output().await.map_err(|e| {
        Error::Subprocess {
            cmd: "pw-dump".into(),
            message: e.to_string(),
        }
    })?;
    if !output.status.success() {
        return Err(Error::Subprocess {
            cmd: "pw-dump".into(),
            message: format!("exit {}", output.status),
        });
    }
    Ok(serde_json::from_slice(&output.stdout)?)
}

/// Return only the objects whose props mention this MAC (in either colon or
/// underscore form).
fn filter_for_mac(dump: &Value, mac: &str) -> Vec<Value> {
    let needle_a = mac.to_uppercase();
    let needle_b = mac.replace(':', "_");
    let mut out = Vec::new();
    let Some(arr) = dump.as_array() else {
        return out;
    };
    for obj in arr {
        let s = obj.to_string();
        if s.contains(&needle_a) || s.contains(&needle_b) {
            out.push(obj.clone());
        }
    }
    out
}
