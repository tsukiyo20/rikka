//! Declarative monitor compatibility catalog (`data/monitors.json`).
//!
//! Ships an offline-first built-in copy embedded at compile time and optionally
//! hot-syncs newer community-contributed monitor profiles from the configured
//! mirror (or GitHub raw) into a local cache so newly added monitors take effect
//! without waiting for an application release.
use serde_json::Value;
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{OnceLock, RwLock},
};

const BUILTIN_JSON: &str = include_str!("../../../../data/monitors.json");
const SCHEMA_VERSION: u64 = 1;
#[cfg(feature = "release-updates")]
const MAX_REMOTE_BYTES: usize = 256 * 1024;
#[cfg(feature = "release-updates")]
const GITHUB_RAW_URL: &str =
    "https://raw.githubusercontent.com/tsukiyolab/rikka/main/data/monitors.json";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MonitorProfile {
    pub vendor: String,
    pub product: String,
    pub display_name: String,
    pub inputs: BTreeMap<u16, String>,
    pub inactive_ddc_blocked: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MonitorCatalog {
    monitors: Vec<MonitorProfile>,
}

impl MonitorCatalog {
    pub fn parse_and_validate(raw: &str) -> Result<Self, String> {
        let root: Value = serde_json::from_str(raw).map_err(|e| format!("invalid JSON: {e}"))?;
        let version = root
            .get("schema_version")
            .and_then(Value::as_u64)
            .ok_or("missing schema_version")?;
        if version != SCHEMA_VERSION {
            return Err(format!("unsupported schema_version: {version}"));
        }
        let entries = root
            .get("monitors")
            .and_then(Value::as_array)
            .ok_or("missing monitors array")?;
        let mut monitors = Vec::with_capacity(entries.len());
        let mut seen = std::collections::BTreeSet::new();
        for (idx, item) in entries.iter().enumerate() {
            let vendor = item
                .get("vendor")
                .and_then(Value::as_str)
                .map(str::trim)
                .ok_or_else(|| format!("monitors[{idx}]: missing vendor"))?;
            if vendor.len() != 3 || !vendor.bytes().all(|b| b.is_ascii_uppercase()) {
                return Err(format!(
                    "monitors[{idx}]: vendor must be a 3-letter uppercase EDID PNP code, got {vendor:?}"
                ));
            }
            let product = item
                .get("product")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty() && s.len() <= 64)
                .ok_or_else(|| format!("monitors[{idx}]: invalid product"))?;
            let key = (vendor.to_owned(), product.to_ascii_uppercase());
            if !seen.insert(key) {
                return Err(format!(
                    "monitors[{idx}]: duplicate monitor profile for {vendor} {product}"
                ));
            }
            let display_name = item
                .get("display_name")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty() && s.len() <= 96)
                .unwrap_or(product)
                .to_owned();
            let raw_inputs = item
                .get("inputs")
                .and_then(Value::as_object)
                .ok_or_else(|| format!("monitors[{idx}]: missing inputs map"))?;
            if raw_inputs.is_empty() {
                return Err(format!("monitors[{idx}]: inputs map cannot be empty"));
            }
            let mut inputs = BTreeMap::new();
            for (k, v) in raw_inputs {
                let code: u16 = k
                    .parse()
                    .map_err(|_| format!("monitors[{idx}]: invalid VCP port code {k:?}"))?;
                if !(1..=255).contains(&code) {
                    return Err(format!(
                        "monitors[{idx}]: VCP port code {code} out of range 1..=255"
                    ));
                }
                let label = v
                    .as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty() && s.len() <= 32)
                    .ok_or_else(|| format!("monitors[{idx}]: invalid label for port {code}"))?;
                inputs.insert(code, label.to_owned());
            }
            let inactive_ddc_blocked = item
                .get("inactive_ddc_blocked")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            monitors.push(MonitorProfile {
                vendor: vendor.to_owned(),
                product: product.to_owned(),
                display_name,
                inputs,
                inactive_ddc_blocked,
            });
        }
        Ok(Self { monitors })
    }

    pub fn find(&self, vendor: Option<&str>, model: Option<&str>) -> Option<&MonitorProfile> {
        let model = model.map(str::trim).filter(|s| !s.is_empty())?;
        let model_upper = model.to_ascii_uppercase();
        let vendor_upper = vendor
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_ascii_uppercase);
        let vendor_matches = |p: &&MonitorProfile| {
            vendor_upper
                .as_deref()
                .is_none_or(|v| v == p.vendor.as_str())
        };
        if let Some(exact) = self
            .monitors
            .iter()
            .filter(vendor_matches)
            .find(|p| model_upper == p.product.to_ascii_uppercase())
        {
            return Some(exact);
        }
        self.monitors
            .iter()
            .filter(vendor_matches)
            .find(|p| product_matches_token(&model_upper, &p.product.to_ascii_uppercase()))
    }
}

fn product_matches_token(model_upper: &str, prod_upper: &str) -> bool {
    if prod_upper.is_empty() {
        return false;
    }
    let bytes = model_upper.as_bytes();
    let mut offset = 0;
    while let Some(pos) = model_upper[offset..].find(prod_upper) {
        let start = offset + pos;
        let end = start + prod_upper.len();
        let left_ok = start == 0 || !bytes[start - 1].is_ascii_alphanumeric();
        let right_ok = end == bytes.len() || !bytes[end].is_ascii_alphanumeric();
        if left_ok && right_ok {
            return true;
        }
        offset = start + 1;
    }
    false
}

fn cache_path() -> Option<PathBuf> {
    let base = dirs::config_dir()?;
    Some(base.join("rikka").join("monitors.json"))
}

fn catalog() -> &'static RwLock<MonitorCatalog> {
    static STORE: OnceLock<RwLock<MonitorCatalog>> = OnceLock::new();
    STORE.get_or_init(|| {
        let builtin = MonitorCatalog::parse_and_validate(BUILTIN_JSON)
            .expect("built-in data/monitors.json must be valid");
        let loaded = cache_path()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|raw| MonitorCatalog::parse_and_validate(&raw).ok())
            .filter(|cached| cached.monitors.len() >= builtin.monitors.len())
            .unwrap_or(builtin);
        RwLock::new(loaded)
    })
}

/// Returns the monitor-specific port label (e.g. `"USB-C (DP 2)"` for TCL R32U81 port 16),
/// or `None` if no profile overrides this port.
pub fn input_label_for(vendor: Option<&str>, model: Option<&str>, port: u16) -> Option<String> {
    let guard = catalog().read().ok()?;
    guard.find(vendor, model)?.inputs.get(&port).cloned()
}

/// Returns the ordered list of `(port_code, label)` pairs known for this monitor,
/// falling back to the standard MCCS input set when no profile matches.
pub fn known_inputs_for(vendor: Option<&str>, model: Option<&str>) -> Vec<(u16, String)> {
    if let Ok(guard) = catalog().read()
        && let Some(profile) = guard.find(vendor, model)
    {
        return profile
            .inputs
            .iter()
            .map(|(&code, label)| (code, label.clone()))
            .collect();
    }
    vec![
        (15, "DP 1".into()),
        (16, "DP 2".into()),
        (17, "HDMI 1".into()),
        (18, "HDMI 2".into()),
        (27, "USB-C".into()),
    ]
}

/// Fetches the latest community monitor catalog in the background without blocking startup.
#[cfg(feature = "release-updates")]
pub fn refresh_async() {
    static STARTED: OnceLock<()> = OnceLock::new();
    if STARTED.set(()).is_err() {
        return;
    }
    std::thread::spawn(|| {
        let mut urls = Vec::new();
        if let Some(mirror) = option_env!("RIKKA_MIRROR_URL")
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            urls.push(format!("{}/monitors.json", mirror.trim_end_matches('/')));
        }
        urls.push(GITHUB_RAW_URL.to_owned());

        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_global(Some(std::time::Duration::from_secs(6)))
            .build()
            .into();
        for url in urls {
            let Ok(mut resp) = agent.get(&url).call() else {
                continue;
            };
            let Ok(body) = resp
                .body_mut()
                .with_config()
                .limit(MAX_REMOTE_BYTES as u64)
                .read_to_string()
            else {
                continue;
            };
            match MonitorCatalog::parse_and_validate(&body) {
                Ok(parsed) => {
                    if let Ok(mut guard) = catalog().write() {
                        *guard = parsed;
                    }
                    if let Some(path) = cache_path() {
                        if let Some(parent) = path.parent() {
                            let _ = std::fs::create_dir_all(parent);
                        }
                        let _ = std::fs::write(path, body);
                    }
                    tracing::info!(url = %url, "monitor compatibility catalog refreshed");
                    break;
                }
                Err(err) => {
                    tracing::warn!(url = %url, error = %err, "ignored invalid remote monitors.json");
                }
            }
        }
    });
}

#[cfg(not(feature = "release-updates"))]
pub fn refresh_async() {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_monitor_catalog_is_valid_and_contains_verified_models() {
        let cat = MonitorCatalog::parse_and_validate(BUILTIN_JSON)
            .expect("data/monitors.json must parse and validate cleanly");
        let tcl = cat
            .find(Some("TCL"), Some("R32U81"))
            .expect("TCL R32U81 profile must exist");
        assert_eq!(
            tcl.inputs.get(&16).map(String::as_str),
            Some("USB-C (DP 2)")
        );
        assert!(tcl.inactive_ddc_blocked);

        let msi = cat
            .find(Some("MSI"), Some("MAG 274URFW"))
            .expect("MSI MAG 274URFW profile must exist");
        assert_eq!(msi.inputs.get(&18).map(String::as_str), Some("HDMI 2"));
        assert_eq!(msi.inputs.get(&27).map(String::as_str), Some("USB-C"));

        // Verify popular preset profiles and vendor/suffix token matching.
        let dell = cat
            .find(Some("DEL"), Some("DELL U2723QE"))
            .expect("Dell U2723QE should match prefixed EDID model");
        assert_eq!(dell.inputs.get(&27).map(String::as_str), Some("USB-C"));

        let s2722qc = cat
            .find(Some("DEL"), Some("DELL S2722QC"))
            .expect("Dell S2722QC profile must exist");
        assert!(!s2722qc.inputs.contains_key(&15));
        assert_eq!(s2722qc.inputs.get(&27).map(String::as_str), Some("USB-C"));

        let oled = cat
            .find(Some("MSI"), Some("MSI MPG 321URX QD-OLED"))
            .expect("MSI MPG 321URX should match when EDID includes panel suffix");
        assert_eq!(oled.product, "MPG 321URX");

        let lg = cat
            .find(Some("GSM"), Some("LG HDR 4K"))
            .expect("LG HDR 4K profile must exist");
        assert!(lg.inactive_ddc_blocked);

        // Token boundary must not falsely match a different model number.
        assert!(cat.find(Some("GBT"), Some("M28U2")).is_none());
        assert!(cat.monitors.len() >= 25);
    }

    #[test]
    fn catalog_rejects_bad_vendor_and_duplicate_entries() {
        let bad_vendor = r#"{"schema_version":1,"monitors":[{"vendor":"tcl","product":"X","inputs":{"15":"DP 1"}}]}"#;
        assert!(MonitorCatalog::parse_and_validate(bad_vendor).is_err());

        let dup = r#"{"schema_version":1,"monitors":[
            {"vendor":"TCL","product":"R32U81","inputs":{"15":"DP 1"}},
            {"vendor":"TCL","product":"r32u81","inputs":{"17":"HDMI 1"}}
        ]}"#;
        assert!(MonitorCatalog::parse_and_validate(dup).is_err());
    }
}
