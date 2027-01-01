//! Prepare a local, signed GitHub Release directory without uploading.
use crate::{
    Result,
    bump::plist_string,
    channels::{archives, rank, validate},
    notes, repo_root, sha256_hex,
};
use flate2::read::GzDecoder;
use serde_json::{Map, Value, json};
use std::env;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;

fn distribution_info(root: &Path) -> Result<(String, String, String)> {
    let desktop = root.join("apps/desktop");
    let info: Value = serde_json::from_str(&fs::read_to_string(desktop.join("nsh.json"))?)?;
    let plist = fs::read_to_string(desktop.join("Info.plist"))?;
    let id = plist_string(&plist, "CFBundleIdentifier").ok_or("Missing CFBundleIdentifier")?;
    let name = plist_string(&plist, "CFBundleName").ok_or("Missing CFBundleName")?;
    let version = info
        .get("version")
        .and_then(Value::as_str)
        .ok_or("Missing nsh.json version")?
        .to_string();
    if id != "com.rikka.app" {
        return Err("Unexpected distribution ID".into());
    }
    Ok((id, name, version))
}

fn return_capability(version: &str, msi: &Path) -> Result<Map<String, Value>> {
    let rows = |table: &str| -> Result<Vec<Vec<String>>> {
        let out = Command::new("msiinfo")
            .arg("export")
            .arg(msi)
            .arg(table)
            .output()?;
        if !out.status.success() {
            return Err(format!("msiinfo export {table} failed").into());
        }
        Ok(String::from_utf8(out.stdout)?
            .lines()
            .skip(3)
            .map(|l| l.split('\t').map(str::to_owned).collect())
            .collect())
    };
    let stable = !version.contains('-');
    let expected = if stable {
        r#"NOT WIX_DOWNGRADE_DETECTED OR RIKKA_RETURN_STABLE = "1""#
    } else {
        "NOT WIX_DOWNGRADE_DETECTED"
    };
    let upgrades: Vec<String> = rows("Upgrade")?
        .into_iter()
        .filter(|r| r.last().map(String::as_str) == Some("WIX_DOWNGRADE_DETECTED"))
        .filter_map(|r| r.get(4).cloned())
        .collect();
    let conditions: Vec<String> = rows("LaunchCondition")?
        .into_iter()
        .filter_map(|r| r.first().cloned())
        .collect();
    let expected_attr = if stable { "1" } else { "2" };
    if !conditions.iter().any(|c| c == expected) || upgrades != [expected_attr] {
        return Err("MSI downgrade policy differs from release channel".into());
    }
    let mut cap = Map::new();
    if stable {
        cap.insert(
            "returnToStable".into(),
            json!({ "protocol": 1, "schema": 2 }),
        );
    }
    Ok(cap)
}

fn read_tar_gz_member(archive: &Path, member: &str) -> Result<Vec<u8>> {
    let file = File::open(archive)?;
    let mut tar = tar::Archive::new(GzDecoder::new(file));
    for entry in tar.entries()? {
        let mut entry = entry?;
        let path = entry.path()?;
        if path.to_string_lossy().trim_start_matches("./") == member {
            let mut buf = Vec::new();
            entry.read_to_end(&mut buf)?;
            return Ok(buf);
        }
    }
    Err(format!("Missing {member} in {}", archive.display()).into())
}

pub fn prepare(build: &Path, key: &Path, notes_src: &Path) -> Result<()> {
    let root = repo_root()?;
    let repo = env::var("RIKKA_UPDATE_REPO")?;
    let public = env::var("RIKKA_UPDATE_PUBLIC_KEY")?;
    let mirror = env::var("RIKKA_MIRROR_URL")
        .unwrap_or_default()
        .trim_end_matches('/')
        .to_string();
    if repo == "tsukiyolab/rikka"
        && mirror.is_empty()
        && env::var("RIKKA_ALLOW_NO_MIRROR").ok().as_deref() != Some("1")
    {
        return Err(
            "RIKKA_MIRROR_URL is required for tsukiyolab/rikka releases \
             (export RIKKA_MIRROR_URL=https://dl-rikka.tsukiyooo.com, or set \
             RIKKA_ALLOW_NO_MIRROR=1 to intentionally bypass)"
                .into(),
        );
    }
    let (id, name, version) = distribution_info(&root)?;
    let tag = format!("v{version}");
    if rank(&tag).is_none() {
        return Err("Use X.Y.Z or X.Y.Z-beta.N".into());
    }
    let base = if mirror.is_empty() {
        format!("https://raw.githubusercontent.com/{repo}/rikka-updates")
    } else {
        mirror.clone()
    };
    let expected = json!({
        "id": id,
        "name": name,
        "version": version,
        "url": format!("{base}/stable/latest.json"),
        "publicKey": public.trim(),
        "channels": { "beta": format!("{base}/beta/latest.json") },
    });

    let mac = [
        ("macos-aarch64", build.join("Rikka-Mac-arm64.tar.gz")),
        ("macos-x86_64", build.join("Rikka-Mac-x86_64.tar.gz")),
    ];
    let win = build.join("Rikka-Windows-x64.zip");
    let updater_rel = "nsh/assets/nsh-updater.json";

    for (_, archive) in &mac {
        let (app_dir, plist_bytes) =
            if let Ok(bytes) = read_tar_gz_member(archive, "rikka.app/Contents/Info.plist") {
                ("rikka.app", bytes)
            } else {
                (
                    "Rikka.app",
                    read_tar_gz_member(archive, "Rikka.app/Contents/Info.plist")?,
                )
            };
        let plist_text = String::from_utf8(plist_bytes)?;
        if plist_string(&plist_text, "CFBundleIdentifier").as_deref() != Some(id.as_str()) {
            return Err(format!("Unexpected bundle ID in {}", archive.display()).into());
        }
        let cfg_bytes = read_tar_gz_member(
            archive,
            &format!("{app_dir}/Contents/Resources/{updater_rel}"),
        )?;
        let cfg: Value = serde_json::from_slice(&cfg_bytes)?;
        if cfg != expected {
            return Err(format!("Unexpected updater config in {}", archive.display()).into());
        }
    }
    {
        let mut zip = zip::ZipArchive::new(File::open(&win)?)?;
        let mut entry = zip.by_name(&format!("Rikka/{updater_rel}"))?;
        let mut buf = Vec::new();
        entry.read_to_end(&mut buf)?;
        let cfg: Value = serde_json::from_slice(&buf)?;
        if cfg != expected {
            return Err(format!("Unexpected updater config in {}", win.display()).into());
        }
    }

    let dest = build.join(&tag);
    if dest.exists() {
        return Err(format!("Destination already exists: {}", dest.display()).into());
    }
    let tmp = tempfile::tempdir_in(build)?;
    let output = tmp.path().join("assets");
    fs::create_dir(&output)?;

    let paths = archives(&version);
    for (platform, archive) in &mac {
        fs::copy(archive, output.join(&paths[platform]))?;
    }
    fs::copy(
        build.join("Rikka-Mac-universal.dmg"),
        output.join(format!("Rikka-{version}-macos-universal.dmg")),
    )?;
    let msi = build.join("Rikka-Windows-x64.msi");
    let msi_files = Command::new("msiinfo")
        .arg("export")
        .arg(&msi)
        .arg("File")
        .output()?;
    if !msi_files.status.success()
        || !String::from_utf8_lossy(&msi_files.stdout).contains("RikkaUpdate.exe")
    {
        return Err("MSI lacks its update worker".into());
    }
    let capability = return_capability(&version, &msi)?;
    fs::copy(&msi, output.join(&paths["windows-x86_64-msi"]))?;
    fs::copy(&win, output.join(&paths["windows-x86_64"]))?;

    let mut platforms = Map::new();
    for (platform, fname) in &paths {
        let payload = fs::read(output.join(fname))?;
        let download_url = if mirror.is_empty() {
            format!("https://github.com/{repo}/releases/download/{tag}/{fname}")
        } else {
            format!("{mirror}/{tag}/{fname}")
        };
        platforms.insert(
            (*platform).to_string(),
            json!({
                "url": download_url,
                "sha256": sha256_hex(&payload),
                "size": payload.len(),
            }),
        );
    }

    let dl_base = if mirror.is_empty() {
        format!("https://github.com/{repo}/releases/download/{tag}")
    } else {
        format!("{mirror}/{tag}")
    };
    let note_fields = notes::prepare(notes_src, &output, &dl_base)?;
    let mut manifest_obj = Map::new();
    manifest_obj.insert("id".into(), Value::String(id));
    manifest_obj.insert("version".into(), Value::String(version.clone()));
    manifest_obj.insert("platforms".into(), Value::Object(platforms));
    manifest_obj.extend(capability);
    manifest_obj.extend(note_fields);

    let manifest_path = output.join("latest.json");
    let manifest_text = serde_json::to_string_pretty(&Value::Object(manifest_obj))?;
    fs::write(&manifest_path, &manifest_text)?;
    validate(
        &repo,
        &tag,
        manifest_text.as_bytes(),
        (!mirror.is_empty()).then_some(mirror.as_str()),
    )?;

    let status = Command::new("cargo")
        .args([
            "run",
            "--locked",
            "-p",
            "nsh-app-rikka",
            "--example",
            "sign-feed",
            "--",
        ])
        .arg(&manifest_path)
        .arg(key)
        .current_dir(&root)
        .status()?;
    if !status.success() {
        return Err("sign-feed failed".into());
    }

    fs::rename(&output, &dest)?;
    println!(
        "Prepared {} {}",
        dest.display(),
        if version.contains('-') {
            "(pre-release)"
        } else {
            "(stable)"
        }
    );
    Ok(())
}

pub fn cli(args: &[String]) -> Result<()> {
    match args {
        [build, key, notes_src] => prepare(
            &fs::canonicalize(PathBuf::from(build))?,
            &fs::canonicalize(PathBuf::from(key))?,
            &fs::canonicalize(PathBuf::from(notes_src))?,
        ),
        _ => Err("usage: cargo xtask prepare <build_dir> <key_file> <notes_md>".into()),
    }
}
