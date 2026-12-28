//! MSI installations share the signed NSH feed but never unpack the portable ZIP.
use super::installer::{self, Result};
use super::progress::{self, prompt};
use crate::i18n::Strings;
use nsh_core::element::{blocking, desktop, timer};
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

struct Offer {
    asset: nsh_updater::Available,
    manifest: Vec<u8>,
    signature: Vec<u8>,
}

struct Timeouts {
    connect: u64,
    read: u64,
    global: u64,
}

const METADATA_TIMEOUT: Timeouts = Timeouts {
    connect: 10,
    read: 15,
    global: 20,
};

const DOWNLOAD_TIMEOUT: Timeouts = Timeouts {
    connect: 15,
    read: 30,
    global: 1800,
};

fn get(url: &str, timeouts: Timeouts) -> Result<impl Read> {
    let agent = ureq::Agent::config_builder()
        .https_only(true)
        .timeout_connect(Some(Duration::from_secs(timeouts.connect)))
        .timeout_recv_response(Some(Duration::from_secs(timeouts.read)))
        .timeout_per_read(Some(Duration::from_secs(timeouts.read)))
        .timeout_global(Some(Duration::from_secs(timeouts.global)))
        .build()
        .new_agent();
    Ok(agent.get(url).call()?.into_body().into_reader())
}

fn metadata(url: &str, max: u64) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    get(url, METADATA_TIMEOUT)?
        .take(max + 1)
        .read_to_end(&mut data)?;
    if data.len() as u64 > max {
        return Err("Update metadata is too large".into());
    }
    Ok(data)
}

fn find(beta: bool, locale: &str) -> Result<Option<Offer>> {
    let value = super::expected().ok_or("Missing release settings")?;
    let mut config = nsh_updater::Config::parse(&serde_json::to_vec(&value)?)?;
    if beta {
        config = config.channel("beta")?;
    }
    let manifest = metadata(&config.manifest_url(), 1024 * 1024)?;
    let signature = metadata(&config.signature_url().ok_or("Missing key")?, 1024)?;
    Ok(
        installer::check(&config, &manifest, &signature, beta)?.map(|mut asset| {
            super::notes::localize(&mut asset, locale, |url| metadata(url, 64 * 1024).ok());
            Offer {
                asset,
                manifest,
                signature,
            }
        }),
    )
}

fn transient(error: &(dyn std::error::Error + Send + Sync + 'static)) -> bool {
    use std::io::ErrorKind::*;
    let network_io = |e: &std::io::Error| {
        matches!(
            e.kind(),
            TimedOut
                | ConnectionReset
                | ConnectionAborted
                | ConnectionRefused
                | BrokenPipe
                | UnexpectedEof
        )
    };
    if let Some(e) = error.downcast_ref::<ureq::Error>() {
        return match e {
            ureq::Error::Io(io) => network_io(io),
            ureq::Error::Timeout(_)
            | ureq::Error::ConnectionFailed
            | ureq::Error::StatusCode(408 | 429 | 500..=599) => true,
            _ => false,
        };
    }
    error
        .downcast_ref::<std::io::Error>()
        .is_some_and(network_io)
}

fn download(offer: Offer, progress: Arc<AtomicU64>) -> Result<tempfile::TempDir> {
    // Each attempt owns a fresh directory and verifier. Never retry an integrity
    // failure or pass a partial installer to the external worker.
    for attempt in 0..=2 {
        match download_once(&offer, &progress) {
            Err(e) if attempt < 2 && transient(e.as_ref()) => {
                crate::diagnostics::update("retry transient download");
                std::thread::sleep(Duration::from_secs(1 << attempt));
                progress.store(0, Ordering::Relaxed);
            }
            result => return result,
        }
    }
    unreachable!()
}
fn download_once(offer: &Offer, progress: &AtomicU64) -> Result<tempfile::TempDir> {
    let cache = dirs::data_local_dir()
        .ok_or("No local data folder")?
        .join("com.rikka.app/updates");
    fs::create_dir_all(&cache)?;
    let work = tempfile::Builder::new().prefix("msi-").tempdir_in(cache)?;
    fs::write(work.path().join("latest.json"), &offer.manifest)?;
    fs::write(work.path().join("latest.json.sig"), &offer.signature)?;
    let file = fs::File::create_new(work.path().join("Rikka.msi"))?;

    installer::copy_verified(
        &offer.asset,
        get(&offer.asset.url, DOWNLOAD_TIMEOUT)?,
        file,
        |n| {
            progress.store(n, Ordering::Relaxed);
        },
    )?;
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
    let mut pipe = child.stdout.take().ok_or("Missing worker response")?;
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    std::thread::spawn(move || {
        let accepted = pipe.read_exact(&mut ready).is_ok() && &ready == b"READY\n";
        let _ = tx.send(accepted);
    });
    if rx.recv_timeout(Duration::from_secs(60)) != Ok(true) {
        // The parent is still running, so the worker cannot have started msiexec.
        let _ = child.kill();
        let _ = child.wait();
        return Err("Update worker did not start. Rikka is still running.".into());
    }
    Ok(())
}

pub(super) async fn run(
    quiet: bool,
    beta: bool,
    t: &'static Strings,
    locale: &'static str,
) -> Result<()> {
    let offer = match blocking(move || find(beta, locale)).await? {
        Ok(Some(offer)) => offer,
        Err(err) if quiet => {
            tracing::warn!(error = %err, beta, "background MSI update check failed");
            crate::diagnostics::update("check unavailable");
            return Ok(());
        }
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
    if !progress::confirm(&offer.asset.version, offer.asset.notes.as_deref(), t).await {
        return Ok(());
    }
    desktop::main_window().show();
    let version = offer.asset.version.clone();
    super::recovery::mark(&version, false)?;
    let total = offer.asset.size;
    progress::download(t, 0, total);
    let progress = Arc::new(AtomicU64::new(0));
    let counter = progress.clone();
    let job = blocking(move || download(offer, counter));
    while !job.is_finished() {
        progress::download(t, progress.load(Ordering::Relaxed), total);
        timer(Duration::from_millis(250)).await;
    }
    let work = job.await??;
    progress::stage(t.update_verify);
    super::recovery::mark(&version, true)?;
    blocking(move || -> Result<()> {
        start_worker(work.path(), beta)?;
        let _ = work.keep();
        Ok(())
    })
    .await??;
    progress::stage(t.update_install);
    timer(Duration::from_millis(100)).await;
    // Flush shutdown, stop optional input service so Rikka.exe is unlocked, and
    // clear session.lock before quitting for the MSI worker.
    let _ = blocking(crate::service::stop_for_update).await;
    let _ = blocking(crate::stop_network).await;
    desktop::quit();
    Ok(())
}

#[test]
fn only_transient_transfer_errors_are_retried() {
    assert!(transient(&ureq::Error::StatusCode(503)));
    assert!(transient(&std::io::Error::from(
        std::io::ErrorKind::ConnectionReset
    )));
    assert!(!transient(&ureq::Error::StatusCode(403)));
    assert!(!transient(&std::io::Error::from(
        std::io::ErrorKind::StorageFull
    )));
    assert!(!transient(&std::io::Error::from(
        std::io::ErrorKind::InvalidData
    )));
}
