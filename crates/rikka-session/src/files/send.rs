//! Prepare local selections and send manifests, content and drag commits.
use super::*;

enum Prepared {
    Snapshot(batch::Source),
    Deferred(lazy::Selected),
}
impl Work {
    pub(super) async fn send(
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
        const FAST_DRAG_LIMIT: u64 = 50 * 1024 * 1024;
        let total = self.status.borrow().total;
        let pace_bulk = !(gesture.is_some() && total <= FAST_DRAG_LIMIT);
        let mut pacer = super::qos::AdaptivePacer::new(&self.conn);
        let mut left = total - skip;
        while left > 0 {
            let n = left.min(CHUNK as u64) as usize;
            file.read_exact(&mut buf[..n]).await?;
            timeout(IDLE, tx.write_all(&buf[..n])).await??;
            self.status.send_modify(|s| s.done += n as u64);
            left -= n as u64;
            if pace_bulk {
                // Gentle AIMD pacing for bulk transfers; <= 50 MiB cross-screen
                // drags run unthrottled so drops land immediately while QUIC
                // stream/datagram priorities keep input ahead.
                pacer.pace(n, &self.conn).await;
            }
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
}
