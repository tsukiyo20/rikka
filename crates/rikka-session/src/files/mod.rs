//! One explicit transfer per paired computer. Offers and replies use separate
//! unidirectional streams, leaving both bidirectional input lanes untouched.
use super::*;
use quinn::{Connection, RecvStream, SendStream};
use std::{
    path::PathBuf,
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
};
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};
mod batch;
mod landing;
mod receive;
mod send;
mod space;
pub use landing::DropDestination;
mod direct;
mod drag;
mod lazy;
mod lazy_clip;
mod qos;
pub use lazy::FilePromise;
pub(super) const LAZY: u8 = 0xf6;
pub use drag::{DragState, DragTicket};
pub(super) use lazy_clip::{CLIP_LAZY, CLIP_REPLY, LazyClipJob};
pub(super) const DRAG: u8 = 0xf5;
pub(super) use direct::{Direct, Staged};
pub(super) const COPY: u8 = 0xf3;
pub(super) const DROP: u8 = 0xf4;
const AUTO_LIMIT: u64 = 256 * 1024 * 1024;
const CHUNK: usize = 64 * 1024;
const MANIFEST: usize = 4 * 1024 * 1024;
const WAIT: Duration = Duration::from_secs(120);
const IDLE: Duration = Duration::from_secs(30);
const PARTIAL_TTL: Duration = Duration::from_secs(600);
pub(super) const OFFER: u8 = 0xf1;
pub(super) const REPLY: u8 = 0xf2;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum FilePhase {
    #[default]
    Preparing,
    Waiting,
    Deferred,
    Incoming,
    Sending,
    Receiving,
    Verifying,
    Done,
    Failed,
    Copied,
}
#[derive(Clone, Default, Debug, PartialEq, Eq)]
pub struct Transfer {
    pub number: u64,
    pub retryable: bool,
    pub incoming_copy: bool,
    pub phase: FilePhase,
    pub disk_full: bool,
    pub name: String,
    pub count: usize,
    pub done: u64,
    pub total: u64,
    pub received: Vec<PathBuf>,
    pub native_drop: bool,
    pub flight: Option<(DragTicket, Vec<PathBuf>)>,
    pub folder: Option<PathBuf>,
}
#[derive(Clone, Debug)]
pub enum FileAction {
    Retry(u64),
    WorkspaceDrop(Vec<String>),
    Send(Vec<PathBuf>),
    Drop(Vec<String>),
    EdgeDrop(u64, Vec<String>),
    Hover(u64, bool),
    Enter(u64, Vec<String>),
    Paste,
    Accept(u64),
    Cancel(u64),
    Copy(u64),
}
type Partial = Arc<Mutex<Option<([u8; 32], std::fs::File)>>>;
// Only manual offers may be repeated. Never replay clipboard or edge gestures.
fn manual_source(start: &Start) -> Option<FileAction> {
    match start {
        Start::Send(FileAction::Send(paths)) if !paths.is_empty() => {
            Some(FileAction::Send(paths.clone()))
        }
        Start::Send(FileAction::WorkspaceDrop(uris)) if !uris.is_empty() => {
            Some(FileAction::WorkspaceDrop(uris.clone()))
        }
        _ => None,
    }
}

pub(super) struct Job {
    retry: Option<FileAction>,
    pub rejected: Arc<AtomicBool>,
    generation: u64,
    sending: bool,
    mode: u8,
    pub status: watch::Sender<Transfer>,
    task: tokio::task::JoinHandle<()>,
    halt: Arc<AtomicBool>,
    token: u64,
    release: Option<(Vec<String>, oneshot::Sender<()>)>,
    reply: Option<oneshot::Sender<RecvStream>>,
    accept: Option<oneshot::Sender<()>>,
    partial: Partial,
    finished_at: Option<Instant>,
}
impl Job {
    pub(super) fn can_retry(&self, generation: u64) -> bool {
        self.retry.is_some() && self.generation == generation && !self.running()
    }
    pub fn running(&self) -> bool {
        !self.task.is_finished()
    }
    pub(super) fn prune_partial(&mut self, now: Instant, ttl: Duration) -> bool {
        if self.running() {
            self.finished_at = None;
            return false;
        }
        if self.retry.is_some()
            && !matches!(
                self.status.borrow().phase,
                FilePhase::Failed | FilePhase::Done
            )
        {
            self.retry = None;
        }
        let since = *self.finished_at.get_or_insert(now);
        if now.saturating_duration_since(since) < ttl {
            return false;
        }
        self.retry = None;
        self.partial
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
            .is_some()
    }
}
impl Drop for Job {
    fn drop(&mut self) {
        self.halt.store(true, Ordering::Release);
        self.task.abort();
    }
}
struct Work {
    lazy_files: bool,
    rejected: Arc<AtomicBool>,
    focus: Option<StopHandle>,
    receiving_epoch: fn(&StopHandle, u64) -> bool,
    ready: Arc<tokio::sync::Notify>,
    mode: u8,
    board: clipboard::Board,
    staged: Staged,
    conn: Connection,
    token: u64,
    status: watch::Sender<Transfer>,
    halt: Arc<AtomicBool>,
    partial: Partial,
}
impl Work {
    fn phase(&self, phase: FilePhase) {
        self.status.send_modify(|s| s.phase = phase);
    }
    async fn stream(&self, tag: u8) -> Result<SendStream> {
        let mut tx = self.conn.open_uni().await?;
        tx.set_priority(-30)?;
        let mut header = [tag; 9];
        header[1..].copy_from_slice(&self.token.to_be_bytes());
        tx.write_all(&header).await?;
        Ok(tx)
    }
}
enum Start {
    Drag(u64, Vec<String>),
    Send(FileAction),
    Receive(u64, RecvStream, u8),
    Copy(Vec<PathBuf>, u64),
}
impl Hub {
    fn start_file(&mut self, id: Id, start: Start) {
        let Some(a) = self.live.get(&id).filter(|a| {
            a.state == State::Connected && a.files && self.vault.trusted.contains_key(&id)
        }) else {
            return;
        };
        let mode = match &start {
            Start::Receive(_, _, tag) => *tag,
            Start::Drag(..) => DRAG,
            Start::Copy(..) => COPY,
            Start::Send(FileAction::EdgeDrop(n, _)) if *n == a.generation => DROP,
            Start::Send(FileAction::EdgeDrop(..)) => return,
            _ => OFFER,
        };
        let sending = !matches!(start, Start::Receive(..));
        let local_continuous = self
            .vault
            .options
            .drop_destinations
            .get(&id)
            .map_or(self.vault.options.edge_drag_drop, |d| {
                *d == DropDestination::Continuous
            });
        let continuous_ok = matches!(mode, DRAG | LAZY)
            && a.direct.continuous
            && local_continuous
            && (a.direct.enabled || (self.vault.options.edge_drag_drop && a.files))
            && self
                .shares
                .get(&id)
                .is_some_and(|s| drag::permits(&s.stop, sending));
        if matches!(mode, DRAG | LAZY) && !continuous_ok {
            return;
        }
        if mode == LAZY && !a.direct.lazy_files {
            return;
        }
        if mode == DROP
            && !sending
            && self
                .shares
                .get(&id)
                .is_some_and(|s| s.stop.block_receive.load(Ordering::Acquire))
        {
            return;
        }
        // A released edge drop has its own bilateral permission and destination.
        // Never promote it to a clipboard grant or a generic Downloads offer.
        let edge_ok = mode == DROP
            && self.vault.options.edge_drag_drop
            && a.direct.edge_drop == Some(true)
            && self
                .shares
                .get(&id)
                .is_some_and(|s| drag::permits(&s.stop, sending));
        if mode != OFFER && !a.direct.enabled && !continuous_ok && !edge_ok {
            return;
        }
        if self.files.get(&id).is_some_and(|j| !j.task.is_finished()) {
            return;
        }
        self.seq += 1;
        let token = match &start {
            Start::Receive(token, ..) => *token,
            _ => self.seq,
        };
        let retry = manual_source(&start);
        let start = match start {
            Start::Send(FileAction::WorkspaceDrop(uris)) => Start::Send(FileAction::Drop(uris)),
            other => other,
        };
        let (status, _view) = watch::channel(Transfer {
            number: self.seq,
            incoming_copy: matches!(start, Start::Receive(_, _, COPY)),
            ..Default::default()
        });
        let halt = Arc::new(AtomicBool::new(false));
        let partial = self
            .files
            .remove(&id)
            .map(|j| j.partial.clone())
            .unwrap_or_default();
        let rejected = Arc::new(AtomicBool::new(false));
        let work = Work {
            lazy_files: a.direct.lazy_files,
            rejected: rejected.clone(),
            receiving_epoch: self.receiving_epoch,
            focus: self.shares.get(&id).map(|s| s.stop.clone()),
            ready: self.drag_ready.clone(),
            mode,
            board: a.clip.board.clone(),
            staged: self.staged.clone(),
            conn: a.conn.clone(),
            token,
            status: status.clone(),
            halt: halt.clone(),
            partial: partial.clone(),
        };
        let (reply, rx) = oneshot::channel();
        let (accept, decision) = oneshot::channel();
        let base = self.downloads.clone();
        let dest = if matches!(mode, DROP | DRAG) {
            self.vault
                .options
                .drop_destinations
                .get(&id)
                .cloned()
                .unwrap_or(
                    if self.vault.options.edge_drag_drop && a.direct.continuous {
                        DropDestination::Continuous
                    } else {
                        DropDestination::Downloads
                    },
                )
        } else {
            self.vault.options.island_destination.clone()
        };
        let (release, wait) = oneshot::channel();
        let release = if let Start::Drag(_, urls) = &start {
            Some((urls.clone(), release))
        } else {
            None
        };
        let task = tokio::spawn(async move {
            let result = match start {
                Start::Drag(epoch, urls) => {
                    work.send(FileAction::Drop(urls), rx, None, Some((epoch, wait)))
                        .await
                }
                Start::Send(action) => work.send(action, rx, None, None).await,
                Start::Copy(paths, rev) => {
                    work.send(FileAction::Send(paths), rx, Some(rev), None)
                        .await
                }
                Start::Receive(_, stream, LAZY) => work.receive_lazy(stream, base).await,
                Start::Receive(_, stream, _) => work.receive(stream, decision, base, dest).await,
            };
            if work.status.borrow().phase == FilePhase::Copied {
                return;
            }
            if let Err(err) = &result {
                let disk_full = err
                    .downcast_ref::<std::io::Error>()
                    .is_some_and(|e| e.kind() == std::io::ErrorKind::StorageFull);
                tracing::warn!(error = %err, mode = work.mode, sending, disk_full, "file transfer failed");
                work.status.send_modify(|s| {
                    s.flight = None;
                    s.disk_full = disk_full;
                });
            }
            let saved = work.status.borrow().folder.is_some();
            work.phase(if result.is_ok() || saved {
                FilePhase::Done
            } else {
                FilePhase::Failed
            });
        });
        let mut accept = (!sending).then_some(accept);
        if !sending
            && matches!(mode, OFFER | DROP)
            && !self.vault.options.confirm_files.contains(&id)
            && let Some(tx) = accept.take()
        {
            let _ = tx.send(());
        }
        self.files.insert(
            id,
            Job {
                retry,
                rejected,
                generation: a.generation,
                sending,
                mode,
                status,
                task,
                token,
                halt,
                partial,
                finished_at: None,
                release,
                reply: sending.then_some(reply),
                accept,
            },
        );
    }
    pub(super) fn start_lazy_clip(&mut self, id: Id, paths: Vec<PathBuf>, rev: u64) {
        let Some(a) = self.live.get(&id).filter(|a| {
            a.state == State::Connected
                && a.files
                && a.direct.lazy_clip
                && a.clip.remote != 0
                && self.vault.options.clipboard.contains(&id)
                && self.vault.trusted.contains_key(&id)
        }) else {
            return;
        };
        if let Some(old) = self.lazy_clips.remove(&id) {
            old.abort();
        }
        self.seq += 1;
        let token = self.seq;
        let job = lazy_clip::spawn_send(
            a.conn.clone(),
            token,
            a.generation,
            paths,
            a.clip.board.clone(),
            rev,
        );
        self.lazy_clips.insert(id, job);
    }

    pub(super) fn file_stream(&mut self, id: Id, tag: u8, token: u64, stream: RecvStream) {
        if tag == CLIP_LAZY {
            let Some(a) = self.live.get(&id).filter(|a| {
                a.state == State::Connected
                    && a.files
                    && a.direct.lazy_clip
                    && a.clip.remote != 0
                    && self.vault.trusted.contains_key(&id)
                    && self.vault.options.clipboard.contains(&id)
            }) else {
                return;
            };
            if let Some(old) = self.lazy_clips.remove(&id) {
                old.abort();
            }
            let job = lazy_clip::spawn_receive(
                a.conn.clone(),
                token,
                a.generation,
                stream,
                self.staged.clone(),
            );
            self.lazy_clips.insert(id, job);
            return;
        }
        if tag == CLIP_REPLY {
            if let Some(job) = self.lazy_clips.get_mut(&id)
                && job.token == token
                && let Some(reply) = job.reply.take()
            {
                let _ = reply.send(stream);
            }
            return;
        }
        if matches!(tag, OFFER | COPY | DROP | DRAG | LAZY) {
            self.start_file(id, Start::Receive(token, stream, tag));
        } else if let Some(job) = self.files.get_mut(&id)
            && job.token == token
            && let Some(reply) = job.reply.take()
        {
            let _ = reply.send(stream);
        }
    }
    pub(super) fn file_action(&mut self, id: Id, action: FileAction) {
        let number = match action {
            FileAction::Retry(n)
            | FileAction::Accept(n)
            | FileAction::Cancel(n)
            | FileAction::Copy(n) => n,
            _ => {
                self.start_file(id, Start::Send(action));
                return;
            }
        };
        let Some(job) = self.files.get_mut(&id) else {
            return;
        };
        let status = job.status.borrow().clone();
        if status.number != number {
            return;
        }
        match action {
            FileAction::Retry(_) => {
                if matches!(status.phase, FilePhase::Failed | FilePhase::Done)
                    && self.vault.trusted.contains_key(&id)
                    && !self.vault.options.all_paused
                    && self
                        .live
                        .get(&id)
                        .is_some_and(|a| job.can_retry(a.generation))
                    && let Some(source) = job.retry.clone()
                {
                    self.start_file(id, Start::Send(source));
                }
            }
            FileAction::Cancel(_) => {
                self.files.remove(&id);
            }
            FileAction::Accept(_) if status.phase == FilePhase::Incoming => {
                if let Some(accept) = job.accept.take() {
                    let _ = accept.send(());
                }
            }
            FileAction::Copy(_) if !status.received.is_empty() => {
                let report = job.status.clone();
                job.task = tokio::spawn(async move {
                    let result = clipboard::native(move || {
                        use clipboard_rs::ClipboardContext;
                        let paths = status
                            .received
                            .into_iter()
                            .map(|p| Ok(p.to_str().ok_or("invalid path")?.to_owned()))
                            .collect::<Result<Vec<_>>>()?;
                        clipboard::set_file_list(&ClipboardContext::new()?, paths)?;
                        Ok(())
                    })
                    .await;
                    if let Err(err) = &result {
                        tracing::warn!(error = %err, "copying received files to clipboard failed");
                    }
                    report.send_modify(|s| {
                        s.phase = if result.is_ok() {
                            FilePhase::Copied
                        } else {
                            FilePhase::Failed
                        }
                    });
                });
            }
            _ => {}
        }
    }
    pub(super) fn prune_stale_partials(&mut self, now: Instant) {
        for job in self.files.values_mut() {
            job.prune_partial(now, PARTIAL_TTL);
        }
    }
}

const STAGING_MAX_AGE: Duration = Duration::from_secs(24 * 60 * 60);

/// Remove `Rikka-*` staging directories in the OS temp directory that are older
/// than 24 hours. Runs once on startup in a background blocking task so active
/// OS drag/clipboard consumers are never interrupted.
pub(crate) fn prune_stale_staging_dirs() {
    let base = std::env::temp_dir();
    let removed = prune_stale_staging_dirs_in(&base, std::time::SystemTime::now(), STAGING_MAX_AGE);
    if removed > 0 {
        tracing::info!(
            removed,
            dir = %base.display(),
            "pruned stale Rikka temp staging directories"
        );
    }
}

fn prune_stale_staging_dirs_in(
    base: &std::path::Path,
    now: std::time::SystemTime,
    max_age: Duration,
) -> usize {
    let Ok(entries) = std::fs::read_dir(base) else {
        return 0;
    };
    let mut removed = 0;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name_str) = name.to_str() else {
            continue;
        };
        // Match `tempfile::Builder::new().prefix("Rikka-")` directories only.
        if !name_str.starts_with("Rikka-") || name_str.len() < 10 {
            continue;
        }
        // `file_type()` does not follow symlinks, avoiding symlink traversal.
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if !ft.is_dir() {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        let Ok(modified) = meta.modified().or_else(|_| meta.created()) else {
            continue;
        };
        if now.duration_since(modified).is_ok_and(|age| age >= max_age) {
            match std::fs::remove_dir_all(entry.path()) {
                Ok(()) => removed += 1,
                Err(err) => {
                    tracing::debug!(
                        path = %entry.path().display(),
                        error = %err,
                        "skipped removing stale Rikka temp staging directory"
                    );
                }
            }
        }
    }
    removed
}

#[cfg(test)]
#[test]
fn stale_temp_staging_dirs_are_pruned_after_max_age() -> Result<()> {
    let root = tempfile::tempdir()?;
    let stale_dir = root.path().join("Rikka-old123");
    let fresh_dir = root.path().join("Rikka-new456");
    let other_dir = root.path().join("Other-old123");
    let rikka_file = root.path().join("Rikka-file78");
    std::fs::create_dir(&stale_dir)?;
    std::fs::write(stale_dir.join("payload.bin"), b"hello")?;
    std::fs::create_dir(&fresh_dir)?;
    std::fs::create_dir(&other_dir)?;
    std::fs::write(&rikka_file, b"not-a-dir")?;

    let now = std::time::SystemTime::now();
    // Pretend `now` is 25h in the future for `stale_dir`, `other_dir`, `rikka_file`,
    // while `fresh_dir` is tested with a 24h threshold against actual `now`.
    assert_eq!(
        prune_stale_staging_dirs_in(root.path(), now, Duration::from_secs(24 * 60 * 60)),
        0
    );
    assert!(stale_dir.exists());

    // Simulate 25 hours elapsed: only `Rikka-*` directories are removed.
    let future = now + Duration::from_secs(25 * 60 * 60);
    let removed =
        prune_stale_staging_dirs_in(root.path(), future, Duration::from_secs(24 * 60 * 60));
    assert_eq!(removed, 2);
    assert!(!stale_dir.exists());
    assert!(!fresh_dir.exists());
    assert!(other_dir.exists());
    assert!(rikka_file.exists());
    Ok(())
}

#[cfg(test)]
#[tokio::test]
async fn stale_partial_file_is_pruned_after_ttl_while_active_job_is_kept() -> Result<()> {
    let make_job = |task: tokio::task::JoinHandle<()>| -> Result<Job> {
        let partial = Arc::new(Mutex::new(Some(([7u8; 32], tempfile::tempfile()?))));
        Ok(Job {
            retry: None,
            rejected: Arc::default(),
            generation: 1,
            sending: false,
            mode: OFFER,
            status: watch::channel(Transfer::default()).0,
            task,
            halt: Arc::default(),
            token: 1,
            release: None,
            reply: None,
            accept: None,
            partial,
            finished_at: None,
        })
    };

    let now = Instant::now();
    let ttl = Duration::from_secs(60);

    // Active job retains its partial file even if polled repeatedly.
    let mut active = make_job(tokio::spawn(std::future::pending::<()>()))?;
    assert!(!active.prune_partial(now, ttl));
    assert!(!active.prune_partial(now + Duration::from_secs(120), ttl));
    assert!(active.partial.lock().unwrap().is_some());

    // Finished/failed job keeps its partial within TTL for resume, then releases it after TTL.
    let done_task = tokio::spawn(async {});
    let _ = done_task.await;
    let finished_task = tokio::spawn(async {});
    while !finished_task.is_finished() {
        tokio::task::yield_now().await;
    }
    let mut finished = make_job(finished_task)?;
    assert!(!finished.prune_partial(now, ttl));
    assert!(!finished.prune_partial(now + Duration::from_secs(30), ttl));
    assert!(finished.partial.lock().unwrap().is_some());
    assert!(finished.prune_partial(now + ttl, ttl));
    assert!(finished.partial.lock().unwrap().is_none());
    Ok(())
}

#[test]
fn only_explicit_offers_are_repeatable() {
    let urls = vec!["file:///tmp/source".to_string()];
    assert!(manual_source(&Start::Send(FileAction::WorkspaceDrop(urls.clone()))).is_some());
    for a in [
        FileAction::Drop(urls.clone()),
        FileAction::EdgeDrop(1, urls),
        FileAction::Paste,
        FileAction::Retry(1),
    ] {
        assert!(manual_source(&Start::Send(a)).is_none());
    }
}
