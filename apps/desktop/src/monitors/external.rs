//! Local user-assigned external device tags for monitor input ports
//! (e.g. Nintendo Switch 2 on HDMI 1, PlayStation 5 on HDMI 2).
use crate::ui;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{OnceLock, RwLock},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DeviceIcon {
    Switch2,
    Switch,
    PlayStation,
    Xbox,
    Handheld,
    AppleTv,
    Laptop,
    Hdmi,
}

impl DeviceIcon {
    pub const ALL: [Self; 8] = [
        Self::Switch2,
        Self::Switch,
        Self::PlayStation,
        Self::Xbox,
        Self::Handheld,
        Self::AppleTv,
        Self::Laptop,
        Self::Hdmi,
    ];

    pub const fn key(self) -> &'static str {
        match self {
            Self::Switch2 => "switch2",
            Self::Switch => "switch",
            Self::PlayStation => "playstation",
            Self::Xbox => "xbox",
            Self::Handheld => "handheld",
            Self::AppleTv => "apple_tv",
            Self::Laptop => "laptop",
            Self::Hdmi => "hdmi",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "switch2" => Some(Self::Switch2),
            "switch" => Some(Self::Switch),
            "playstation" => Some(Self::PlayStation),
            "xbox" => Some(Self::Xbox),
            "handheld" => Some(Self::Handheld),
            "apple_tv" => Some(Self::AppleTv),
            "laptop" => Some(Self::Laptop),
            "hdmi" => Some(Self::Hdmi),
            _ => None,
        }
    }

    pub const fn default_label(self) -> &'static str {
        match self {
            Self::Switch2 => "Nintendo Switch 2",
            Self::Switch => "Nintendo Switch",
            Self::PlayStation => "PlayStation 5",
            Self::Xbox => "Xbox",
            Self::Handheld => "Handheld PC",
            Self::AppleTv => "Apple TV",
            Self::Laptop => "Laptop",
            Self::Hdmi => "HDMI Device",
        }
    }

    pub const fn svg(self) -> &'static str {
        match self {
            Self::Switch2 => ui::EXT_SWITCH2,
            Self::Switch => ui::EXT_SWITCH,
            Self::PlayStation => ui::EXT_PLAYSTATION,
            Self::Xbox => ui::EXT_XBOX,
            Self::Handheld => ui::EXT_HANDHELD,
            Self::AppleTv => ui::EXT_TV,
            Self::Laptop => ui::EXT_LAPTOP,
            Self::Hdmi => ui::EXT_HDMI,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExternalDevice {
    pub display_id: String,
    pub port: u16,
    pub icon: DeviceIcon,
    pub label: String,
}

type StoreMap = BTreeMap<(String, u16), (DeviceIcon, String)>;

fn storage_path() -> Option<PathBuf> {
    Some(
        dirs::config_dir()?
            .join("rikka")
            .join("external_inputs.json"),
    )
}

fn load_from_str(raw: &str) -> StoreMap {
    let mut map = StoreMap::new();
    let Ok(Value::Array(items)) = serde_json::from_str::<Value>(raw) else {
        return map;
    };
    for item in items {
        let Some(display_id) = item.get("display_id").and_then(Value::as_str) else {
            continue;
        };
        let Some(port) = item
            .get("port")
            .and_then(Value::as_u64)
            .and_then(|n| u16::try_from(n).ok())
            .filter(|n| (1..=255).contains(n))
        else {
            continue;
        };
        let Some(icon) = item
            .get("icon")
            .and_then(Value::as_str)
            .and_then(DeviceIcon::from_key)
        else {
            continue;
        };
        let label = item
            .get("label")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty() && s.len() <= 48)
            .unwrap_or_else(|| icon.default_label())
            .to_owned();
        map.insert((display_id.to_owned(), port), (icon, label));
    }
    map
}

fn serialize_map(map: &StoreMap) -> String {
    let items: Vec<Value> = map
        .iter()
        .map(|((display_id, port), (icon, label))| {
            json!({
                "display_id": display_id,
                "port": port,
                "icon": icon.key(),
                "label": label,
            })
        })
        .collect();
    serde_json::to_string_pretty(&items).unwrap_or_else(|_| "[]".into())
}

fn store() -> &'static RwLock<StoreMap> {
    static STORE: OnceLock<RwLock<StoreMap>> = OnceLock::new();
    STORE.get_or_init(|| {
        let loaded = storage_path()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .map(|raw| load_from_str(&raw))
            .unwrap_or_default();
        RwLock::new(loaded)
    })
}

fn persist(map: &StoreMap) {
    if let Some(path) = storage_path() {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(path, serialize_map(map));
    }
}

pub fn set(display_id: String, port: u16, icon: DeviceIcon, label: Option<String>) {
    if !(1..=255).contains(&port) {
        return;
    }
    let clean = label
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| icon.default_label())
        .chars()
        .take(48)
        .collect();
    if let Ok(mut guard) = store().write() {
        guard.insert((display_id, port), (icon, clean));
        persist(&guard);
    }
}

pub fn clear(display_id: &str, port: u16) {
    if let Ok(mut guard) = store().write()
        && guard.remove(&(display_id.to_owned(), port)).is_some()
    {
        persist(&guard);
    }
}

pub fn get(display_id: &str, port: u16) -> Option<ExternalDevice> {
    let guard = store().read().ok()?;
    let (icon, label) = guard.get(&(display_id.to_owned(), port))?;
    Some(ExternalDevice {
        display_id: display_id.to_owned(),
        port,
        icon: *icon,
        label: label.clone(),
    })
}

pub fn for_display(display_id: &str) -> Vec<ExternalDevice> {
    let Ok(guard) = store().read() else {
        return Vec::new();
    };
    guard
        .iter()
        .filter(|((id, _), _)| id == display_id)
        .map(|((id, port), (icon, label))| ExternalDevice {
            display_id: id.clone(),
            port: *port,
            icon: *icon,
            label: label.clone(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn external_device_round_trip_serialization() {
        let mut map = StoreMap::new();
        map.insert(
            ("TCL-1".into(), 17),
            (DeviceIcon::Switch2, "Nintendo Switch 2".into()),
        );
        map.insert(
            ("TCL-1".into(), 18),
            (DeviceIcon::PlayStation, "PlayStation 5".into()),
        );
        let raw = serialize_map(&map);
        let parsed = load_from_str(&raw);
        assert_eq!(parsed, map);
    }
}
