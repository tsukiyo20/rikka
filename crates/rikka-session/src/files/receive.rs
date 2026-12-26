//! Validate manifests, authorize offers, resume staged data and publish verified files.
use super::*;

impl Work {
    pub(super) async fn receive(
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
        if matches!(self.mode, OFFER | DROP) {
            info.phase = FilePhase::Incoming;
            self.status.send_replace(info);
            tokio::select! {
                r=timeout(WAIT,accept)=>r??,
                _=rx.read_chunk(1,true)=>return Err("offer withdrawn or premature data".into()),
            }
        } else {
            self.status.send_replace(info);
        }
        let base = if revision.is_some()
            || self.mode == DRAG
            || (self.mode == DROP && dest == DropDestination::Continuous)
        {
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
        let destination = base.clone();
        tokio::task::spawn_blocking(move || space::receive(&destination, total, done)).await??;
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
            let keep_in_place = pending.is_some() || dest == DropDestination::Continuous;
            let (folder, paths) = tokio::task::spawn_blocking(move || {
                if halt.load(Ordering::Acquire) {
                    return Err("cancelled".into());
                }
                dest.publish(dir, roots, keep_in_place)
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
