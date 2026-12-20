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
pub use landing::DropDestination;
mod direct;
mod drag;
mod lazy;
pub use lazy::FilePromise;
pub(super) const LAZY: u8 = 0xf6;
pub use drag::{DragState, DragTicket};
pub(super) const DRAG: u8 = 0xf5;
pub(super) use direct::{Direct, Staged};
pub(super) const COPY: u8 = 0xf3;
pub(super) const DROP: u8 = 0xf4;
const AUTO_LIMIT: u64 = 256 * 1024 * 1024;
const BYTES_PER_SECOND: u64 = 8 * 1024 * 1024;
async fn pace(bytes: usize) {
    tokio::time::sleep(Duration::from_secs_f64(
        bytes as f64 / BYTES_PER_SECOND as f64,
    ))
    .await;
}
const CHUNK: usize = 64 * 1024;
const MANIFEST: usize = 512 * 1024;
const WAIT: Duration = Duration::from_secs(120);
const IDLE: Duration = Duration::from_secs(30);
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
    pub incoming_copy: bool,
    pub phase: FilePhase,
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
pub(super) struct Job {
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
}
impl Job {
    pub fn running(&self) -> bool {
        !self.task.is_finished()
    }
}
impl Drop for Job {
    fn drop(&mut self) {
        self.halt.store(true, Ordering::Release);
        self.task.abort();
    }
}
enum Prepared {
    Snapshot(batch::Source),
    Deferred(lazy::Selected),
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

    async fn send(
        &self,
        action: FileAction,
        reply: oneshot::Receiver<RecvStream>,
        revision: Option<u64>,
        gesture: Option<(u64, oneshot::Receiver<()>)>,
    ) -> Result<()> {
        let halt = self.halt.clone();
        let automatic = self.mode != OFFER;
        let lazy = cfg!(any(windows, target_os = "macos")) && self.lazy_files && gesture.is_some();
        let source = clipboard::native(move || {
            use clipboard_rs::{Clipboard, ClipboardContext};
            let paths = match action {
                FileAction::Paste => ClipboardContext::new()?
                    .get_files()?
                    .into_iter()
                    .map(PathBuf::from)
                    .collect(),
                FileAction::Send(paths) => paths,
                FileAction::Drop(uris) | FileAction::EdgeDrop(_, uris) => uris
                    .into_iter()
                    .map(|uri| {
                        let url = url::Url::parse(&uri)?;
                        if url.host_str().is_some() {
                            return Err("remote path".into());
                        }
                        url.to_file_path().map_err(|_| "invalid file URL".into())
                    })
                    .collect::<Result<Vec<_>>>()?,
                _ => return Err("invalid action".into()),
            };
            if lazy
                && let [path] = paths.as_slice()
                && let Some(file) = lazy::Selected::open(path)?
            {
                return Ok(Prepared::Deferred(file));
            }
            batch::Source::scan(paths, &halt, automatic).map(Prepared::Snapshot)
        })
        .await?;
        let batch = match source {
            Prepared::Snapshot(batch) => batch,
            Prepared::Deferred(file) => {
                return self
                    .send_lazy(file, reply, gesture.ok_or("missing gesture")?)
                    .await;
            }
        };
        if let Some(rev) = revision
            && self.board.current().await? != rev
        {
            return Err("superseded".into());
        }
        let data = serde_json::to_vec(&batch.items)?;
        if data.len() > MANIFEST {
            return Err("manifest too large".into());
        }
        let mut info = self.status.borrow().clone();
        batch::describe(&batch.items, &mut info)?;
        info.phase = FilePhase::Waiting;
        self.status.send_replace(info);
        let mut tx = timeout(IDLE, self.stream(self.mode)).await??;
        if let Some((epoch, _)) = &gesture {
            tx.write_all(&epoch.to_be_bytes()).await?;
        }
        timeout(IDLE, tx.write_all(&(data.len() as u32).to_be_bytes())).await??;
        timeout(IDLE, tx.write_all(&data)).await??;
        let mut rx = tokio::select! {
            r=timeout(WAIT,reply)=>r??,
            _=tx.stopped()=>return Err("offer declined".into()),
        };
        let mut offset = [0; 8];
        timeout(IDLE, rx.read_exact(&mut offset)).await??;
        let skip = u64::from_be_bytes(offset);
        if skip > self.status.borrow().total {
            return Err("invalid offset".into());
        }
        self.status.send_modify(|s| {
            s.phase = FilePhase::Sending;
            s.done = skip;
        });
        let mut buf = vec![0; CHUNK];
        let mut file = tokio::fs::File::from_std(batch.data);
        file.seek(std::io::SeekFrom::Start(skip)).await?;
        let mut left = self.status.borrow().total - skip;
        while left > 0 {
            let n = left.min(CHUNK as u64) as usize;
            file.read_exact(&mut buf[..n]).await?;
            timeout(IDLE, tx.write_all(&buf[..n])).await??;
            self.status.send_modify(|s| s.done += n as u64);
            left -= n as u64;
            // Pace even on an uncongested LAN, at most 8 MiB/s per peer.
            pace(n).await;
        }
        if let Some((_, mut release)) = gesture {
            let mut ready = [0];
            timeout(WAIT, rx.read_exact(&mut ready)).await??;
            if ready != [2] {
                return Err("drag rejected".into());
            }
            match release.try_recv() {
                Ok(()) => {}
                Err(oneshot::error::TryRecvError::Empty) => {
                    tx.write_all(&[2]).await?;
                    timeout(WAIT, release).await??;
                }
                Err(_) => return Err("drag cancelled".into()),
            }
            tx.write_all(&[1]).await?;
        }
        tx.finish()?;
        self.phase(FilePhase::Verifying);
        let mut ack = [0];
        timeout(Duration::from_secs(600), rx.read_exact(&mut ack)).await??;
        if ack != [1] {
            return Err("not confirmed".into());
        }
        Ok(())
    }

    async fn receive(
        &self,
        mut rx: RecvStream,
        accept: oneshot::Receiver<()>,
        downloads: Option<PathBuf>,
        dest: DropDestination,
    ) -> Result<()> {
        let mut epoch = [0; 8];
        if self.mode == DRAG {
            timeout(IDLE, rx.read_exact(&mut epoch)).await??;
        }
        let mut len = [0; 4];
        timeout(IDLE, rx.read_exact(&mut len)).await??;
        let len = u32::from_be_bytes(len) as usize;
        if len > MANIFEST {
            return Err("oversized list".into());
        }
        let mut data = vec![0; len];
        timeout(IDLE, rx.read_exact(&mut data)).await??;
        let items: Vec<batch::Item> = serde_json::from_slice(&data)?;
        let mut info = self.status.borrow().clone();
        batch::describe(&items, &mut info)?;
        let total = info.total;
        if self.mode != OFFER && total > AUTO_LIMIT {
            return Err("automatic transfer too large".into());
        }
        let revision = if self.mode == COPY {
            Some(self.board.current().await?)
        } else {
            None
        };
        if self.mode == OFFER {
            info.phase = FilePhase::Incoming;
            self.status.send_replace(info);
            tokio::select! {
                r=timeout(WAIT,accept)=>r??,
                _=rx.read_chunk(1,true)=>return Err("offer withdrawn or premature data".into()),
            }
        } else {
            self.status.send_replace(info);
        }
        let base = if revision.is_some() {
            std::env::temp_dir()
        } else {
            dest.directory(downloads)?
        };
        let hash: [u8; 32] = ring::digest::digest(&ring::digest::SHA256, &data)
            .as_ref()
            .try_into()?;
        let partial = self.partial.clone();
        let file = tokio::task::spawn_blocking(move || -> Result<_> {
            let mut slot = partial.lock().unwrap();
            if let Some((key, file)) = slot.as_ref()
                && *key == hash
            {
                return Ok(file.try_clone()?);
            }
            let file = tempfile::tempfile()?;
            *slot = Some((hash, file.try_clone()?));
            Ok(file)
        })
        .await??;
        let mut file = tokio::fs::File::from_std(file);
        let mut done = file.seek(std::io::SeekFrom::End(0)).await?;
        if done > total {
            return Err("bad partial".into());
        }
        let mut tx = timeout(IDLE, self.stream(REPLY)).await??;
        tx.write_all(&done.to_be_bytes()).await?;
        self.status.send_modify(|s| {
            s.phase = FilePhase::Receiving;
            s.done = done;
        });
        let mut buf = vec![0; CHUNK];
        while done < total {
            let n = (total - done).min(CHUNK as u64) as usize;
            timeout(IDLE, rx.read_exact(&mut buf[..n])).await??;
            file.write_all(&buf[..n]).await?;
            file.flush().await?;
            done += n as u64;
            self.status.send_modify(|s| s.done = done);
        }
        if self.mode != DRAG && timeout(IDLE, rx.read_chunk(1, true)).await??.is_some() {
            return Err("trailing bytes".into());
        }
        self.phase(FilePhase::Verifying);
        let file = file.into_std().await;
        self.partial.lock().unwrap().take();
        let halt = self.halt.clone();
        let roots = batch::roots(&items);
        let dir = tokio::task::spawn_blocking(move || batch::unpack(file, &items, &base, &halt))
            .await??;
        if self.halt.load(Ordering::Acquire) {
            return Err("cancelled".into());
        }
        if let Some(revision) = revision {
            self.board
                .publish_files(dir, roots, revision, self.halt.clone(), self.staged.clone())
                .await?;
            self.phase(FilePhase::Copied);
        } else {
            let mut native = matches!(
                dest,
                DropDestination::Application | DropDestination::Continuous
            );
            let mut pending = None;
            if self.mode == DRAG {
                tx.write_all(&[2]).await?;
                let mut signal = [0];
                timeout(IDLE, rx.read_exact(&mut signal)).await??;
                if signal == [2] {
                    let focus = self.focus.clone().ok_or("no input")?;
                    let epoch = u64::from_be_bytes(epoch);
                    let valid = self.receiving_epoch;
                    let ticket = DragTicket::new(
                        Arc::new(move || valid(&focus, epoch)),
                        epoch,
                        self.rejected.clone(),
                        self.ready.clone(),
                    );
                    let paths = roots.iter().map(|r| dir.path().join(r)).collect();
                    self.status
                        .send_modify(|s| s.flight = Some((ticket.clone(), paths)));
                    pending = Some(drag::Pending(ticket));
                    self.ready.notify_one();
                    timeout(WAIT, rx.read_exact(&mut signal)).await??;
                }
                if signal != [1] || timeout(IDLE, rx.read_chunk(1, true)).await??.is_some() {
                    return Err("uncommitted drop".into());
                }
            }
            let halt = self.halt.clone();
            let (folder, paths) = tokio::task::spawn_blocking(move || {
                if halt.load(Ordering::Acquire) {
                    return Err("cancelled".into());
                }
                dest.publish(dir, roots)
            })
            .await??;
            if let Some(ticket) = pending {
                native = !ticket.0.release();
            }
            self.status.send_modify(|s| {
                s.flight = None;
                s.folder = Some(folder);
                s.received = paths;
                s.native_drop = native;
            });
        }
        tx.write_all(&[1]).await?;
        tx.finish()?;
        Ok(())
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
        if matches!(mode, DRAG | LAZY)
            && (!a.direct.continuous
                || self.vault.options.drop_destinations.get(&id)
                    != Some(&DropDestination::Continuous)
                || !self
                    .shares
                    .get(&id)
                    .is_some_and(|s| drag::permits(&s.stop, sending)))
        {
            return;
        }
        if mode == LAZY && !a.direct.lazy_files {
            return;
        }
        if mode != OFFER && !a.direct.enabled {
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
                .unwrap_or_default()
        } else {
            DropDestination::Downloads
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
            if result.is_err() {
                work.status.send_modify(|s| s.flight = None);
            }
            let saved = work.status.borrow().folder.is_some();
            work.phase(if result.is_ok() || saved {
                FilePhase::Done
            } else {
                FilePhase::Failed
            });
        });
        self.files.insert(
            id,
            Job {
                rejected,
                generation: a.generation,
                sending,
                mode,
                status,
                task,
                token,
                halt,
                partial,
                release,
                reply: sending.then_some(reply),
                accept: (!sending).then_some(accept),
            },
        );
    }
    pub(super) fn file_stream(&mut self, id: Id, tag: u8, token: u64, stream: RecvStream) {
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
            FileAction::Accept(n) | FileAction::Cancel(n) | FileAction::Copy(n) => n,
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
}
