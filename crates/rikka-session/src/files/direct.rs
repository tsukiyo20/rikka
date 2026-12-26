//! One mutually selected file peer. Each new grant starts with a fresh
//! clipboard baseline, including reconnects. Never relay an imported list.
use super::*;
pub(crate) type Staged = Arc<Mutex<Option<tempfile::TempDir>>>;
#[derive(Default)]
pub(crate) struct Direct {
    pub lazy_files: bool,
    pub lazy_clip: bool,
    pub edge_drop: Option<bool>,
    pub continuous: bool,
    pub uris: Option<Vec<String>>,
    pub remote: bool,
    pub enabled: bool,
    pub watch: bool,
    pub hover: bool,
    pub preview: bool,
    grant: u64,
    live: Arc<AtomicBool>,
}
impl Drop for Direct {
    fn drop(&mut self) {
        self.live.store(false, Ordering::Release);
    }
}

fn watch_files(tasks: &mut JoinSet<Event>, id: Id, a: &Active, mut last: Option<u64>) {
    #[cfg(test)]
    const POLL_INTERVAL: Duration = Duration::from_millis(80);
    #[cfg(not(test))]
    const POLL_INTERVAL: Duration = Duration::from_millis(450);

    let generation = a.generation;
    let grant = a.direct.grant;
    let live = a.direct.live.clone();
    let board = a.clip.board.clone();
    tasks.spawn(async move {
        if last.is_some() {
            tokio::time::sleep(POLL_INTERVAL).await;
        }
        while live.load(Ordering::Acquire) {
            if let Ok(now) = board.current().await {
                if last.is_some_and(|old| old != now)
                    && let Ok(paths) = board.file_paths(now).await
                    && !paths.is_empty()
                {
                    return Event::FileCopy(id, generation, grant, now, paths);
                }
                last = Some(now);
            }
            tokio::time::sleep(POLL_INTERVAL).await;
        }
        Event::FileCopy(id, generation, grant, 0, vec![])
    });
}
impl Hub {
    pub(crate) fn file_hover(&mut self, id: &Id, n: u64, on: bool) {
        let edge_drag = self.vault.options.edge_drag_drop;
        if let Some(a) = self
            .live
            .get_mut(id)
            .filter(|a| (a.direct.enabled || (edge_drag && a.files)) && a.generation == n)
            && let Some(share) = self.shares.get(id)
        {
            let active = on && share.stop.drop_zone().is_some();
            a.direct.hover = active;
            if !active {
                share.stop.drop_target.crossing.store(0, Ordering::Release);
            }
            share
                .stop
                .drop_target
                .hovered
                .store(active, Ordering::Release);
        }
    }
    pub(crate) fn sync_direct(&mut self, tasks: &mut JoinSet<Event>) {
        for (id, a) in &mut self.live {
            let trusted_connected =
                a.state == State::Connected && a.files && self.vault.trusted.contains_key(id);
            let enabled = trusted_connected
                && a.direct.remote
                && self.vault.options.direct_files.as_ref() == Some(id);
            let lazy_watch = trusted_connected
                && a.clip.remote != 0
                && a.direct.lazy_clip
                && self.vault.options.clipboard.contains(id);
            let watch = enabled || lazy_watch;
            a.direct.enabled = enabled;
            if watch != a.direct.watch {
                a.direct.watch = watch;
                a.direct.hover = false;
                a.direct.live.store(false, Ordering::Release);
                a.direct.grant += 1;
                if watch {
                    a.direct.live = Arc::new(AtomicBool::new(true));
                    watch_files(tasks, id.clone(), a, None);
                }
            }
        }
        self.lazy_clips.retain(|id, job| {
            self.live.get(id).is_some_and(|a| {
                a.generation == job.generation
                    && a.state == State::Connected
                    && a.files
                    && a.clip.remote != 0
                    && a.direct.lazy_clip
                    && self.vault.options.clipboard.contains(id)
            })
        });
        let edge_drag = self.vault.options.edge_drag_drop;
        self.files.retain(|id, job| {
            job.mode == OFFER
                || !job.running()
                || self.live.get(id).is_some_and(|a| {
                    a.generation == job.generation
                        && (a.direct.enabled
                            || (edge_drag
                                && a.files
                                && ((a.direct.continuous && matches!(job.mode, DRAG | LAZY))
                                    || (job.mode == DROP
                                        && a.direct.edge_drop == Some(true)
                                        && self.shares.get(id).is_some_and(|s| {
                                            drag::permits(&s.stop, job.sending)
                                        })))))
                })
        });
    }
    pub(crate) fn copied_files(
        &mut self,
        id: Id,
        generation: u64,
        grant: u64,
        rev: u64,
        paths: Vec<PathBuf>,
        tasks: &mut JoinSet<Event>,
    ) {
        let Some(a) = self
            .live
            .get(&id)
            .filter(|a| a.generation == generation && a.direct.watch && a.direct.grant == grant)
        else {
            return;
        };
        let use_lazy =
            a.clip.remote != 0 && a.direct.lazy_clip && self.vault.options.clipboard.contains(&id);
        let use_legacy = a.direct.enabled;
        if use_lazy {
            watch_files(tasks, id.clone(), a, Some(rev));
            self.start_lazy_clip(id, paths, rev);
            return;
        }
        if !use_legacy {
            return;
        }
        // Legacy eager direct-files fallback for older peers without lazy_clip.
        if self.files.get(&id).is_some_and(Job::running) {
            watch_files(tasks, id, a, Some(rev.wrapping_sub(1)));
            return;
        }
        watch_files(tasks, id.clone(), a, Some(rev));
        self.start_file(id, Start::Copy(paths, rev));
    }
}
