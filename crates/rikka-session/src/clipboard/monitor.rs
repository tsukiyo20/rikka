//! One native change-count query per sampling round, independent of peer
//! count. Only revision numbers are shared. Grants, offers and content
//! still use fresh, peer-local checks.
use super::{Board, Duration, Mutex};
use std::sync::{Arc, Weak};
use tokio::sync::watch;

struct Feed {
    samples: watch::Receiver<u64>,
    text_clients: watch::Sender<usize>,
}

static NATIVE: Mutex<Weak<Feed>> = Mutex::new(Weak::new());

pub(crate) struct Monitor {
    owner: Arc<Feed>,
    text: bool,
    updates: watch::Receiver<u64>,
}

impl Board {
    pub(crate) fn monitor(&self, text: bool) -> Monitor {
        #[cfg(test)]
        if self.simulated.is_some() {
            return self.subscribe(&Mutex::default(), text);
        }
        self.subscribe(&NATIVE, text)
    }

    fn subscribe(&self, registry: &Mutex<Weak<Feed>>, text: bool) -> Monitor {
        let mut slot = registry.lock().unwrap();
        let owner = slot.upgrade().unwrap_or_else(|| {
            let (tx, rx) = watch::channel(0);
            let (text_clients, mut demand) = watch::channel(0usize);
            let board = self.clone();
            tokio::spawn(async move {
                loop {
                    let period = if cfg!(test) {
                        80
                    } else if *demand.borrow_and_update() == 0 {
                        450
                    } else if cfg!(target_os = "macos") {
                        150
                    } else {
                        100
                    };
                    tokio::select! {
                        biased;
                        _ = tx.closed() => break,
                        result = demand.changed() => {
                            if result.is_err() { break; }
                        }
                        _ = tokio::time::sleep(Duration::from_millis(period)) => {
                            // Repeat unchanged values so consumers can retry
                            // after a transient native clipboard lock.
                            if let Ok(rev) = board.current().await {
                                tx.send_replace(rev);
                            }
                        }
                    }
                }
            });
            let owner = Arc::new(Feed {
                samples: rx,
                text_clients,
            });
            *slot = Arc::downgrade(&owner);
            owner
        });
        if text {
            owner.text_clients.send_if_modified(|n| {
                *n += 1;
                *n == 1
            });
        }
        let mut updates = owner.samples.clone();
        updates.mark_unchanged();
        Monitor {
            owner,
            text,
            updates,
        }
    }
}

impl Drop for Monitor {
    fn drop(&mut self) {
        if self.text {
            self.owner.text_clients.send_if_modified(|n| {
                *n -= 1;
                *n == 0
            });
        }
    }
}

impl Monitor {
    pub(crate) async fn next(&mut self) -> Option<u64> {
        self.updates.changed().await.ok()?;
        Some(*self.updates.borrow_and_update())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn shared_polling_skips_old_samples_and_stops_with_last_listener() {
        let board = Board {
            simulated: Some(Default::default()),
        };
        let slot = Mutex::default();
        let mut a = board.subscribe(&slot, false);
        board.simulated.as_ref().unwrap().lock().unwrap().rev = 11;
        assert_eq!(a.next().await, Some(11));
        let mut b = board.subscribe(&slot, true);
        assert!(a.updates.same_channel(&b.updates));
        assert!(!b.updates.has_changed().unwrap());
        board.simulated.as_ref().unwrap().lock().unwrap().rev = 12;
        assert_eq!(b.next().await, Some(12));
        assert_eq!(a.next().await, Some(12));
        drop(b);
        assert_eq!(*a.owner.text_clients.borrow(), 0);
        drop(a);
        assert!(slot.lock().unwrap().upgrade().is_none());
    }
}
