//! Check manifests without fetching the desktop dependency graph on tools-only CI.
use serde::Deserialize;
use std::process::Command;

#[derive(Deserialize)]
struct Workspace {
    packages: Vec<Package>,
}

#[derive(Deserialize)]
struct Package {
    name: String,
    dependencies: Vec<Dependency>,
}

#[derive(Deserialize)]
struct Dependency {
    name: String,
    kind: Option<String>,
}

#[test]
fn desktop_and_cli_depend_on_ipc_independently() {
    let out = Command::new(env!("CARGO"))
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .args([
            "metadata",
            "--format-version=1",
            "--no-deps",
            "--locked",
            "--offline",
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let workspace: Workspace = serde_json::from_slice(&out.stdout).unwrap();
    let dependencies = |name: &str| {
        workspace
            .packages
            .iter()
            .find(|p| p.name == name)
            .unwrap()
            .dependencies
            .iter()
            .filter(|d| d.kind.is_none())
            .map(|d| d.name.as_str())
            .collect::<Vec<_>>()
    };
    let desktop = dependencies("nsh-app-rikka");
    let cli = dependencies("rikka-cli");
    assert!(desktop.contains(&"rikka-ipc"));
    assert!(!desktop.contains(&"rikka-cli"));
    assert!(cli.contains(&"rikka-ipc"));
    for package in cli.into_iter().chain(dependencies("rikka-ipc")) {
        assert!(!package.starts_with("nsh-"), "UI dependency: {package}");
        if package.starts_with("rikka-") {
            assert_eq!(package, "rikka-ipc");
        }
    }
}
