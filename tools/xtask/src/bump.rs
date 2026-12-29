//! Advance the shared Rikka Beta/Stable build sequence or check a CI merge.
use crate::{Result, channels::rank, repo_root};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::process::Command;

const APP: &str = "apps/desktop";

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct AppInfo {
    pub version: String,
    pub build: u64,
}

pub fn next_build(previous: &AppInfo, version: &str) -> Result<u64> {
    let old = rank(&format!("v{}", previous.version))
        .ok_or("Expected a non-decreasing release version within MSI limits")?;
    let new = rank(&format!("v{version}"))
        .ok_or("Expected a non-decreasing release version within MSI limits")?;
    if new < old || new.0 > 255 || new.1 > 255 {
        return Err("Expected a non-decreasing release version within MSI limits".into());
    }
    if !(1..=65535).contains(&previous.build) {
        return Err("Invalid previous build".into());
    }
    if new == old {
        return Ok(previous.build);
    }
    if previous.build == 65535 {
        return Err("MSI build number exhausted".into());
    }
    Ok(if previous.build == 46 {
        10047
    } else {
        previous.build + 1
    })
}

fn workspace_names(root: &Path, version: &str) -> Result<BTreeSet<String>> {
    let root_toml: toml::Value = toml::from_str(&fs::read_to_string(root.join("Cargo.toml"))?)?;
    let workspace = root_toml
        .get("workspace")
        .and_then(toml::Value::as_table)
        .ok_or("Missing [workspace] in Cargo.toml")?;
    let shared = workspace
        .get("package")
        .and_then(toml::Value::as_table)
        .ok_or("Missing [workspace.package] in Cargo.toml")?;
    if shared.get("version").and_then(toml::Value::as_str) != Some(version)
        || shared.get("publish").and_then(toml::Value::as_bool) != Some(false)
    {
        return Err("Expected the release version and publish = false in workspace.package".into());
    }
    let members = workspace
        .get("members")
        .and_then(toml::Value::as_array)
        .ok_or("Missing workspace.members")?;
    let mut names = BTreeSet::new();
    for m in members {
        let rel = m.as_str().ok_or("Non-string workspace member")?;
        let manifest = root.join(rel).join("Cargo.toml");
        let parsed: toml::Value = toml::from_str(&fs::read_to_string(&manifest)?)?;
        let pkg = parsed
            .get("package")
            .and_then(toml::Value::as_table)
            .ok_or_else(|| format!("Missing [package] in {}", manifest.display()))?;
        for field in ["version", "publish"] {
            let inherited = pkg
                .get(field)
                .and_then(toml::Value::as_table)
                .and_then(|t| t.get("workspace"))
                .and_then(toml::Value::as_bool)
                == Some(true);
            if !inherited {
                return Err(format!("{} must inherit {field}", manifest.display()).into());
            }
        }
        let name = pkg
            .get("name")
            .and_then(toml::Value::as_str)
            .ok_or_else(|| format!("Missing package.name in {}", manifest.display()))?;
        names.insert(name.to_string());
    }
    Ok(names)
}

pub fn plist_string(plist_text: &str, key: &str) -> Option<String> {
    let needle = format!("<key>{key}</key>");
    let start = plist_text.find(&needle)? + needle.len();
    let after = &plist_text[start..];
    let open = after.find("<string>")? + "<string>".len();
    let close = after[open..].find("</string>")?;
    Some(after[open..open + close].to_string())
}

fn replace_plist_string(plist_text: &str, key: &str, new_val: &str) -> Result<String> {
    let needle = format!("<key>{key}</key>");
    let matches: Vec<usize> = plist_text.match_indices(&needle).map(|(i, _)| i).collect();
    if matches.len() != 1 {
        return Err(format!("Missing or duplicated {key}").into());
    }
    let key_start = matches[0];
    let after_key = key_start + needle.len();
    let rest = &plist_text[after_key..];
    let open = rest
        .find("<string>")
        .ok_or_else(|| format!("Missing <string> for {key}"))?;
    let close = rest[open..]
        .find("</string>")
        .ok_or_else(|| format!("Missing </string> for {key}"))?
        + open
        + "</string>".len();
    let mut out = String::with_capacity(plist_text.len() + 16);
    out.push_str(&plist_text[..key_start]);
    out.push_str(&format!("<key>{key}</key><string>{new_val}</string>"));
    out.push_str(&plist_text[after_key + close..]);
    Ok(out)
}

pub fn validate(root: &Path, previous: &AppInfo) -> Result<AppInfo> {
    let app = root.join(APP);
    let info: AppInfo = serde_json::from_str(&fs::read_to_string(app.join("nsh.json"))?)?;
    let expected = next_build(previous, &info.version)?;
    if info.build != expected {
        return Err(format!("Expected build {expected} for {}", info.version).into());
    }
    let plist_text = fs::read_to_string(app.join("Info.plist"))?;
    let short_ver = info.version.split('-').next().unwrap_or(&info.version);
    if plist_string(&plist_text, "CFBundleVersion").as_deref() != Some(&info.build.to_string())
        || plist_string(&plist_text, "CFBundleShortVersionString").as_deref() != Some(short_ver)
    {
        return Err("Info.plist and nsh.json differ".into());
    }
    let names = workspace_names(root, &info.version)?;
    let lock: toml::Value = toml::from_str(&fs::read_to_string(root.join("Cargo.lock"))?)?;
    let packages = lock
        .get("package")
        .and_then(toml::Value::as_array)
        .ok_or("Missing [[package]] in Cargo.lock")?;
    for name in names {
        let versions: Vec<&str> = packages
            .iter()
            .filter(|p| {
                p.get("name").and_then(toml::Value::as_str) == Some(name.as_str())
                    && p.get("source").is_none()
            })
            .filter_map(|p| p.get("version").and_then(toml::Value::as_str))
            .collect();
        if versions != [info.version.as_str()] {
            return Err(format!("Wrong or missing local version for {name} in Cargo.lock").into());
        }
    }
    Ok(info)
}

pub fn bump(root: &Path, version: &str) -> Result<u64> {
    let app = root.join(APP);
    let nsh_path = app.join("nsh.json");
    let raw_nsh = fs::read_to_string(&nsh_path)?;
    let mut nsh_json: Value = serde_json::from_str(&raw_nsh)?;
    let old: AppInfo = serde_json::from_value(nsh_json.clone())?;
    validate(root, &old)?;
    let build = next_build(&old, version)?;
    if old.version == version {
        return Ok(build);
    }

    if let Some(obj) = nsh_json.as_object_mut() {
        obj.insert("version".into(), Value::String(version.to_string()));
        obj.insert("build".into(), Value::Number(build.into()));
    }
    let new_nsh = serde_json::to_string_pretty(&nsh_json)? + "\n";

    let manifest_path = root.join("Cargo.toml");
    let manifest_text = fs::read_to_string(&manifest_path)?;
    let before = format!("version = \"{}\"", old.version);
    let after = format!("version = \"{version}\"");
    let (header, section) = manifest_text
        .split_once("[workspace.package]")
        .ok_or("Missing [workspace.package] in Cargo.toml")?;
    let new_manifest = format!(
        "{header}[workspace.package]{}",
        section.replacen(&before, &after, 1)
    );
    let parsed: toml::Value = toml::from_str(&new_manifest)?;
    if parsed
        .get("workspace")
        .and_then(|w| w.get("package"))
        .and_then(|p| p.get("version"))
        .and_then(toml::Value::as_str)
        != Some(version)
    {
        return Err("Unable to update workspace.package.version".into());
    }

    let lock_path = root.join("Cargo.lock");
    let lock_text = fs::read_to_string(&lock_path)?;
    let names = workspace_names(root, &old.version)?;
    let mut entries: Vec<String> = lock_text.split("[[package]]").map(str::to_owned).collect();
    let prefixes: Vec<String> = names
        .iter()
        .map(|name| format!("\nname = \"{name}\"\n{before}\n"))
        .collect();
    let mut updated = 0usize;
    for entry in entries.iter_mut().skip(1) {
        if prefixes.iter().any(|p| entry.starts_with(p)) && !entry.contains("\nsource =") {
            *entry = entry.replacen(&before, &after, 1);
            updated += 1;
        }
    }
    if updated != names.len() {
        return Err("Unable to update all workspace packages in Cargo.lock".into());
    }
    let new_lock = entries.join("[[package]]");

    let plist_path = app.join("Info.plist");
    let plist_body = fs::read_to_string(&plist_path)?;
    let short_ver = version.split('-').next().unwrap_or(version);
    let plist_body = replace_plist_string(&plist_body, "CFBundleVersion", &build.to_string())?;
    let new_plist = replace_plist_string(&plist_body, "CFBundleShortVersionString", short_ver)?;

    fs::write(&nsh_path, new_nsh)?;
    fs::write(&manifest_path, new_manifest)?;
    fs::write(&lock_path, new_lock)?;
    fs::write(&plist_path, new_plist)?;
    validate(root, &old)?;
    Ok(build)
}

pub fn cli(args: &[String]) -> Result<()> {
    let root = repo_root()?;
    match args {
        [flag] if flag == "--check" => {
            let out = Command::new("git")
                .args(["show", "HEAD^1:apps/desktop/nsh.json"])
                .current_dir(&root)
                .output()?;
            if !out.status.success() {
                return Err(format!(
                    "git show HEAD^1:apps/desktop/nsh.json failed: {}",
                    String::from_utf8_lossy(&out.stderr).trim()
                )
                .into());
            }
            let base: AppInfo = serde_json::from_slice(&out.stdout)?;
            let info = validate(&root, &base)?;
            println!("Verified {} (Build {})", info.version, info.build);
            Ok(())
        }
        [flag, ver] if flag == "--version" => {
            let build = bump(&root, ver)?;
            println!("{ver} (Build {build})");
            Ok(())
        }
        _ => Err("usage: cargo xtask bump --check | --version <X.Y.Z[-beta.N]>".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn next_build_advances_monotonically_and_rejects_downgrade() -> Result<()> {
        let prev = AppInfo {
            version: "1.3.0-beta.3".into(),
            build: 10052,
        };
        assert_eq!(next_build(&prev, "1.3.0-beta.3")?, 10052);
        assert_eq!(next_build(&prev, "1.3.0-beta.4")?, 10053);
        assert_eq!(next_build(&prev, "1.3.0")?, 10053);
        assert!(next_build(&prev, "1.3.0-beta.2").is_err());
        Ok(())
    }

    #[test]
    fn current_workspace_validates_cleanly() -> Result<()> {
        let root = repo_root()?;
        let cur: AppInfo =
            serde_json::from_str(&fs::read_to_string(root.join("apps/desktop/nsh.json"))?)?;
        let verified = validate(&root, &cur)?;
        assert_eq!(verified.version, cur.version);
        assert_eq!(verified.build, cur.build);
        Ok(())
    }
}
