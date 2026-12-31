//! On-demand ("lazy") cross-screen file clipboard transfer.
//!
//! Copying files on Computer A sends only a 2-byte item count over `CLIP_LAZY`
//! (zero file bytes read or transferred). Computer B registers a native OS
//! delayed-rendering clipboard entry (`CF_HDROP` / `NSPasteboardTypeFileURL`)
//! so right-click Paste and Ctrl+V / Cmd+V light up immediately. Only when the
//! user actually pastes does Computer B send `[FETCH]` over `CLIP_REPLY`,
//! triggering a verified `batch` transfer into a staged temporary directory.

use super::*;
use crate::clipboard::lazy::{ClipCompletion, ClipPromise, install_lazy_files};

pub(crate) const CLIP_LAZY: u8 = 0xf7;
pub(crate) const CLIP_REPLY: u8 = 0xf8;

const FETCH: u8 = 1;
const DONE: u8 = 2;
const MAX_CLIP_ITEMS: usize = 1024;
const LAZY_OFFER_TTL: Duration = Duration::from_secs(30 * 60);

pub(crate) struct LazyClipJob {
    pub(crate) token: u64,
    pub(crate) generation: u64,
    halt: Arc<AtomicBool>,
    task: tokio::task::JoinHandle<()>,
    pub(crate) reply: Option<oneshot::Sender<RecvStream>>,
}

impl LazyClipJob {
    pub(crate) fn abort(self) {
        drop(self);
    }
}

impl Drop for LazyClipJob {
    fn drop(&mut self) {
        self.halt.store(true, Ordering::Release);
        self.task.abort();
    }
}

async fn open_tagged(conn: &Connection, tag: u8, token: u64) -> Result<SendStream> {
    let mut tx = conn.open_uni().await?;
    tx.set_priority(-20)?;
    let mut head = [0; 9];
    head[0] = tag;
    head[1..].copy_from_slice(&token.to_be_bytes());
    tx.write_all(&head).await?;
    Ok(tx)
}

pub(crate) fn spawn_send(
    conn: Connection,
    token: u64,
    generation: u64,
    paths: Vec<PathBuf>,
    board: clipboard::Board,
    rev: u64,
) -> LazyClipJob {
    let halt = Arc::new(AtomicBool::new(false));
    let (reply_tx, reply_rx) = oneshot::channel();
    let job_halt = halt.clone();
    let task = tokio::spawn(async move {
        if let Err(err) = send_lazy_clip(conn, token, paths, board, rev, reply_rx, job_halt).await {
            tracing::warn!(error = %err, "lazy clipboard send failed");
        }
    });
    LazyClipJob {
        token,
        generation,
        halt,
        task,
        reply: Some(reply_tx),
    }
}

pub(crate) fn spawn_receive(
    conn: Connection,
    token: u64,
    generation: u64,
    rx: RecvStream,
    staged: Staged,
) -> LazyClipJob {
    let halt = Arc::new(AtomicBool::new(false));
    let job_halt = halt.clone();
    let task = tokio::spawn(async move {
        if let Err(err) = receive_lazy_clip(conn, token, rx, staged, job_halt).await {
            tracing::warn!(error = %err, "lazy clipboard receive failed");
        }
    });
    LazyClipJob {
        token,
        generation,
        halt,
        task,
        reply: None,
    }
}

async fn send_lazy_clip(
    conn: Connection,
    token: u64,
    paths: Vec<PathBuf>,
    board: clipboard::Board,
    rev: u64,
    reply: oneshot::Receiver<RecvStream>,
    halt: Arc<AtomicBool>,
) -> Result<()> {
    if paths.is_empty() || paths.len() > MAX_CLIP_ITEMS {
        return Ok(());
    }
    let count = paths.len() as u16;
    let mut tx = timeout(IDLE, open_tagged(&conn, CLIP_LAZY, token)).await??;
    timeout(IDLE, tx.write_all(&count.to_be_bytes())).await??;

    // Wait passively until the remote user actually pastes (sends [FETCH])
    // or the offer is superseded / expires. Zero file bytes are read until then.
    let mut rx = tokio::select! {
        r = timeout(LAZY_OFFER_TTL, reply) => r??,
        _ = tx.stopped() => return Ok(()),
    };
    let mut sig = [0u8; 1];
    timeout(LAZY_OFFER_TTL, rx.read_exact(&mut sig)).await??;
    if sig[0] != FETCH || halt.load(Ordering::Acquire) {
        return Ok(());
    }
    // Only fulfill if the local clipboard hasn't already moved on to something else.
    if board.current().await? != rev {
        return Err("clipboard changed before paste".into());
    }

    tracing::info!(
        count = paths.len(),
        "remote peer requested lazy clipboard files"
    );
    let scan_halt = halt.clone();
    let batch =
        tokio::task::spawn_blocking(move || batch::Source::scan(paths, &scan_halt, true)).await??;
    let manifest = serde_json::to_vec(&batch.items)?;
    if manifest.len() > MANIFEST {
        return Err("lazy clipboard manifest too large".into());
    }
    let mut info = Transfer::default();
    batch::describe(&batch.items, &mut info)?;
    if info.total > AUTO_LIMIT {
        return Err("lazy clipboard selection exceeds auto limit".into());
    }
    timeout(IDLE, tx.write_all(&(manifest.len() as u32).to_be_bytes())).await??;
    timeout(IDLE, tx.write_all(&manifest)).await??;

    let mut file = tokio::fs::File::from_std(batch.data);
    file.seek(std::io::SeekFrom::Start(0)).await?;
    let mut buf = vec![0u8; CHUNK];
    let mut pacer = super::qos::AdaptivePacer::new(&conn);
    let mut left = info.total;
    while left > 0 {
        if halt.load(Ordering::Acquire) {
            return Err("cancelled".into());
        }
        let n = left.min(CHUNK as u64) as usize;
        file.read_exact(&mut buf[..n]).await?;
        timeout(IDLE, tx.write_all(&buf[..n])).await??;
        left -= n as u64;
        pacer.pace(n, &conn).await;
    }
    tx.finish()?;
    let mut done = [0u8; 1];
    let _ = timeout(IDLE, rx.read_exact(&mut done)).await;
    Ok(())
}

async fn receive_lazy_clip(
    conn: Connection,
    token: u64,
    mut rx: RecvStream,
    staged: Staged,
    halt: Arc<AtomicBool>,
) -> Result<()> {
    let mut count_bytes = [0u8; 2];
    timeout(IDLE, rx.read_exact(&mut count_bytes)).await??;
    let count = u16::from_be_bytes(count_bytes) as usize;
    if count == 0 || count > MAX_CLIP_ITEMS {
        return Err("invalid lazy clipboard count".into());
    }

    let (promise, completion): (ClipPromise, ClipCompletion) = ClipPromise::pair(count);
    let guard = halt.clone();
    tokio::task::spawn_blocking(move || {
        if guard.load(Ordering::Acquire) {
            return Err(crate::Error::from("cancelled"));
        }
        install_lazy_files(promise)
    })
    .await??;
    tracing::debug!(count, "registered native lazy clipboard offer");

    // Wait passively until the user actually clicks Paste / presses Ctrl+V or Cmd+V,
    // or until either side cancels/replaces the clipboard.
    let demanded = tokio::select! {
        ok = completion.wait_demand() => ok,
        _ = tokio::time::sleep(LAZY_OFFER_TTL) => false,
        chunk = rx.read_chunk(1, true) => {
            let _ = chunk;
            false
        }
    };
    if !demanded || halt.load(Ordering::Acquire) {
        return Ok(());
    }

    tracing::info!(count, "local paste triggered on-demand file fetch");
    let mut tx = timeout(IDLE, open_tagged(&conn, CLIP_REPLY, token)).await??;
    timeout(IDLE, tx.write_all(&[FETCH])).await??;

    let mut len_bytes = [0u8; 4];
    timeout(IDLE, rx.read_exact(&mut len_bytes)).await??;
    let len = u32::from_be_bytes(len_bytes) as usize;
    if len == 0 || len > MANIFEST {
        return Err("invalid lazy clipboard manifest".into());
    }
    let mut manifest = vec![0u8; len];
    timeout(IDLE, rx.read_exact(&mut manifest)).await??;
    let items: Vec<batch::Item> = serde_json::from_slice(&manifest)?;
    let mut info = Transfer::default();
    batch::describe(&items, &mut info)?;
    let total = info.total;
    if total > AUTO_LIMIT {
        return Err("lazy clipboard payload too large".into());
    }

    let base = std::env::temp_dir();
    let space_base = base.clone();
    tokio::task::spawn_blocking(move || space::receive(&space_base, total, 0)).await??;
    let tmp = tokio::task::spawn_blocking(tempfile::tempfile).await??;
    let mut file = tokio::fs::File::from_std(tmp);
    let mut buf = vec![0u8; CHUNK];
    let mut done = 0u64;
    while done < total {
        if halt.load(Ordering::Acquire) {
            return Err("cancelled".into());
        }
        let n = (total - done).min(CHUNK as u64) as usize;
        timeout(IDLE, rx.read_exact(&mut buf[..n])).await??;
        file.write_all(&buf[..n]).await?;
        done += n as u64;
    }
    file.flush().await?;
    let std_file = file.into_std().await;
    let unpack_halt = halt.clone();
    let roots = batch::roots(&items);
    let dir =
        tokio::task::spawn_blocking(move || batch::unpack(std_file, &items, &base, &unpack_halt))
            .await??;
    let paths: Vec<PathBuf> = roots.iter().map(|r| dir.path().join(r)).collect();
    if halt.load(Ordering::Acquire) || completion.is_cancelled() {
        return Ok(());
    }
    *staged.lock().unwrap() = Some(dir);
    completion.finish(Some(paths));
    let _ = timeout(IDLE, tx.write_all(&[DONE])).await;
    let _ = tx.finish();
    Ok(())
}
