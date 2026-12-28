//! Portable Windows and macOS builds use the signed asset selected by Rikka.
//! NSH owns archive validation, staging and the final atomic replacement.
use super::{feed, installer::Result, progress};
use crate::i18n::Strings;
use nsh_core::element::{blocking, timer};
use nsh_updater::{
    Available, Download,
    install::{Installation, Staged},
};
use std::{
    io::{Read, Write},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

pub(super) async fn stage(asset: Available, t: &'static Strings) -> Result<Staged> {
    let total = asset.size;
    let counter = Arc::new(AtomicU64::new(0));
    let worker = counter.clone();
    let job = blocking(move || -> Result<Staged> {
        let dir = super::assets().ok_or("Missing updater assets")?;
        let config = std::fs::read(dir.join(nsh_updater::CONFIG_ASSET))?;
        let app = Installation::current("com.rikka.app", &config)
            .filter(Installation::can_install)
            .ok_or("Not a writable installation")?;
        let payload = download(&asset, &worker)?;
        Ok(app.stage(payload.path())?)
    });
    while !job.is_finished() {
        progress::download(t, counter.load(Ordering::Relaxed), total);
        timer(Duration::from_millis(200)).await;
    }
    job.await?
}

pub(super) async fn finish(staged: Staged) -> Result<()> {
    // On Windows the running executable is moved aside during the swap.
    nsh_core::restart::remember_program();
    blocking(move || staged.finish()).await??;
    Ok(())
}

fn download(asset: &Available, counter: &AtomicU64) -> Result<tempfile::NamedTempFile> {
    let mut payload = tempfile::NamedTempFile::new()?;
    let digest = asset.sha256.as_deref().ok_or("Missing SHA-256")?;
    let size = asset.size.filter(|n| *n > 0).ok_or("Missing size")?;
    let mut hash = Download::new(digest, Some(size));
    let agent = feed::agent(feed::DOWNLOAD_TIMEOUT);
    for attempt in 0..=2 {
        let offset = counter.load(Ordering::Relaxed);
        let result = (|| -> Result<()> {
            let mut request = agent.get(&asset.url).header("Accept-Encoding", "identity");
            if offset > 0 {
                request = request.header("Range", format!("bytes={offset}-"));
            }
            let response = request.call()?;
            let range = response
                .headers()
                .get("Content-Range")
                .and_then(|v| v.to_str().ok());
            if restart(response.status().as_u16(), range, offset, size)? {
                payload = tempfile::NamedTempFile::new()?;
                hash = Download::new(digest, Some(size));
                counter.store(0, Ordering::Relaxed);
            }
            let mut reader = response.into_body().into_reader();
            let mut chunk = [0; 64 * 1024];
            while counter.load(Ordering::Relaxed) < size {
                let n = reader.read(&mut chunk)?;
                if n == 0 {
                    return Err(std::io::Error::from(std::io::ErrorKind::UnexpectedEof).into());
                }
                let received = hash.update(&chunk[..n])?;
                payload.write_all(&chunk[..n])?;
                counter.store(received, Ordering::Relaxed);
            }
            Ok(())
        })();
        match result {
            Err(e) if attempt < 2 && feed::transient(e.as_ref()) => {
                std::thread::sleep(Duration::from_secs(1 << attempt));
            }
            other => {
                other?;
                hash.finish()?;
                payload.flush()?;
                return Ok(payload);
            }
        }
    }
    unreachable!()
}

fn restart(status: u16, range: Option<&str>, offset: u64, size: u64) -> Result<bool> {
    match status {
        200 => Ok(offset > 0),
        206 if offset > 0
            && range == Some(format!("bytes {offset}-{}/{size}", size - 1).as_str()) =>
        {
            Ok(false)
        }
        _ => Err("Unexpected download range".into()),
    }
}

#[test]
fn resume_requires_matching_range_or_clean_restart() {
    assert!(!restart(200, None, 0, 10).unwrap());
    assert!(restart(200, None, 3, 10).unwrap());
    assert!(!restart(206, Some("bytes 3-9/10"), 3, 10).unwrap());
    assert!(restart(206, Some("bytes 1-9/10"), 3, 10).is_err());
    assert!(restart(206, None, 3, 10).is_err());
}
