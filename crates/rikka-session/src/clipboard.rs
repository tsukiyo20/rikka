//! One authenticated stream in the opposite opening direction to pointer input.
//! Offers contain a channel-local serial only. A request can fetch exactly the
//! offered revision, never arbitrary clipboard history or a later local copy.
use super::{Arc, Duration, Result};
use clipboard_rs::{
    Clipboard, ClipboardContent as Content, ClipboardContext, ContentFormat as Format,
};
use quinn::Connection;
use std::{
    collections::BTreeSet,
    sync::{
        LazyLock, Mutex, RwLock,
        atomic::{AtomicBool, Ordering},
    },
};

static EXCLUDED_APPS: LazyLock<RwLock<BTreeSet<String>>> =
    LazyLock::new(|| RwLock::new(BTreeSet::new()));

pub(super) fn set_excluded_apps(apps: &[super::AppIdentity]) {
    if let Ok(mut guard) = EXCLUDED_APPS.write() {
        guard.clear();
        for app in apps {
            guard.insert(app.key().to_owned());
        }
    }
}

fn is_app_excluded(fg: Option<&str>, excluded: &BTreeSet<String>) -> bool {
    fg.is_some_and(|key| excluded.contains(key))
}

fn foreground_excluded() -> bool {
    let excluded = match EXCLUDED_APPS.read() {
        Ok(guard) if !guard.is_empty() => guard,
        _ => return false,
    };
    let fg = super::windows::foreground();
    is_app_excluded(fg.as_deref(), &excluded)
}

const LIMIT: usize = 16 * 1024 * 1024;
mod codec;
pub(crate) mod lazy;
mod protocol;
pub use codec::{RemoteClipKind, RemoteClipPreview};
use codec::{decode, decode_plain_text, encode, raw_file_payload, summarize};
use protocol::run;

#[derive(Clone, Debug)]
pub(super) struct RemoteClipData {
    pub payload: Vec<u8>,
    pub preview: RemoteClipPreview,
}

pub(super) struct Channel {
    pub local: u64,
    pub remote: u64,
    generation: u64,
    pub board: Board,
    auto_apply: Arc<AtomicBool>,
    remote_slot: Arc<Mutex<Option<RemoteClipData>>>,
    worker: Option<Worker>,
}
impl Default for Channel {
    fn default() -> Self {
        Self {
            local: 0,
            remote: 0,
            generation: 0,
            board: Board::default(),
            auto_apply: Arc::new(AtomicBool::new(true)),
            remote_slot: Arc::new(Mutex::new(None)),
            worker: None,
        }
    }
}
struct Worker {
    peer: u64,
    valid: Arc<AtomicBool>,
    ready: Arc<AtomicBool>,
    task: tokio::task::JoinHandle<()>,
}
impl Drop for Worker {
    fn drop(&mut self) {
        self.valid.store(false, Ordering::Release);
        self.task.abort();
    }
}
impl Channel {
    pub fn ready(&self) -> bool {
        self.worker
            .as_ref()
            .is_some_and(|w| w.ready.load(Ordering::Acquire) && !w.task.is_finished())
    }
    pub fn remote_preview(&self) -> Option<RemoteClipPreview> {
        self.remote_slot
            .lock()
            .ok()
            .and_then(|g| g.as_ref().map(|d| d.preview.clone()))
    }
    pub fn remote_payload(&self) -> Option<Vec<u8>> {
        self.remote_slot
            .lock()
            .ok()
            .and_then(|g| g.as_ref().map(|d| d.payload.clone()))
    }
    pub fn clear_remote(&self) {
        if let Ok(mut g) = self.remote_slot.lock() {
            *g = None;
        }
    }
    pub fn update(
        &mut self,
        conn: &Connection,
        open: bool,
        allowed: bool,
        auto_apply: bool,
        notify: &Arc<tokio::sync::Notify>,
    ) {
        self.auto_apply.store(auto_apply, Ordering::Release);
        if !allowed {
            self.local = 0;
            self.worker = None;
            self.clear_remote();
            return;
        }
        if self.local == 0 {
            self.generation += 1;
            self.local = self.generation;
        }
        if self.remote == 0 {
            self.worker = None;
            self.clear_remote();
            return;
        }
        if self
            .worker
            .as_ref()
            .is_some_and(|w| w.peer == self.remote && !w.task.is_finished())
        {
            return;
        }
        self.worker = None;
        let valid = Arc::new(AtomicBool::new(true));
        let ready = Arc::new(AtomicBool::new(false));
        let (local, peer) = (self.local, self.remote);
        let (c, live, status) = (conn.clone(), valid.clone(), ready.clone());
        let board = self.board.clone();
        let auto = self.auto_apply.clone();
        let slot = self.remote_slot.clone();
        let changed = notify.clone();
        let task = tokio::spawn(async move {
            while c.close_reason().is_none() && live.load(Ordering::Acquire) {
                if let Err(err) = run(
                    &c, open, local, peer, &status, &live, &board, &auto, &slot, &changed,
                )
                .await
                    && c.close_reason().is_none()
                    && live.load(Ordering::Acquire)
                {
                    tracing::warn!(error = %err, "clipboard sync stream ended; retrying");
                }
                status.store(false, Ordering::Release);
                tokio::time::sleep(Duration::from_millis(750)).await;
            }
        });
        self.worker = Some(Worker {
            peer,
            valid,
            ready,
            task,
        });
    }
}

fn allowed(board: &ClipboardContext) -> bool {
    !board.has(Format::Files) && unrestricted(board)
}
fn unrestricted(board: &ClipboardContext) -> bool {
    !foreground_excluded()
        && ![
            "org.nspasteboard.ConcealedType",
            "org.nspasteboard.TransientType",
            "org.nspasteboard.AutoGeneratedType",
            "com.agilebits.onepassword",
            "ExcludeClipboardContentFromMonitorProcessing",
            "CanIncludeInClipboardHistory",
            "CanUploadToCloudClipboard",
        ]
        .iter()
        .any(|name| board.has(Format::Other((*name).to_string())))
}
// Never export another peer's write. Serialize the final change-count check
// with writes from other peers, but keep all OS work off the input runtime.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ImportGuard {
    rev: u64,
    digest: Option<[u8; 32]>,
}

static IMPORT: Mutex<Option<ImportGuard>> = Mutex::new(None);

fn payload_digest(data: &[u8]) -> [u8; 32] {
    let mut out = [0u8; 32];
    let d = ring::digest::digest(&ring::digest::SHA256, data);
    out.copy_from_slice(d.as_ref());
    out
}

/// Retry transient OS clipboard lock failures (common on Windows right after Ctrl+C
/// when Explorer, Office, or Clipboard History briefly holds OpenClipboard).
fn retry_clipboard<T>(mut op: impl FnMut() -> Result<T>) -> Result<T> {
    let mut last_err = None;
    for attempt in 0..4 {
        match op() {
            Ok(v) => return Ok(v),
            Err(err) => {
                last_err = Some(err);
                if attempt < 3 {
                    std::thread::sleep(Duration::from_millis(15));
                }
            }
        }
    }
    Err(last_err.unwrap())
}
fn revision() -> u64 {
    #[cfg(target_os = "macos")]
    {
        objc2::rc::autoreleasepool(|_| {
            objc2_app_kit::NSPasteboard::generalPasteboard().changeCount() as u64
        })
    }
    #[cfg(windows)]
    {
        // SAFETY: `GetClipboardSequenceNumber` is a stateless Win32 query that
        // takes no arguments and returns the current clipboard sequence number.
        unsafe { windows_sys::Win32::System::DataExchange::GetClipboardSequenceNumber() as u64 }
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        0
    }
}
#[cfg(target_os = "macos")]
pub(super) static PASTEBOARD_LOCK: Mutex<()> = Mutex::new(());

/// Writes plain text directly to the local OS clipboard (serialized and
/// Objective-C exception-safe on macOS).
pub fn write_local_text(text: String) -> Result<()> {
    let run = move || -> Result<()> {
        let board = ClipboardContext::new()?;
        board.set_text(text)?;
        Ok(())
    };
    #[cfg(target_os = "macos")]
    {
        let _guard = PASTEBOARD_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        objc2::rc::autoreleasepool(|_| {
            match objc2::exception::catch(std::panic::AssertUnwindSafe(run)) {
                Ok(res) => res,
                Err(exc) => {
                    let detail = exc
                        .map(|e| e.to_string())
                        .unwrap_or_else(|| "unknown Objective-C exception".into());
                    Err(format!("macOS clipboard Objective-C exception: {detail}").into())
                }
            }
        })
    }
    #[cfg(not(target_os = "macos"))]
    {
        run()
    }
}

pub(super) async fn native<T: Send + 'static>(
    work: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T> {
    tokio::task::spawn_blocking(move || {
        #[cfg(target_os = "macos")]
        {
            // `NSPasteboard::generalPasteboard()` is not thread-safe; concurrent
            // calls mutate its internal type cache and throw
            // `__NSFastEnumerationMutationHandler` (`NSGenericException`).
            let _guard = PASTEBOARD_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            objc2::rc::autoreleasepool(|_| {
                match objc2::exception::catch(std::panic::AssertUnwindSafe(work)) {
                    Ok(res) => res,
                    Err(exc) => {
                        let detail = exc
                            .map(|e| e.to_string())
                            .unwrap_or_else(|| "unknown Objective-C exception".into());
                        tracing::error!(
                            exception = %detail,
                            "caught Objective-C exception in macOS clipboard access"
                        );
                        Err(format!("macOS clipboard Objective-C exception: {detail}").into())
                    }
                }
            })
        }
        #[cfg(not(target_os = "macos"))]
        {
            work()
        }
    })
    .await?
}
#[derive(Clone, Default)]
pub(super) struct Board {
    #[cfg(test)]
    pub simulated: Option<Arc<Mutex<Simulated>>>,
}
#[cfg(test)]
#[derive(Default)]
pub(super) struct Simulated {
    pub rev: u64,
    pub imported: bool,
    pub files: Vec<std::path::PathBuf>,
    pub bytes: Vec<u8>,
    pub exports: u32,
}
impl Board {
    async fn can_offer(&self, now: u64) -> Result<bool> {
        #[cfg(test)]
        if let Some(simulated) = &self.simulated {
            let state = simulated.lock().unwrap();
            return Ok(state.rev == now && !state.imported);
        }
        native(move || {
            retry_clipboard(|| {
                let board = ClipboardContext::new()?;
                let imported_rev = IMPORT.lock().unwrap().map(|g| g.rev);
                Ok(imported_rev != Some(now)
                    && allowed(&board)
                    && [Format::Text, Format::Html, Format::Rtf, Format::Image]
                        .into_iter()
                        .any(|f| board.has(f))
                    && revision() == now)
            })
        })
        .await
    }
    pub(super) async fn current(&self) -> Result<u64> {
        #[cfg(test)]
        if let Some(simulated) = &self.simulated {
            let state = simulated.lock().unwrap();
            return Ok(state.rev);
        }

        native(|| Ok(revision())).await
    }
    async fn export(&self, rev: u64, valid: Arc<AtomicBool>) -> Result<Vec<u8>> {
        #[cfg(test)]
        if let Some(simulated) = &self.simulated {
            let mut state = simulated.lock().unwrap();
            if state.rev == rev && !state.imported && valid.load(Ordering::Acquire) {
                state.exports += 1;
                return Ok(state.bytes.clone());
            }
            return Err("stale".into());
        }
        native(move || {
            retry_clipboard(|| {
                let board = ClipboardContext::new()?;
                let guard = *IMPORT.lock().unwrap();
                if !valid.load(Ordering::Acquire)
                    || guard.is_some_and(|g| g.rev == rev)
                    || !allowed(&board)
                    || revision() != rev
                {
                    return Err("skipped".into());
                }
                let data = encode(&board)?;
                if revision() != rev {
                    return Err("superseded".into());
                }
                if guard.and_then(|g| g.digest) == Some(payload_digest(&data)) {
                    return Err("imported echo".into());
                }
                Ok(data)
            })
        })
        .await
    }
    async fn import(&self, rev: u64, data: Vec<u8>, valid: Arc<AtomicBool>) -> Result<u64> {
        #[cfg(test)]
        if let Some(simulated) = &self.simulated {
            let mut state = simulated.lock().unwrap();
            if state.rev == rev && valid.load(Ordering::Acquire) {
                decode(&data)?;
                state.rev += 1;
                state.bytes = data;
                state.imported = true;
                return Ok(state.rev);
            }
            return Ok(rev);
        }
        native(move || {
            let digest = payload_digest(&data);
            retry_clipboard(|| {
                let mut items = decode(&data)?;
                let board = ClipboardContext::new()?;
                let mut last = IMPORT.lock().unwrap();
                if revision() != rev || !valid.load(Ordering::Acquire) {
                    return Ok(rev);
                }
                let result = if matches!(items.first(), Some(Content::Image(_))) {
                    let Some(Content::Image(image)) = items.pop() else {
                        unreachable!()
                    };
                    board.set_image(image)
                } else {
                    board.set(items)
                };
                result?;
                let after = revision();
                *last = Some(ImportGuard {
                    rev: after,
                    digest: Some(digest),
                });
                Ok(after)
            })
        })
        .await
    }

    /// Explicitly apply a cached remote clipboard payload to the local OS
    /// clipboard on user demand (normal, plain-text-only, or saved as file),
    /// recording the import guard so it never echoes back to peers.
    pub(super) async fn import_cached(
        &self,
        data: Vec<u8>,
        plain_text: bool,
        as_file: bool,
    ) -> Result<()> {
        #[cfg(test)]
        if let Some(simulated) = &self.simulated {
            let out_bytes = if plain_text {
                let text = decode_plain_text(&data)?;
                let mut v = vec![0u8];
                serde_json::to_writer(
                    &mut v,
                    &serde_json::json!({ "text": text, "html": null, "rtf": null }),
                )?;
                v
            } else {
                decode(&data)?;
                data
            };
            let mut state = simulated.lock().unwrap();
            state.rev += 1;
            state.bytes = out_bytes;
            state.imported = true;
            return Ok(());
        }
        native(move || {
            if as_file {
                let (ext, raw) = raw_file_payload(&data)?;
                let path = super::paste_file::save_bytes_as_file(ext, &raw)?;
                return retry_clipboard(|| {
                    let board = ClipboardContext::new()?;
                    set_file_list(&board, vec![path.to_string_lossy().into_owned()])
                });
            }
            if plain_text {
                let text = decode_plain_text(&data)?;
                let digest = payload_digest(text.as_bytes());
                return retry_clipboard(|| {
                    let board = ClipboardContext::new()?;
                    let mut last = IMPORT.lock().unwrap();
                    board.set_text(text.clone())?;
                    let after = revision();
                    *last = Some(ImportGuard {
                        rev: after,
                        digest: Some(digest),
                    });
                    Ok(())
                });
            }
            let digest = payload_digest(&data);
            retry_clipboard(|| {
                let mut items = decode(&data)?;
                let board = ClipboardContext::new()?;
                let mut last = IMPORT.lock().unwrap();
                let result = if matches!(items.first(), Some(Content::Image(_))) {
                    let Some(Content::Image(image)) = items.pop() else {
                        unreachable!()
                    };
                    board.set_image(image)
                } else {
                    board.set(items)
                };
                result?;
                let after = revision();
                *last = Some(ImportGuard {
                    rev: after,
                    digest: Some(digest),
                });
                Ok(())
            })
        })
        .await
    }
}
pub(super) fn set_file_list(board: &ClipboardContext, paths: Vec<String>) -> Result<()> {
    let mut last = IMPORT.lock().unwrap();
    board.set_files(paths)?;
    *last = Some(ImportGuard {
        rev: revision(),
        digest: None,
    });
    Ok(())
}

#[cfg(all(not(test), any(windows, target_os = "macos")))]
pub(super) fn record_file_import(rev: u64) {
    let mut last = IMPORT.lock().unwrap();
    *last = Some(ImportGuard { rev, digest: None });
}
impl Board {
    pub(super) async fn file_paths(&self, rev: u64) -> Result<Vec<std::path::PathBuf>> {
        #[cfg(test)]
        if let Some(sim) = &self.simulated {
            let state = sim.lock().unwrap();
            return Ok(if !state.imported && state.rev == rev {
                state.files.clone()
            } else {
                vec![]
            });
        }
        native(move || {
            let board = ClipboardContext::new()?;
            if IMPORT.lock().unwrap().map(|g| g.rev) == Some(rev)
                || revision() != rev
                || !board.has(Format::Files)
                || !unrestricted(&board)
            {
                return Ok(vec![]);
            }
            let paths = board.get_files()?;
            if revision() != rev {
                return Ok(vec![]);
            }
            Ok(paths.into_iter().map(Into::into).collect())
        })
        .await
    }

    pub(super) async fn publish_files(
        &self,
        dir: tempfile::TempDir,
        roots: Vec<std::path::PathBuf>,
        expected: u64,
        halt: Arc<AtomicBool>,
        staged: super::files::Staged,
    ) -> Result<()> {
        // Use manifest order and never copy unrelated files added by the OS.
        let files: Vec<_> = roots.iter().map(|root| dir.path().join(root)).collect();
        #[cfg(test)]
        if let Some(sim) = &self.simulated {
            let mut state = sim.lock().unwrap();
            if state.rev != expected || halt.load(Ordering::Acquire) {
                return Err("superseded".into());
            }
            state.files = files;
            state.imported = true;
            state.rev += 1;
            *staged.lock().unwrap() = Some(dir);
            return Ok(());
        }
        native(move || {
            let paths = files
                .into_iter()
                .map(|p| Ok(p.to_str().ok_or("invalid local path")?.to_owned()))
                .collect::<Result<Vec<_>>>()?;
            let board = ClipboardContext::new()?;
            let mut last = IMPORT.lock().unwrap();
            if revision() != expected || halt.load(Ordering::Acquire) {
                return Err("superseded".into());
            }
            board.set_files(paths)?;
            *last = Some(ImportGuard {
                rev: revision(),
                digest: None,
            });
            drop(last);
            *staged.lock().unwrap() = Some(dir);
            Ok(())
        })
        .await
    }
}

#[cfg(test)]
#[tokio::test]
async fn imported_files_follow_manifest_order_and_exclude_unlisted_entries() -> Result<()> {
    let sim = Arc::new(Mutex::new(Simulated::default()));
    let board = Board {
        simulated: Some(sim.clone()),
    };
    let dir = tempfile::tempdir()?;
    let paths = ["z", "a"].map(|name| dir.path().join(name));
    std::fs::write(dir.path().join(".DS_Store"), "metadata")?;
    for p in &paths {
        std::fs::write(p, "file")?;
    }
    let staged = super::files::Staged::default();
    board
        .publish_files(
            dir,
            vec!["z".into(), "a".into()],
            0,
            Default::default(),
            staged.clone(),
        )
        .await?;
    assert_eq!(sim.lock().unwrap().files, paths);
    assert!(board.file_paths(1).await?.is_empty());
    Ok(())
}

#[cfg(test)]
#[test]
fn excluded_foreground_app_blocks_clipboard_sync() {
    let mut excluded = BTreeSet::new();
    excluded.insert("app-1password".to_owned());
    assert!(is_app_excluded(Some("app-1password"), &excluded));
    assert!(!is_app_excluded(Some("app-browser"), &excluded));
    assert!(!is_app_excluded(None, &excluded));
}

#[cfg(all(test, target_os = "macos"))]
#[tokio::test]
async fn concurrent_macos_pasteboard_queries_are_serialized() -> Result<()> {
    let mut tasks = Vec::new();
    for _ in 0..16 {
        tasks.push(tokio::spawn(async {
            native(|| {
                let board = ClipboardContext::new()?;
                let _ = board.has(Format::Text);
                Ok(revision())
            })
            .await
        }));
    }
    for task in tasks {
        let _ = task.await??;
    }
    Ok(())
}
