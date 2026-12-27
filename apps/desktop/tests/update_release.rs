//! Validate real release archives without installing or contacting GitHub.
#![cfg(all(feature = "release-updates", target_os = "macos"))]
use nsh_updater::{Config, Download, install::Installation};
use std::{fs, path::PathBuf};

#[test]
#[ignore = "requires RIKKA_BUILD pointing to prepared release artifacts"]
fn signed_release() {
    let root = PathBuf::from(std::env::var_os("RIKKA_BUILD").unwrap());
    // Keep the reference installation out of the permanent release output.
    let scratch = tempfile::tempdir().unwrap();
    assert!(
        std::process::Command::new("/usr/bin/tar")
            .arg("-xzf")
            .arg(root.join("Rikka-Mac-arm64.tar.gz"))
            .arg("-C")
            .arg(scratch.path())
            .status()
            .unwrap()
            .success()
    );
    let mac = scratch.path().join("Rikka.app/Contents");
    let config = fs::read(mac.join("Resources/nsh/assets/nsh-updater.json")).unwrap();
    let installation =
        Installation::of(&mac.join("MacOS/Rikka"), "com.rikka.app", &config).unwrap();
    let release = root.join(concat!("v", env!("CARGO_PKG_VERSION")));
    let manifest = fs::read(release.join("latest.json")).unwrap();
    let signature = fs::read(release.join("latest.json.sig")).unwrap();
    let mut stable = Config::parse(&config).unwrap();
    assert_eq!(stable.version, env!("CARGO_PKG_VERSION"));
    assert!(
        stable
            .check(&manifest, Some(&signature), "macos-aarch64")
            .unwrap()
            .is_none()
    );
    stable.version = "0.0.0".into();
    let beta = stable.channel("beta").unwrap();
    assert!(stable.manifest_url().ends_with("/stable/latest.json"));
    assert!(beta.manifest_url().ends_with("/beta/latest.json"));
    for source in [stable, beta] {
        for platform in [
            "macos-aarch64",
            "macos-x86_64",
            "windows-x86_64",
            "windows-x86_64-msi",
        ] {
            assert!(source.check(&manifest, None, platform).is_err());
            let mut modified = manifest.clone();
            modified.push(b' ');
            assert!(source.check(&modified, Some(&signature), platform).is_err());
            let update = source
                .check(&manifest, Some(&signature), platform)
                .unwrap()
                .unwrap();
            for (locale, file) in &update.localized_notes {
                let path = release.join(format!("notes.{locale}.md"));
                let text = nsh_updater::open_notes(file, fs::read(path).unwrap()).unwrap();
                assert!(!text.trim().is_empty());
            }
            let archive = release.join(update.url.rsplit('/').next().unwrap());
            let mut verify = Download::new(update.sha256.as_deref().unwrap(), update.size);
            verify.update(&fs::read(&archive).unwrap()).unwrap();
            verify.finish().unwrap();
            if platform.starts_with("macos-") {
                drop(installation.stage(&archive).unwrap());
            }
        }
    }
}
