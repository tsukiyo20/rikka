//! MSI installations share the signed NSH feed but never unpack the portable ZIP.
use super::feed::{DOWNLOAD_TIMEOUT, Offer, get, transient};
use super::installer::{self, Result};
use super::progress;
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
fn start_worker(path: &Path, beta: bool) -> Result<std::process::Child> {
    launch_worker(path, if beta { "beta" } else { "stable" })
}

pub(super) fn launch_worker(path: &Path, mode: &str) -> Result<std::process::Child> {
    let target = path.parent().ok_or("No cache directory")?.join(WORKER);
    let mut source = fs::File::open(worker().ok_or("Missing update worker")?)?;
    let mut copy = tempfile::NamedTempFile::new_in(path)?;
    std::io::copy(&mut source, &mut copy)?;
    drop(copy.persist(&target)?);
    let mut child = Command::new(target)
        .current_dir(path)
        .arg(std::process::id().to_string())
        .arg(mode)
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
        return Err("Update worker did not start. rikka is still running.".into());
    }
    Ok(child)
}

pub(super) async fn run(offer: Offer, beta: bool, t: &'static Strings) -> Result<()> {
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
    if !super::schedule::can_restart(t).await {
        return Ok(());
    }
    super::recovery::mark(&version, true)?;
    let (mut child, work) =
        blocking(move || -> Result<_> { Ok((start_worker(work.path(), beta)?, work)) }).await??;
    progress::stage(t.update_install);
    timer(Duration::from_millis(100)).await;
    // Signature and MSI validation may take seconds. The helper is still
    // waiting for our process handle, so we can cancel it before quitting.
    if super::schedule::transferring() {
        blocking(move || -> Result<()> {
            child.kill()?;
            child.wait()?;
            drop(work);
            Ok(())
        })
        .await??;
        super::schedule::transfer_notice(t).await;
        return Ok(());
    }
    let _ = work.keep();
    // Flush shutdown, stop optional input service so Rikka.exe is unlocked, and
    // clear session.lock before quitting for the MSI worker.
    let _ = blocking(crate::service::stop_for_update).await;
    let _ = blocking(crate::stop_network).await;
    desktop::quit();
    Ok(())
}
