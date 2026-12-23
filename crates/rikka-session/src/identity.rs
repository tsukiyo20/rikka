//! The signed bundle determines the macOS data namespace, even in release mode.
//! An unbundled executable must never acquire the production lock or signing key.
pub fn application_id() -> &'static str {
    #[cfg(target_os = "macos")]
    {
        use core_foundation::{
            base::TCFType,
            bundle::{CFBundle, CFBundleGetIdentifier},
            string::CFString,
        };
        static ID: std::sync::OnceLock<&'static str> = std::sync::OnceLock::new();
        ID.get_or_init(|| {
            let bundle = CFBundle::main_bundle();
            // SAFETY: the main bundle is live and the borrowed identifier is retained before use.
            let identifier = unsafe {
                let raw = CFBundleGetIdentifier(bundle.as_concrete_TypeRef());
                (!raw.is_null()).then(|| CFString::wrap_under_get_rule(raw).to_string())
            };
            namespace(
                identifier.as_deref(),
                cfg!(test) || option_env!("RIKKA_MAC_PROFILE") == Some("test"),
            )
        })
    }
    #[cfg(not(target_os = "macos"))]
    {
        "com.rikka.app"
    }
}

#[cfg(any(target_os = "macos", test))]
fn namespace(id: Option<&str>, test: bool) -> &'static str {
    match id {
        Some("com.rikka.test") => "com.rikka.test",
        _ if test => "com.rikka.test",
        Some("com.rikka.app") => "com.rikka.app",
        _ => "com.rikka.dev",
    }
}

#[test]
fn only_the_distribution_bundle_can_use_production_data() {
    for id in [None, Some("com.rikka.dev"), Some("other.app")] {
        assert_eq!(namespace(id, false), "com.rikka.dev");
    }
    assert_eq!(namespace(Some("com.rikka.app"), false), "com.rikka.app");
    assert_eq!(namespace(Some("com.rikka.app"), true), "com.rikka.test");
    assert_eq!(namespace(Some("com.rikka.test"), false), "com.rikka.test");
}
