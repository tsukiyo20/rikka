//! Publish only after GitHub confirms every draft asset matches the local build.
//! Uploads assets sequentially to avoid home-uplink HTTP 408 timeouts.
use crate::{
    Result,
    channels::{FILES, archives, gh, rank, validate},
    notes, repo_root, sha256_hex,
};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

pub fn verify(
    release: &Value,
    tag: &str,
    commit: &str,
    assets: &BTreeMap<String, PathBuf>,
) -> Result<()> {
    if release.get("tag_name").and_then(Value::as_str) != Some(tag)
        || release.get("draft").and_then(Value::as_bool) != Some(true)
        || release.get("target_commitish").and_then(Value::as_str) != Some(commit)
        || release.get("prerelease").and_then(Value::as_bool) != Some(tag.contains("-beta."))
    {
        return Err("Release identity or channel mismatch".into());
    }
    let mut remaining: BTreeSet<String> = assets.keys().cloned().collect();
    let items = release
        .get("assets")
        .and_then(Value::as_array)
        .ok_or("Missing release assets array")?;
    for item in items {
        let name = item
            .get("name")
            .and_then(Value::as_str)
            .ok_or("Missing asset name")?;
        if !remaining.remove(name) {
            return Err(format!("Unexpected uploaded asset: {name}").into());
        }
        let data = fs::read(&assets[name])?;
        let expected_digest = format!("sha256:{}", sha256_hex(&data));
        if data.is_empty()
            || item.get("state").and_then(Value::as_str) != Some("uploaded")
            || item.get("size").and_then(Value::as_u64) != Some(data.len() as u64)
            || item.get("digest").and_then(Value::as_str) != Some(expected_digest.as_str())
        {
            return Err(format!("Invalid upload: {name}").into());
        }
    }
    if !remaining.is_empty() {
        return Err(format!("Missing uploads: {remaining:?}").into());
    }
    Ok(())
}

pub fn publish(root: &Path, notes_path: &Path) -> Result<()> {
    let repo = env::var("GITHUB_REPOSITORY")?;
    let commit = env::var("GITHUB_SHA")?;
    let nsh_json: Value = serde_json::from_str(&fs::read_to_string(
        repo_root()?.join("apps/desktop/nsh.json"),
    )?)?;
    let version = nsh_json
        .get("version")
        .and_then(Value::as_str)
        .ok_or("Missing version in nsh.json")?;
    let tag = format!("v{version}");
    let notes_text = String::from_utf8(notes::read(notes_path)?)?;
    if rank(&tag).is_none() || notes_text.trim().is_empty() {
        return Err("Invalid version or empty release notes".into());
    }

    let folder = root.join(&tag);
    let manifest_bytes = fs::read(folder.join("latest.json"))?;
    validate(&repo, &tag, &manifest_bytes, None)?;
    let manifest: Value = serde_json::from_slice(&manifest_bytes)?;
    if manifest.get("notes").and_then(Value::as_str) != Some(notes_text.as_str()) {
        return Err("English GitHub notes differ from the prepared feed".into());
    }

    let mut expected_names = notes::verify(&folder, true)?;
    expected_names.extend(FILES.iter().map(|s| (*s).to_string()));
    expected_names.extend(archives(version).into_values());
    expected_names.insert(format!("Rikka-{version}-macos-universal.dmg"));

    let mut assets = BTreeMap::new();
    for entry in fs::read_dir(&folder)? {
        let entry = entry?;
        let path = entry.path();
        if path.is_file()
            && let Some(name) = path.file_name().and_then(|s| s.to_str())
        {
            assets.insert(name.to_string(), path);
        }
    }
    let actual_names: BTreeSet<String> = assets.keys().cloned().collect();
    if expected_names != actual_names {
        return Err("Unexpected package contents".into());
    }

    if gh(
        &["api", &format!("repos/{repo}/commits/main"), "--jq", ".sha"],
        None,
    )?
    .trim()
        != commit
    {
        return Err("main has advanced during packaging".into());
    }

    let refs: Vec<Value> = serde_json::from_str(&gh(
        &["api", &format!("repos/{repo}/git/matching-refs/tags/{tag}")],
        None,
    )?)?;
    let pages: Vec<Vec<Value>> = serde_json::from_str(&gh(
        &[
            "api",
            "--paginate",
            "--slurp",
            &format!("repos/{repo}/releases?per_page=100"),
        ],
        None,
    )?)?;
    if refs
        .iter()
        .any(|r| r.get("ref").and_then(Value::as_str) == Some(&format!("refs/tags/{tag}")))
        || pages
            .iter()
            .flatten()
            .any(|r| r.get("tag_name").and_then(Value::as_str) == Some(tag.as_str()))
    {
        return Err("Version already exists".into());
    }

    let is_beta = tag.contains("-beta.");
    let title = format!("Rikka {}", version.replace("-beta.", " Beta "));
    let notes_str = notes_path.to_string_lossy().to_string();
    let mut create_args = vec!["release", "create", &tag, "--draft"];
    if is_beta {
        create_args.push("--prerelease");
    }
    create_args.extend([
        "--target",
        &commit,
        "--title",
        &title,
        "--notes-file",
        &notes_str,
    ]);
    gh(&create_args, None)?;

    // Upload assets sequentially so large binaries never contend and hit HTTP 408.
    for (name, path) in &assets {
        println!("Uploading {name}...");
        let p = path.to_string_lossy().to_string();
        gh(&["release", "upload", &tag, &p, "--clobber"], None)?;
    }

    let view: Value =
        serde_json::from_str(&gh(&["release", "view", &tag, "--json", "apiUrl"], None)?)?;
    let api_url = view
        .get("apiUrl")
        .and_then(Value::as_str)
        .ok_or("Missing release apiUrl")?;
    let release: Value = serde_json::from_str(&gh(&["api", api_url], None)?)?;
    verify(&release, &tag, &commit, &assets)?;

    let mut edit_args = vec!["release", "edit", &tag, "--draft=false"];
    if is_beta {
        edit_args.push("--prerelease");
    }
    println!("{}", gh(&edit_args, None)?);
    Ok(())
}

pub fn cli(args: &[String]) -> Result<()> {
    match args {
        [root, notes_path] => publish(Path::new(root), Path::new(notes_path)),
        _ => Err("usage: cargo xtask publish <build_dir> <notes_md>".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn verify_rejects_mismatched_digest_or_missing_asset() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let p = dir.path().join("latest.json");
        fs::write(&p, b"{}")?;
        let mut assets = BTreeMap::new();
        assets.insert("latest.json".into(), p);
        let good_sha = format!("sha256:{}", sha256_hex(b"{}"));
        let rel = json!({
            "tag_name": "v1.3.0-beta.3",
            "draft": true,
            "target_commitish": "abc123",
            "prerelease": true,
            "assets": [{
                "name": "latest.json",
                "state": "uploaded",
                "size": 2,
                "digest": good_sha,
            }],
        });
        verify(&rel, "v1.3.0-beta.3", "abc123", &assets)?;

        let bad = json!({
            "tag_name": "v1.3.0-beta.3",
            "draft": true,
            "target_commitish": "abc123",
            "prerelease": true,
            "assets": [{
                "name": "latest.json",
                "state": "uploaded",
                "size": 2,
                "digest": "sha256:0000",
            }],
        });
        assert!(verify(&bad, "v1.3.0-beta.3", "abc123", &assets).is_err());
        Ok(())
    }
}
