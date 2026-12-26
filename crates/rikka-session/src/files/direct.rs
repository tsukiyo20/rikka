//! One mutually selected file peer. Each new grant starts with a fresh
//! clipboard baseline, including reconnects. Never relay an imported list.
use super::*;
pub(crate) type Staged = Arc<Mutex<Option<tempfile::TempDir>>>;
#[derive(Default)]
pub(crate) struct Direct {
    pub lazy_files: bool,
    pub continuous: bool,
    pub uris: Option<Vec<String>>,
    pub remote: bool,
    pub enabled: bool,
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
            let enabled = a.state == State::Connected
                && a.files
                && a.direct.remote
                && self.vault.trusted.contains_key(id)
                && self.vault.options.direct_files.as_ref() == Some(id);
            if enabled != a.direct.enabled {
                a.direct.enabled = enabled;
                a.direct.hover = false;
                a.direct.live.store(false, Ordering::Release);
                a.direct.grant += 1;
                if enabled {
                    a.direct.live = Arc::new(AtomicBool::new(true));
                    watch_files(tasks, id.clone(), a, None);
                }
            }
        }
        let edge_drag = self.vault.options.edge_drag_drop;
        self.files.retain(|id, job| {
            job.mode == OFFER
                || !job.running()
                || self.live.get(id).is_some_and(|a| {
                    a.generation == job.generation
                        && (a.direct.enabled
                            || (edge_drag
                                && a.files
                                && a.direct.continuous
                                && matches!(job.mode, DRAG | LAZY)))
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
            .filter(|a| a.generation == generation && a.direct.enabled && a.direct.grant == grant)
        else {
            return;
        };
        // One file lane per peer. While it is busy, resample only the latest
        // revision rather than queuing a history of clipboard contents.
        if self.files.get(&id).is_some_and(Job::running) {
            watch_files(tasks, id, a, Some(rev.wrapping_sub(1)));
            return;
        }
        watch_files(tasks, id.clone(), a, Some(rev));
        self.start_file(id, Start::Copy(paths, rev));
    }
}
