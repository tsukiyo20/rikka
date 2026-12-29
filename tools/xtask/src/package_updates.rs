//! Create only the public metadata needed by the native NSH updater.
use crate::Result;
use base64::Engine;
use serde_json::{Map, Value, json};
use std::env;
use std::fs;
use std::path::Path;
use url::Url;

fn valid_repo(repo: &str) -> bool {
    let Some((owner, name)) = repo.split_once('/') else {
        return false;
    };
    if owner.is_empty() || name.is_empty() || name == "." || name == ".." || name.contains('/') {
        return false;
    }
    owner
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

pub fn cli(args: &[String]) -> Result<()> {
    let Some((version, roots)) = args.split_first() else {
        return Err("usage: cargo xtask package-updates <version> <dir1> [dir2...]".into());
    };
    if roots.is_empty() {
        return Err("usage: cargo xtask package-updates <version> <dir1> [dir2...]".into());
    }
    let url_env = env::var("RIKKA_UPDATE_URL").ok().filter(|s| !s.is_empty());
    let repo_env = env::var("RIKKA_UPDATE_REPO").ok().filter(|s| !s.is_empty());
    let mirror = env::var("RIKKA_MIRROR_URL")
        .unwrap_or_default()
        .trim_end_matches('/')
        .to_string();

    if url_env.is_some() == repo_env.is_some() {
        return Err("Set exactly one of RIKKA_UPDATE_REPO or RIKKA_UPDATE_URL".into());
    }

    let mut channels = Map::new();
    let url = if let Some(repo) = repo_env {
        if !valid_repo(&repo) {
            return Err("Expected owner/repository".into());
        }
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
        let base = if mirror.is_empty() {
            format!("https://raw.githubusercontent.com/{repo}/rikka-updates")
        } else {
            mirror
        };
        channels.insert(
            "beta".into(),
            Value::String(format!("{base}/beta/latest.json")),
        );
        format!("{base}/stable/latest.json")
    } else {
        url_env.unwrap()
    };

    let key = env::var("RIKKA_UPDATE_PUBLIC_KEY")?;
    let parsed = Url::parse(&url)?;
    if parsed.scheme() != "https"
        || parsed.host_str().is_none()
        || !parsed.username().is_empty()
        || parsed.password().is_some()
    {
        return Err("Expected a public HTTPS manifest URL".into());
    }
    let decoded = base64::engine::general_purpose::STANDARD.decode(key.trim())?;
    if decoded.len() != 32 {
        return Err("Expected a base64 NSH public key".into());
    }

    let info = json!({
        "id": "com.rikka.app",
        "name": "Rikka",
        "version": version,
    });
    let mut config = json!({
        "id": "com.rikka.app",
        "name": "Rikka",
        "version": version,
        "url": url,
        "publicKey": key.trim(),
    });
    if !channels.is_empty()
        && let Some(obj) = config.as_object_mut()
    {
        obj.insert("channels".into(), Value::Object(channels));
    }

    let info_text = serde_json::to_string(&info)?;
    let config_text = serde_json::to_string(&config)?;
    for root in roots {
        let dir = Path::new(root).join("nsh");
        fs::create_dir_all(dir.join("assets"))?;
        fs::write(dir.join("app.json"), &info_text)?;
        fs::write(dir.join("assets/nsh-updater.json"), &config_text)?;
    }
    Ok(())
}
