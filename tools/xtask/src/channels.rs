//! Project complete GitHub Releases onto two NSH update feeds (`stable` and `beta`).
use crate::{Result, notes, repo_root};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::fs;
use std::io::Write;
use std::process::{Command, Stdio};

pub const BRANCH: &str = "rikka-updates";
pub const FILES: &[&str] = &["latest.json", "latest.json.sig"];

/// Parse a release tag `vX.Y.Z` or `vX.Y.Z-beta.N` into a comparable rank tuple:
/// `(major, minor, patch, is_stable, beta_num)`.
pub fn rank(tag: &str) -> Option<(u64, u64, u64, bool, u64)> {
    let rest = tag.strip_prefix('v')?;
    let (core, beta) = match rest.split_once("-beta.") {
        Some((c, b)) => (c, Some(parse_num(b)?)),
        None => {
            if rest.contains('-') {
                return None;
            }
            (rest, None)
        }
    };
    let mut parts = core.split('.');
    let major = parse_num(parts.next()?)?;
    let minor = parse_num(parts.next()?)?;
    let patch = parse_num(parts.next()?)?;
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, patch, beta.is_none(), beta.unwrap_or(0)))
}

fn parse_num(s: &str) -> Option<u64> {
    if s.is_empty() || (s.len() > 1 && s.starts_with('0')) || !s.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    s.parse().ok()
}

pub fn archives(version: &str) -> BTreeMap<&'static str, String> {
    let mut names = BTreeMap::from([
        (
            "macos-aarch64",
            format!("Rikka-{version}-macos-aarch64.tar.gz"),
        ),
        (
            "macos-x86_64",
            format!("Rikka-{version}-macos-x86_64.tar.gz"),
        ),
        (
            "windows-x86_64",
            format!("Rikka-{version}-windows-x86_64.zip"),
        ),
    ]);
    // Existing signed manifests cannot be changed retroactively.
    if version != "0.1.6-beta.1" && version != "0.1.6-beta.2" {
        names.insert(
            "windows-x86_64-msi",
            format!("Rikka-{version}-windows-x86_64.msi"),
        );
    }
    names
}

pub fn required_archives(tag: &str) -> BTreeMap<&'static str, String> {
    let mut paths = archives(&tag[1..]);
    if tag == "v0.1.6-beta.1" {
        paths.remove("macos-x86_64");
    }
    paths
}

pub fn select(releases: &[Value]) -> BTreeMap<&'static str, String> {
    let mut latest: BTreeMap<&'static str, String> = BTreeMap::new();
    for release in releases {
        let Some(tag) = release.get("tag_name").and_then(Value::as_str) else {
            continue;
        };
        let Some(order) = rank(tag) else { continue };
        if release
            .get("draft")
            .and_then(Value::as_bool)
            .unwrap_or(true)
        {
            continue;
        }
        let prerelease = release
            .get("prerelease")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        // Fail closed on mislabeled releases, including a beta promoted in place.
        if prerelease == order.3 {
            continue;
        }
        let mut required: BTreeSet<String> = FILES.iter().map(|s| (*s).to_string()).collect();
        required.extend(required_archives(tag).into_values());
        let uploaded: BTreeSet<String> = release
            .get("assets")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter(|a| {
                a.get("state").and_then(Value::as_str) == Some("uploaded")
                    && a.get("size").and_then(Value::as_u64).unwrap_or(0) > 0
            })
            .filter_map(|a| a.get("name").and_then(Value::as_str).map(str::to_owned))
            .collect();
        if !required.is_subset(&uploaded) {
            continue;
        }
        let targets: &[&str] = if prerelease {
            &["beta"]
        } else {
            &["stable", "beta"]
        };
        for &channel in targets {
            let replace = latest
                .get(channel)
                .is_none_or(|cur| Some(order) > rank(cur));
            if replace {
                latest.insert(channel, tag.to_string());
            }
        }
    }
    latest
}

fn is_sha256_hex(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

pub fn validate(repo: &str, tag: &str, body: &[u8], mirror: Option<&str>) -> Result<()> {
    let data: Value = serde_json::from_slice(body)?;
    let expected_id = if tag == "v0.1.6-beta.1" || tag == "v0.1.6-beta.2" {
        "dev.rikka.desktop"
    } else {
        "com.rikka.app"
    };
    if data.get("id").and_then(Value::as_str) != Some(expected_id)
        || data.get("version").and_then(Value::as_str) != Some(&tag[1..])
    {
        return Err("Manifest identity or version differs from the release".into());
    }
    let env_mirror = env::var("RIKKA_MIRROR_URL").unwrap_or_default();
    let mirror = mirror.unwrap_or(&env_mirror).trim_end_matches('/');

    if let Some(localized) = data.get("localizedNotes").and_then(Value::as_object) {
        for (locale, spec) in localized {
            let name = notes::filename(locale);
            let mut allowed = BTreeSet::from([format!(
                "https://github.com/{repo}/releases/download/{tag}/{name}"
            )]);
            if !mirror.is_empty() {
                allowed.insert(format!("{mirror}/{tag}/{name}"));
            }
            let url = spec.get("url").and_then(Value::as_str).unwrap_or("");
            let sha = spec.get("sha256").and_then(Value::as_str).unwrap_or("");
            if !notes::LOCALES.contains(&locale.as_str())
                || !allowed.contains(url)
                || !is_sha256_hex(sha)
            {
                return Err("Invalid release notes metadata".into());
            }
        }
    }

    let platforms = data
        .get("platforms")
        .and_then(Value::as_object)
        .ok_or("Missing platforms object")?;
    for (platform, name) in required_archives(tag) {
        let asset = platforms
            .get(platform)
            .and_then(Value::as_object)
            .ok_or_else(|| format!("Missing asset for {platform}"))?;
        let mut allowed = BTreeSet::from([format!(
            "https://github.com/{repo}/releases/download/{tag}/{name}"
        )]);
        if !mirror.is_empty() {
            allowed.insert(format!("{mirror}/{tag}/{name}"));
        }
        let url = asset.get("url").and_then(Value::as_str).unwrap_or("");
        let sha = asset.get("sha256").and_then(Value::as_str).unwrap_or("");
        let size = asset.get("size").and_then(Value::as_u64).unwrap_or(0);
        if !allowed.contains(url) || !is_sha256_hex(sha) || size == 0 {
            return Err(format!("Invalid asset for {platform}").into());
        }
    }
    Ok(())
}

pub fn gh(args: &[&str], payload: Option<&str>) -> Result<String> {
    let mut cmd = Command::new("gh");
    cmd.args(args);
    if payload.is_some() {
        cmd.stdin(Stdio::piped());
    }
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = cmd.spawn()?;
    if let Some(input) = payload
        && let Some(mut stdin) = child.stdin.take()
    {
        stdin.write_all(input.as_bytes())?;
    }
    let out = child.wait_with_output()?;
    if !out.status.success() {
        return Err(format!(
            "gh {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        )
        .into());
    }
    Ok(String::from_utf8(out.stdout)?)
}

fn fetch_all_releases(repo: &str) -> Result<Vec<Value>> {
    let raw = gh(
        &[
            "api",
            "--paginate",
            "--slurp",
            &format!("repos/{repo}/releases?per_page=100"),
        ],
        None,
    )?;
    let pages: Vec<Vec<Value>> = serde_json::from_str(&raw)?;
    Ok(pages.into_iter().flatten().collect())
}

pub fn sync(repo: &str) -> Result<()> {
    let api = format!("repos/{repo}");
    let refs_raw = gh(
        &["api", &format!("{api}/git/matching-refs/heads/{BRANCH}")],
        None,
    )?;
    let refs: Vec<Value> = serde_json::from_str(&refs_raw)?;
    let parent = refs.iter().find_map(|r| {
        (r.get("ref").and_then(Value::as_str) == Some(&format!("refs/heads/{BRANCH}")))
            .then(|| {
                r.pointer("/object/sha")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
            })
            .flatten()
    });

    let releases = fetch_all_releases(repo)?;
    let selected = select(&releases);
    println!("Selected {selected:?}");

    let mut tree = Vec::new();
    let root = tempfile::tempdir()?;
    for (&channel, tag) in &selected {
        let path = root.path().join(channel);
        fs::create_dir_all(&path)?;
        let path_str = path.to_string_lossy().to_string();
        gh(
            &[
                "release", "download", tag, "--repo", repo, "-D", &path_str, "-p", FILES[0], "-p",
                FILES[1],
            ],
            None,
        )?;
        let manifest_bytes = fs::read(path.join(FILES[0]))?;
        validate(repo, tag, &manifest_bytes, None)?;
        let manifest: Value = serde_json::from_slice(&manifest_bytes)?;
        if let Some(locales) = manifest.get("localizedNotes").and_then(Value::as_object)
            && !locales.is_empty()
        {
            let mut dl_args = vec![
                "release".to_string(),
                "download".to_string(),
                tag.clone(),
                "--repo".to_string(),
                repo.to_string(),
                "-D".to_string(),
                path_str.clone(),
            ];
            for locale in locales.keys() {
                dl_args.push("-p".to_string());
                dl_args.push(notes::filename(locale));
            }
            let refs: Vec<&str> = dl_args.iter().map(String::as_str).collect();
            gh(&refs, None)?;
            notes::verify(&path, false)?;
        }
        for &name in FILES {
            let content = fs::read_to_string(path.join(name))?;
            tree.push(json!({
                "path": format!("{channel}/{name}"),
                "mode": "100644",
                "type": "blob",
                "content": content,
            }));
        }
    }

    let empty_dir = repo_root()?.join("apps/desktop/release/empty");
    for channel in ["stable", "beta"] {
        if !selected.contains_key(channel) {
            for &name in FILES {
                let content = fs::read_to_string(empty_dir.join(name))?;
                tree.push(json!({
                    "path": format!("{channel}/{name}"),
                    "mode": "100644",
                    "type": "blob",
                    "content": content,
                }));
            }
        }
    }

    let write_git = |subpath: &str, method: &str, body: Value| -> Result<Value> {
        let payload = serde_json::to_string(&body)?;
        let raw = gh(
            &[
                "api",
                "-X",
                method,
                &format!("{api}/git/{subpath}"),
                "--input",
                "-",
            ],
            Some(&payload),
        )?;
        Ok(serde_json::from_str(&raw)?)
    };

    let sha = write_git("trees", "POST", json!({ "tree": tree }))?
        .get("sha")
        .and_then(Value::as_str)
        .ok_or("missing tree sha")?
        .to_string();

    if let Some(ref p) = parent {
        let cur_commit: Value =
            serde_json::from_str(&gh(&["api", &format!("{api}/git/commits/{p}")], None)?)?;
        if cur_commit.pointer("/tree/sha").and_then(Value::as_str) == Some(sha.as_str()) {
            return Ok(());
        }
    }

    let parents: Vec<&str> = parent.as_deref().into_iter().collect();
    let commit = write_git(
        "commits",
        "POST",
        json!({
            "message": "Refresh Rikka update channels",
            "tree": sha,
            "parents": parents,
        }),
    )?;
    let commit_sha = commit
        .get("sha")
        .and_then(Value::as_str)
        .ok_or("missing commit sha")?;

    if parent.is_some() {
        write_git(
            &format!("refs/heads/{BRANCH}"),
            "PATCH",
            json!({ "sha": commit_sha, "force": false }),
        )?;
    } else {
        write_git(
            "refs",
            "POST",
            json!({ "ref": format!("refs/heads/{BRANCH}"), "sha": commit_sha }),
        )?;
    }
    Ok(())
}

pub fn cli(args: &[String]) -> Result<()> {
    let repo = env::var("GITHUB_REPOSITORY")?;
    if args.len() == 1 && args[0] == "--print-tags" {
        let releases = fetch_all_releases(&repo)?;
        let selected = select(&releases);
        let tags: BTreeSet<String> = selected.into_values().collect();
        for tag in tags {
            println!("{tag}");
        }
        return Ok(());
    }
    if !args.is_empty() {
        return Err("usage: cargo xtask channels [--print-tags]".into());
    }
    sync(&repo)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranks_stable_above_beta_of_same_version() {
        assert!(rank("v1.3.0") > rank("v1.3.0-beta.9"));
        assert!(rank("v1.3.0-beta.10") > rank("v1.3.0-beta.2"));
        assert_eq!(rank("v1.3.0-alpha.1"), None);
        assert_eq!(rank("1.3.0"), None);
    }

    #[test]
    fn selects_latest_complete_stable_and_beta_releases() {
        let make = |tag: &str, prerelease: bool| {
            let mut assets: Vec<Value> = FILES
                .iter()
                .map(|n| json!({"name": n, "state": "uploaded", "size": 10}))
                .collect();
            for n in required_archives(tag).into_values() {
                assets.push(json!({"name": n, "state": "uploaded", "size": 100}));
            }
            json!({
                "tag_name": tag,
                "draft": false,
                "prerelease": prerelease,
                "assets": assets,
            })
        };
        let releases = vec![
            make("v1.2.10", false),
            make("v1.3.0-beta.2", true),
            make("v1.3.0-beta.3", true),
        ];
        let sel = select(&releases);
        assert_eq!(sel.get("stable").map(String::as_str), Some("v1.2.10"));
        assert_eq!(sel.get("beta").map(String::as_str), Some("v1.3.0-beta.3"));
    }
}
