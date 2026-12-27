//! Connection-scoped screen lock protocol. A short round trip bounds the age
//! of a commit on both ends without assuming synchronized system clocks.
use super::*;
use serde::{Deserialize, Serialize};
pub(super) const TAG: u8 = 0xfa;
const TTL: Duration = Duration::from_secs(3);
const WAIT: Duration = Duration::from_secs(8);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LockResult {
    Pending,
    Confirmed,
    Denied,
    Failed,
    Unconfirmed,
    Legacy,
}

#[derive(Debug, Serialize, Deserialize)]
pub(super) enum Message {
    Prepare(u64),
    Ready(u64),
    Commit(u64),
    Result(u64, LockResult),
}

#[derive(Default)]
pub(super) struct PeerLock {
    pub allowed: Option<bool>,
    legacy_in: Option<u64>,
    pub legacy_out: u64,
    // These slots are dropped with the authenticated connection.
    outgoing: Option<(u64, Instant)>,
    sent: Option<u64>,
    highest: u64,
    pub(super) prepared: Option<(u64, Instant)>,
    waiting: Option<u64>,
}
#[derive(Default)]
pub(super) struct Locks {
    seq: u64,
    pub(super) batch: u64,
    pub(super) pending: Option<u64>,
    pub(super) locked: bool,
    // Even a late OS event belongs to the requested lock until unlock.
    requested: bool,
    pub results: BTreeMap<Id, LockResult>,
}
impl Locks {
    fn timer(&mut self, tasks: &mut JoinSet<Event>) -> u64 {
        self.seq += 1;
        let k = self.seq;
        tasks.spawn(async move {
            tokio::time::sleep(WAIT).await;
            Event::LockTimeout(k)
        });
        k
    }
}
fn send(a: &Active, msg: Message, tasks: &mut JoinSet<Event>) {
    let conn = a.conn.clone();
    tasks.spawn(async move {
        let write = async {
            let mut bytes = vec![TAG];
            bytes.extend(serde_json::to_vec(&msg)?);
            let mut stream = conn.open_uni().await?;
            stream.write_all(&bytes).await?;
            stream.finish()?;
            Ok::<_, Error>(())
        };
        if !matches!(timeout(TTL, write).await, Ok(Ok(()))) {
            tracing::warn!("screen lock control write failed");
        }
        Event::SceneWake
    });
}
fn dispatch(a: &mut Active, tasks: &mut JoinSet<Event>) -> LockResult {
    let Some((k, start)) = a.screen.outgoing else {
        return LockResult::Unconfirmed;
    };
    if start.elapsed() > TTL {
        return LockResult::Unconfirmed;
    }
    match a.screen.allowed {
        Some(true) => {
            send(a, Message::Prepare(k), tasks);
            LockResult::Pending
        }
        Some(false) => LockResult::Denied,
        None if a.screen.legacy_in.is_some() => {
            a.screen.legacy_out += 1;
            LockResult::Legacy
        }
        None => LockResult::Pending,
    }
}
impl Hub {
    pub(super) fn broadcast_lock(&mut self, manual: bool, tasks: &mut JoinSet<Event>) {
        let k = self.locks.timer(tasks);
        self.locks.batch = k;
        self.locks.results.clear();
        for (id, a) in &mut self.live {
            if a.state != State::Connected || !self.vault.trusted.contains_key(id) {
                continue;
            }
            a.screen.sent = None;
            a.screen.outgoing = Some((k, Instant::now()));
            self.locks.results.insert(id.clone(), dispatch(a, tasks));
        }
        if manual {
            self.locks
                .results
                .insert(String::new(), LockResult::Pending);
            self.start_lock(tasks);
        }
    }
    pub(super) fn lock_capability(
        &mut self,
        id: &Id,
        allowed: Option<bool>,
        epoch: u64,
        tasks: &mut JoinSet<Event>,
    ) {
        let a = self.live.get_mut(id).unwrap();
        let first = a.screen.legacy_in.is_none();
        let old = a.screen.legacy_in.unwrap_or(epoch);
        a.screen.legacy_in = Some(old.max(epoch));
        a.screen.allowed = allowed;
        if first && a.screen.outgoing.is_some() {
            self.locks.results.insert(id.clone(), dispatch(a, tasks));
        }
        // Older peers cannot distinguish automatic and manual requests.
        if allowed.is_none()
            && epoch > old
            && !self.vault.options.block_lock.contains(id)
            && self.vault.trusted.contains_key(id)
        {
            self.start_lock(tasks);
        }
    }
    pub(super) fn screen_message(&mut self, id: Id, msg: Message, tasks: &mut JoinSet<Event>) {
        let a = self.live.get_mut(&id).unwrap();
        if a.state != State::Connected || !self.vault.trusted.contains_key(&id) {
            return;
        }
        let denied = self.vault.options.block_lock.contains(&id);
        match msg {
            Message::Prepare(k) if k > a.screen.highest => {
                a.screen.highest = k;
                a.screen.prepared = None;
                if denied {
                    send(a, Message::Result(k, LockResult::Denied), tasks);
                } else {
                    a.screen.prepared = Some((k, Instant::now()));
                    send(a, Message::Ready(k), tasks);
                }
            }
            Message::Ready(k)
                if a.screen.allowed == Some(true)
                    && self.locks.results.get(&id) == Some(&LockResult::Pending)
                    && a.screen
                        .outgoing
                        .is_some_and(|(n, t)| n == k && t.elapsed() <= TTL) =>
            {
                a.screen.outgoing = None;
                a.screen.sent = Some(k);
                send(a, Message::Commit(k), tasks);
            }
            Message::Commit(k)
                if a.screen
                    .prepared
                    .is_some_and(|(n, t)| n == k && t.elapsed() <= TTL) =>
            {
                a.screen.prepared = None;
                if denied {
                    send(a, Message::Result(k, LockResult::Denied), tasks);
                } else {
                    a.screen.waiting = Some(k);
                    self.start_lock(tasks);
                }
            }
            Message::Result(k, result)
                if (a.screen.sent == Some(k)
                    || (result == LockResult::Denied
                        && a.screen.outgoing.is_some_and(|(n, _)| n == k)))
                    && k == self.locks.batch
                    && self.locks.results.get(&id) == Some(&LockResult::Pending)
                    && matches!(
                        result,
                        LockResult::Confirmed
                            | LockResult::Denied
                            | LockResult::Failed
                            | LockResult::Unconfirmed
                    ) =>
            {
                self.locks.results.insert(id, result);
            }
            _ => {}
        }
    }
    fn start_lock(&mut self, tasks: &mut JoinSet<Event>) {
        self.focus.release_all();
        if self.locks.pending.is_some() {
            return;
        }
        let k = self.locks.timer(tasks);
        self.locks.requested = true;
        self.locks.pending = Some(k);
        let lock = self.lock_fn;
        let start = Instant::now();
        tasks.spawn_blocking(move || {
            if start.elapsed() <= TTL && lock() {
                Event::SceneWake
            } else {
                Event::LockFailed(k)
            }
        });
    }
    fn finish_lock(&mut self, result: LockResult, tasks: &mut JoinSet<Event>) {
        self.locks.pending = None;
        if let Some(local) = self.locks.results.get_mut("")
            && *local == LockResult::Pending
        {
            *local = result;
        }
        for a in self.live.values_mut() {
            if let Some(k) = a.screen.waiting.take() {
                send(a, Message::Result(k, result), tasks);
            }
        }
    }
    pub(super) fn os_locked(&mut self, tasks: &mut JoinSet<Event>) {
        self.focus.release_all();
        let spontaneous = !self.locks.requested && !self.locks.locked;
        self.locks.locked = true;
        self.finish_lock(LockResult::Confirmed, tasks);
        if spontaneous && self.vault.options.sync_lock {
            self.broadcast_lock(false, tasks);
        }
    }
    pub(super) fn os_unlocked(&mut self, tasks: &mut JoinSet<Event>) {
        self.locks.requested = false;
        self.locks.locked = false;
        if self.locks.pending.is_some() {
            self.finish_lock(LockResult::Unconfirmed, tasks);
        }
    }
    pub(super) fn lock_failed(&mut self, k: u64, tasks: &mut JoinSet<Event>) {
        if self.locks.pending == Some(k) {
            self.locks.requested = false;
            self.finish_lock(LockResult::Failed, tasks);
        }
    }
    pub(super) fn lock_timeout(&mut self, k: u64, tasks: &mut JoinSet<Event>) {
        if self.locks.pending == Some(k) {
            self.finish_lock(LockResult::Unconfirmed, tasks);
        }
        if self.locks.batch == k {
            for a in self.live.values_mut() {
                a.screen.outgoing = None;
            }
            for result in self.locks.results.values_mut() {
                if *result == LockResult::Pending {
                    *result = LockResult::Unconfirmed;
                }
            }
        }
    }
}
