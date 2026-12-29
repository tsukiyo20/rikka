//! A receipt guides the UI and bounded discovery retries after installation. It never selects an asset, channel or command.
use crate::{
    diagnostics, i18n,
    ui::{Kind, action, caption},
};
use nsh_core::{element::global, prelude::*};
use rikka_session::Snapshot;
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

const VERSION: &str = env!("CARGO_PKG_VERSION");
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
enum Recovery {
    #[default]
    None,
    Download,
    Install,
    Failed,
}

fn path() -> Option<PathBuf> {
    // Keep independent installs apart without storing the user's path.
    let exe = std::env::current_exe().ok()?;
    let hash = ring::digest::digest(&ring::digest::SHA256, exe.as_os_str().as_encoded_bytes());
    let id = u64::from_le_bytes(hash.as_ref()[..8].try_into().ok()?);
    Some(
        dirs::data_local_dir()?
            .join(rikka_session::application_id())
            .join("updates")
            .join(format!("attempt-{id:016x}.json")),
    )
}

fn write(file: &Path, target: &str, install: bool) -> io::Result<()> {
    let root = file.parent().ok_or(io::ErrorKind::InvalidInput)?;
    fs::create_dir_all(root)?;
    let mut tmp = tempfile::NamedTempFile::new_in(root)?;
    let data = serde_json::json!({"from":VERSION,"to":target,"install":install});
    tmp.write_all(data.to_string().as_bytes())?;
    tmp.as_file().sync_all()?;
    tmp.persist(file)?;
    Ok(())
}
#[cfg(target_os = "macos")]
pub(crate) fn just_installed() -> bool {
    path().is_some_and(|p| installed(&p, VERSION))
}
#[cfg(any(target_os = "macos", test))]
fn installed(file: &Path, current: &str) -> bool {
    read_receipt(file).is_ok_and(|v| {
        v["install"] == true
            && v["to"] == current
            && v["from"]
                .as_str()
                .is_some_and(|s| !s.is_empty() && s != current)
    })
}

fn read_receipt(file: &Path) -> io::Result<serde_json::Value> {
    use std::io::Read;
    let mut bytes = Vec::new();
    fs::File::open(file)?.take(4097).read_to_end(&mut bytes)?;
    Ok(if bytes.len() <= 4096 {
        serde_json::from_slice(&bytes).unwrap_or_default()
    } else {
        serde_json::Value::Null
    })
}

fn inspect(file: &Path, current: &str) -> io::Result<Recovery> {
    let v = read_receipt(file)?;
    if v["from"] == current
        && let Some(target) = v["to"].as_str()
        && !target.is_empty()
        && target != current
        && let Some(install) = v["install"].as_bool()
    {
        return Ok(if install {
            Recovery::Install
        } else {
            Recovery::Download
        });
    }
    // A different version started, or the receipt was malformed.
    fs::remove_file(file)?;
    Ok(Recovery::None)
}

pub(super) fn pending() -> bool {
    global::<Recovery>().get() != Recovery::None
}
pub(crate) fn interrupted() -> bool {
    let state = path()
        .and_then(|p| inspect(&p, VERSION).ok())
        .unwrap_or_default();
    match state {
        Recovery::Install => diagnostics::update("install interrupted"),
        Recovery::Download => diagnostics::update("download interrupted"),
        _ => return false,
    }
    global::<Recovery>().set(state);
    true
}
pub(super) fn mark(version: &str, install: bool) -> io::Result<()> {
    diagnostics::update(if install { "install" } else { "download" });
    write(&path().ok_or(io::ErrorKind::NotFound)?, version, install)
}
pub(super) fn failed() {
    diagnostics::update("failed");
    global::<Recovery>().set(Recovery::Failed);
}
pub(super) fn dismiss() {
    if let Some(p) = path() {
        let _ = fs::remove_file(p);
    }
    #[cfg(all(target_os = "macos", feature = "mac-split"))]
    if let Some(c) = crate::CLIENT.get() {
        c.action(crate::split::shell::Action::Update(
            super::schedule::Action::Dismiss,
        ));
    }
    clear_state();
}
pub(super) fn clear_state() {
    global::<Recovery>().set(Recovery::None);
}
pub(crate) fn banner(state: Signal<Snapshot>) -> impl IntoElement {
    dynamic(move || {
        let status = global::<Recovery>().get();
        if status == Recovery::None || super::progress::busy().is_some() {
            return view();
        }
        let s = state.get();
        let t = i18n::strings(i18n::current(s.language));
        view()
            .flex_row()
            .items_center()
            .gap(px(10.))
            .px(px(18.))
            .py(px(10.))
            .child(
                view()
                    .flex_1()
                    .child(caption(if status == Recovery::Failed {
                        t.update_error
                    } else {
                        t.update_interrupted
                    })),
            )
            .child(action(t.update_later, Kind::Quiet, dismiss))
            .child(action(t.update_retry, Kind::Primary, move || {
                super::check(false, s.beta_updates, i18n::current(s.language))
            }))
    })
}

#[test]
fn incomplete_update_is_advisory_and_a_new_version_clears_it() {
    let root = tempfile::tempdir().unwrap();
    let f = root.path().join("attempt.json");
    for (install, status) in [(false, Recovery::Download), (true, Recovery::Install)] {
        write(&f, "9.0.0", install).unwrap();
        assert_eq!(installed(&f, "9.0.0"), install);
        assert!(!installed(&f, VERSION));
        assert_eq!(inspect(&f, VERSION).unwrap(), status);
    }
    assert_eq!(inspect(&f, "9.0.0").unwrap(), Recovery::None);
    assert!(!f.exists());
    for data in [vec![0; 5000], b"{}".to_vec(), b"invalid".to_vec()] {
        fs::write(&f, data).unwrap();
        assert_eq!(inspect(&f, VERSION).unwrap(), Recovery::None);
        assert!(!f.exists());
    }
}
