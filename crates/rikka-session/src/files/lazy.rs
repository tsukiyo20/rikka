//! One regular file. Announce its name and size without reading the contents.
//! Commit and demand are separate gates. A cancelled hover never streams data.
use super::*;
use ring::digest::{Context, SHA256};
use std::{path::Path, sync::Condvar, time::SystemTime};
use tokio::sync::Notify;

/// Files below this threshold stage immediately to a real local file (`NSURL`)
/// so macOS chat/Electron/web apps that do not implement `NSFilePromiseReceiver`
/// accept cross-screen drops directly without falling back to the floating card.
#[cfg(not(test))]
const MIN: u64 = 50 * 1024 * 1024;
#[cfg(test)]
const MIN: u64 = 1024 * 1024;
const HELD: u8 = 2;
const COMMIT: u8 = 1;
const FETCH: u8 = 3;
const READY: u8 = 4;

pub(super) struct Selected {
    file: std::fs::File,
    modified: SystemTime,
    name: String,
    size: u64,
}
impl Selected {
    pub(super) fn open(path: &Path) -> Result<Option<Self>> {
        let meta = path.symlink_metadata()?;
        if !meta.is_file() || meta.len() < MIN {
            return Ok(None);
        }
        #[cfg(windows)]
        if !matches!(path.components().next(),Some(std::path::Component::Prefix(p)) if matches!(p.kind(),std::path::Prefix::Disk(_)|std::path::Prefix::VerbatimDisk(_)))
            || std::os::windows::fs::MetadataExt::file_attributes(&meta) & 0x400 != 0
        {
            return Err("not a local file".into());
        }
        let name = path
            .file_name()
            .and_then(|v| v.to_str())
            .ok_or("invalid file name")?;
        validate(name, meta.len())?;
        if !path.is_absolute() {
            return Err("expected absolute path".into());
        }
        let file = std::fs::File::open(path)?;
        let opened = file.metadata()?;
        if !opened.is_file()
            || opened.len() != meta.len()
            || opened.modified()? != meta.modified()?
        {
            return Err("source changed".into());
        }
        Ok(Some(Self {
            file,
            modified: opened.modified()?,
            name: name.into(),
            size: opened.len(),
        }))
    }
}
fn validate(name: &str, size: u64) -> Result<()> {
    if name.contains('/') || !batch::valid_name(name) || !(MIN..=AUTO_LIMIT).contains(&size) {
        return Err("invalid deferred file".into());
    }
    Ok(())
}

#[derive(Default)]
struct Delivery {
    released: AtomicBool,
    demand: Notify,
    result: Mutex<Option<Option<PathBuf>>>,
    changed: Condvar,
}

#[derive(Clone)]
pub struct FilePromise {
    name: String,
    size: u64,
    data: Arc<Delivery>,
}
impl FilePromise {
    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn size(&self) -> u64 {
        self.size
    }
    // Called only on a native provider worker. Never block AppKit, QUIC or
    // the input hook. Repeated consumers share the same verified local copy.
    pub fn write_to(&self, dest: &Path) -> std::io::Result<()> {
        let parent = dest
            .parent()
            .filter(|p| p.is_absolute())
            .ok_or(std::io::ErrorKind::InvalidInput)?;
        let source = self.materialize().ok_or(std::io::ErrorKind::Interrupted)?;
        let mut stage = tempfile::NamedTempFile::new_in(parent)?;
        let mut file = std::fs::File::open(source)?;
        if std::io::copy(&mut file, &mut stage)? != self.size {
            return Err(std::io::ErrorKind::InvalidData.into());
        }
        stage.persist_noclobber(dest)?;
        Ok(())
    }
    pub fn materialize(&self) -> Option<PathBuf> {
        if !self.data.released.load(Ordering::Acquire) {
            return None;
        }
        self.data.demand.notify_one();
        let guard = self.data.result.lock().ok()?;
        let (result, _) = self
            .data
            .changed
            .wait_timeout_while(guard, Duration::from_secs(600), |r| r.is_none())
            .ok()?;
        result.clone().flatten()
    }
}
struct Completion(Arc<Delivery>);
impl Completion {
    fn finish(&self, path: Option<PathBuf>) {
        if let Ok(mut result) = self.0.result.lock()
            && result.is_none()
        {
            *result = Some(path);
            self.0.changed.notify_all();
        }
    }
}
impl Drop for Completion {
    fn drop(&mut self) {
        self.finish(None)
    }
}

impl Work {
    fn describe_lazy(&self, name: String, size: u64) {
        self.status.send_modify(|s| {
            s.name = name;
            s.count = 1;
            s.total = size;
            s.phase = FilePhase::Deferred;
        });
    }
    pub(super) async fn send_lazy(
        &self,
        source: Selected,
        reply: oneshot::Receiver<RecvStream>,
        (epoch, mut release): (u64, oneshot::Receiver<()>),
    ) -> Result<()> {
        self.describe_lazy(source.name.clone(), source.size);
        let mut tx = timeout(IDLE, self.stream(LAZY)).await??;
        let mut header = Vec::from(epoch.to_be_bytes());
        header.extend(source.size.to_be_bytes());
        header.push(source.name.len() as u8);
        header.extend(source.name.as_bytes());
        timeout(IDLE, tx.write_all(&header)).await??;
        let mut rx = tokio::select! {
            r=timeout(IDLE,reply)=>r??,
            _=tx.stopped()=>return Err("lazy offer declined".into()),
        };
        let mut signal = [0];
        timeout(IDLE, rx.read_exact(&mut signal)).await??;
        if signal != [READY] {
            return Err("missing ready".into());
        }
        match release.try_recv() {
            Ok(()) => {}
            Err(oneshot::error::TryRecvError::Empty) => {
                tx.write_all(&[HELD]).await?;
                timeout(WAIT, release).await??;
            }
            Err(_) => return Err("drag cancelled".into()),
        }
        tx.write_all(&[COMMIT]).await?;
        timeout(WAIT, rx.read_exact(&mut signal)).await??;
        if signal != [FETCH] {
            return Err("missing request".into());
        }
        let mut file = tokio::fs::File::from_std(source.file);
        let unchanged = |m: std::fs::Metadata| {
            m.len() == source.size && m.modified().ok() == Some(source.modified)
        };
        if !unchanged(file.metadata().await?) {
            return Err("source changed".into());
        }
        self.phase(FilePhase::Sending);
        let mut hash = Context::new(&SHA256);
        let mut buf = vec![0; CHUNK];
        let mut pacer = super::qos::AdaptivePacer::new(&self.conn);
        let mut left = source.size;
        while left > 0 {
            let n = left.min(CHUNK as u64) as usize;
            file.read_exact(&mut buf[..n]).await?;
            hash.update(&buf[..n]);
            timeout(IDLE, tx.write_all(&buf[..n])).await??;
            left -= n as u64;
            self.status.send_modify(|s| s.done += n as u64);
            pacer.pace(n, &self.conn).await;
        }
        if !unchanged(file.metadata().await?) {
            return Err("source changed during read".into());
        }
        timeout(IDLE, tx.write_all(hash.finish().as_ref())).await??;
        tx.finish()?;
        self.phase(FilePhase::Verifying);
        timeout(IDLE, rx.read_exact(&mut signal)).await??;
        if signal != [COMMIT] {
            return Err("not confirmed".into());
        }
        Ok(())
    }

    pub(super) async fn receive_lazy(
        &self,
        mut rx: RecvStream,
        downloads: Option<PathBuf>,
    ) -> Result<()> {
        let mut header = [0; 17];
        timeout(IDLE, rx.read_exact(&mut header)).await??;
        let epoch = u64::from_be_bytes(header[..8].try_into()?);
        let size = u64::from_be_bytes(header[8..16].try_into()?);
        let mut bytes = vec![0; header[16] as usize];
        timeout(IDLE, rx.read_exact(&mut bytes)).await??;
        let name = String::from_utf8(bytes)?;
        validate(&name, size)?;
        let base = DropDestination::Downloads.directory(downloads)?;
        self.describe_lazy(name.clone(), size);
        let mut tx = timeout(IDLE, self.stream(REPLY)).await??;
        tx.write_all(&[READY]).await?;
        let mut signal = [0];
        timeout(IDLE, rx.read_exact(&mut signal)).await??;
        let delivery = Completion(Arc::default());
        let mut pending = None;
        if signal == [HELD] {
            let focus = self.focus.clone().ok_or("no input")?;
            let valid = self.receiving_epoch;
            let mut ticket = DragTicket::new(
                Arc::new(move || valid(&focus, epoch)),
                epoch,
                self.rejected.clone(),
                self.ready.clone(),
            );
            ticket.promise = Some(FilePromise {
                name: name.clone(),
                size,
                data: delivery.0.clone(),
            });
            self.status
                .send_modify(|s| s.flight = Some((ticket.clone(), vec![])));
            pending = Some(drag::Pending(ticket));
            self.ready.notify_one();
            timeout(WAIT, rx.read_exact(&mut signal)).await??;
        }
        if signal != [COMMIT] {
            return Err("uncommitted file".into());
        }
        delivery.0.released.store(true, Ordering::Release);
        let mut fallback = true;
        if let Some(ticket) = pending
            && ticket.0.release()
        {
            // Native rejection reuses the verified file-card path. Do not
            // interpret a delayed provider request as an implicit drop.
            let wait = async {
                loop {
                    tokio::select! {
                        _=delivery.0.demand.notified()=>return false,
                        _=tokio::time::sleep(Duration::from_millis(50))=>{
                            if self.rejected.load(Ordering::Acquire){return true}
                        }
                    }
                }
            };
            fallback = tokio::select! {
                r=timeout(Duration::from_secs(90),wait)=>r?,
                _=rx.read_chunk(1,true)=>return Err("sender withdrew".into()),
            };
        }
        self.status.send_modify(|s| {
            s.flight = None;
            s.phase = FilePhase::Receiving;
        });
        let (dir, output) = tokio::task::spawn_blocking(move || -> Result<_> {
            space::single(&base, size)?;
            let dir = tempfile::Builder::new().prefix("Rikka-").tempdir_in(base)?;
            let output = tempfile::NamedTempFile::new_in(dir.path())?;
            Ok((dir, output))
        })
        .await??;
        let (output, temp) = output.into_parts();
        let mut file = tokio::fs::File::from_std(output);
        tx.write_all(&[FETCH]).await?;
        let mut hash = Context::new(&SHA256);
        let mut left = size;
        let mut buf = vec![0; CHUNK];
        while left > 0 {
            let n = left.min(CHUNK as u64) as usize;
            timeout(IDLE, rx.read_exact(&mut buf[..n])).await??;
            file.write_all(&buf[..n]).await?;
            hash.update(&buf[..n]);
            left -= n as u64;
            self.status.send_modify(|s| s.done += n as u64);
        }
        self.phase(FilePhase::Verifying);
        file.flush().await?;
        drop(file);
        let mut digest = [0; 32];
        timeout(IDLE, rx.read_exact(&mut digest)).await??;
        if digest != hash.finish().as_ref()
            || timeout(IDLE, rx.read_chunk(1, true)).await??.is_some()
            || self.halt.load(Ordering::Acquire)
        {
            return Err("invalid deferred body".into());
        }
        let path = dir.path().join(name);
        temp.persist_noclobber(&path)?;
        let folder = dir.keep();
        delivery.finish(Some(path.clone()));
        self.status.send_modify(|s| {
            s.folder = Some(folder);
            s.received = vec![path];
            s.native_drop = fallback;
        });
        tx.write_all(&[COMMIT]).await?;
        tx.finish()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn deferred_offer_requires_one_portable_leaf_and_bounded_size() {
        for name in ["", "a/b", "../b", "a\\b", "NUL.txt", "a:b", "..", "file."] {
            assert!(validate(name, MIN).is_err());
        }
        assert!(validate("项目.txt", MIN - 1).is_err());
        assert!(validate("项目.txt", AUTO_LIMIT + 1).is_err());
        assert!(validate("项目.txt", AUTO_LIMIT).is_ok());
    }
    #[test]
    fn failed_fetch_unblocks_all_waiters() {
        let completion = Completion(Arc::default());
        completion.0.released.store(true, Ordering::Release);
        let file = FilePromise {
            name: "report.pdf".into(),
            size: MIN,
            data: completion.0.clone(),
        };
        let first = file.clone();
        let worker = std::thread::spawn(move || first.materialize());
        drop(completion);
        assert!(worker.join().unwrap().is_none());
        assert!(file.materialize().is_none());
    }
}
