fn main() {
    println!("cargo:rerun-if-changed=nsh.json");
    let metadata: serde_json::Value =
        serde_json::from_slice(include_bytes!("nsh.json")).expect("invalid nsh.json");
    let build = metadata["build"].as_u64().expect("missing numeric build");
    assert!((1..=65535).contains(&build), "build outside MSI range");
    println!("cargo:rustc-env=RIKKA_BUILD_NUMBER={build}");
}
