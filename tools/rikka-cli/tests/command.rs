use std::process::Command;

#[test]
fn invalid_request_is_a_usage_error() {
    let out = Command::new(env!("CARGO_BIN_EXE_rikka"))
        .args(["lock-all", "unexpected"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty());
}

#[cfg(target_os = "macos")]
#[test]
fn separate_process_targets_an_isolated_profile() {
    use rikka_cli::Request;
    use serde_json::json;
    let home = tempfile::tempdir().unwrap();
    let dir = home
        .path()
        .join("Library/Application Support/com.rikka.test");
    let invoke = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_rikka"))
            .env("HOME", home.path())
            .env("RIKKA_PROFILE", "test")
            .args(args)
            .output()
            .unwrap()
    };
    assert_eq!(invoke(&["status"]).status.code(), Some(1));
    let path = dir.clone();
    std::thread::spawn(move || {
        rikka_cli::serve(path.to_str().unwrap(), |req| match req {
            Request::Switch { name, allow_inputs } => Ok(json!([name, allow_inputs])),
            _ => Err("unavailable".into()),
        })
        .unwrap()
    });
    for _ in 0..200 {
        if dir.join("control-v1").exists() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let out = invoke(&["workspace", "switch", "专注 A", "--inputs"]);
    assert!(out.status.success(), "{:?}", out);
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&out.stdout).unwrap(),
        json!(["专注 A", true])
    );
    let rejected = invoke(&["status"]);
    assert_eq!(rejected.status.code(), Some(1));
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&rejected.stderr).unwrap(),
        json!({"error":"unavailable"})
    );
}
