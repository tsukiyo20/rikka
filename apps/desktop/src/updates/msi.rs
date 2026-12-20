//! MSI installations share the signed NSH feed but never unpack the portable ZIP.
use super::installer::{self, Result};
use crate::i18n::Strings;
use nsh_core::element::{
    AlertDialogRequest, DialogButton, DialogButtonStyle, blocking, desktop, dialog, global, timer,
};
use nsh_core::prelude::spawn;
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

const WORKER: &str = "RikkaUpdate.exe";

fn worker() -> Option<PathBuf> {
    let path = std::env::current_exe().ok()?.with_file_name(WORKER);
    path.is_file().then_some(path)
}

pub(super) fn installed() -> bool {
    worker().is_some() && super::expected().is_some()
}

#[derive(Default, Clone)]
struct Status(Option<String>);

pub(super) fn status() -> Option<String> {
    global::<Status>().get().0
}

struct Offer {
    asset: nsh_updater::Available,
    manifest: Vec<u8>,
    signature: Vec<u8>,
}

fn get(url: &str, timeout: u64) -> Result<impl Read> {
    let agent = ureq::Agent::config_builder()
        .https_only(true)
        .timeout_global(Some(Duration::from_secs(timeout)))
        .build()
        .new_agent();
    Ok(agent.get(url).call()?.into_body().into_reader())
}

fn metadata(url: &str, max: u64) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    get(url, 30)?.take(max + 1).read_to_end(&mut data)?;
    if data.len() as u64 > max {
        return Err("Update metadata is too large".into());
    }
    Ok(data)
}

fn find(beta: bool) -> Result<Option<Offer>> {
    let value = super::expected().ok_or("Missing release settings")?;
    let mut config = nsh_updater::Config::parse(&serde_json::to_vec(&value)?)?;
    if beta {
        config = config.channel("beta")?;
    }
    let manifest = metadata(&config.manifest_url(), 1024 * 1024)?;
    let signature = metadata(&config.signature_url().ok_or("Missing key")?, 1024)?;
    Ok(
        installer::check(&config, &manifest, &signature, beta)?.map(|asset| Offer {
            asset,
            manifest,
            signature,
        }),
    )
}

fn download(offer: Offer, progress: Arc<AtomicU64>) -> Result<tempfile::TempDir> {
    let cache = dirs::data_local_dir()
        .ok_or("No local data folder")?
        .join("dev.rikka.desktop/updates");
    fs::create_dir_all(&cache)?;
    let work = tempfile::Builder::new().prefix("msi-").tempdir_in(cache)?;
    fs::write(work.path().join("latest.json"), offer.manifest)?;
    fs::write(work.path().join("latest.json.sig"), offer.signature)?;
    let file = fs::File::create_new(work.path().join("Rikka.msi"))?;
    let total = offer.asset.size.ok_or("Missing size")?;
    installer::copy_verified(&offer.asset, get(&offer.asset.url, 600)?, file, |n| {
        progress.store(n * 100 / total, Ordering::Relaxed);
    })?;
    Ok(work)
}

// A copy outside INSTALLDIR can wait for clean shutdown without locking
// files that Windows Installer needs to replace. Reuse the cache on each run.
fn start_worker(path: &Path, beta: bool) -> Result<()> {
    let target = path.parent().ok_or("No cache directory")?.join(WORKER);
    let mut source = fs::File::open(worker().ok_or("Missing update worker")?)?;
    let mut copy = tempfile::NamedTempFile::new_in(path)?;
    std::io::copy(&mut source, &mut copy)?;
    drop(copy.persist(&target)?);
    let mut child = Command::new(target)
        .current_dir(path)
        .arg(std::process::id().to_string())
        .arg(if beta { "beta" } else { "stable" })
        .stdout(Stdio::piped())
        .spawn()?;
    let mut ready = [0; 6];
    child
        .stdout
        .take()
        .ok_or("Missing worker response")?
        .read_exact(&mut ready)?;
    if &ready != b"READY\n" {
        return Err("Update worker did not start".into());
    }
    Ok(())
}

async fn prompt(title: String, message: String, t: &Strings, install: bool) -> bool {
    let mut buttons = vec![DialogButton {
        text: if install { t.msi_install } else { "OK" }.into(),
        style: DialogButtonStyle::Default,
    }];
    if install {
        buttons.push(DialogButton {
            text: t.dev_cancel.into(),
            style: DialogButtonStyle::Cancel,
        });
    }
    dialog(AlertDialogRequest {
        id: 0,
        title: Some(title),
        message: Some(message),
        buttons,
        cancelable: true,
        sheet: false,
        input: None,
    })
    .await
    .index
        == 0
}

pub(super) fn check(quiet: bool, beta: bool, t: &'static Strings) {
    let status = global::<Status>();
    if status.get_untracked().0.is_some() {
        return;
    }
    status.set(Status(Some(t.msi_checking.into())));
    // A progress redraw or navigating away from General must not cancel installation.
    nsh_core::element::Owner::detached().run(|| {
        spawn(async move {
            let result = run(quiet, beta, t).await;
            status.set(Status::default());
            if let Err(e) = result {
                prompt(t.msi_error.into(), e.to_string(), t, false).await;
            }
        })
    });
}

async fn run(quiet: bool, beta: bool, t: &'static Strings) -> Result<()> {
    let offer = match blocking(move || find(beta)).await? {
        Ok(Some(offer)) => offer,
        Err(_) if quiet => return Ok(()),
        Err(e) => return Err(e),
        Ok(None) => {
            if !quiet {
                prompt(
                    format!("Rikka {}", env!("CARGO_PKG_VERSION")),
                    t.msi_current.into(),
                    t,
                    false,
                )
                .await;
            }
            return Ok(());
        }
    };
    let title = format!(
        "Rikka {} → {}",
        env!("CARGO_PKG_VERSION"),
        offer.asset.version
    );
    let notes = offer
        .asset
        .notes
        .as_deref()
        .unwrap_or("")
        .chars()
        .take(500)
        .collect::<String>();
    if !prompt(title, format!("{}\n\n{notes}", t.msi_question), t, true).await {
        return Ok(());
    }
    let status = global::<Status>();
    let progress = Arc::new(AtomicU64::new(0));
    let counter = progress.clone();
    let job = blocking(move || download(offer, counter));
    while !job.is_finished() {
        status.set(Status(Some(format!(
            "{} {}%",
            t.msi_downloading,
            progress.load(Ordering::Relaxed)
        ))));
        timer(Duration::from_millis(250)).await;
    }
    let work = job.await??;
    status.set(Status(Some(t.msi_install.into())));
    blocking(move || -> Result<()> {
        start_worker(work.path(), beta)?;
        let _ = work.keep();
        Ok(())
    })
    .await??;
    desktop::quit();
    Ok(())
}
