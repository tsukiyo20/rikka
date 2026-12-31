//! Two-tier link quality telemetry:
//! - In-memory 2-second ring buffer (5 minutes per peer) for live charts with zero disk I/O.
//! - Batched 30-second aggregated buckets in a dedicated `telemetry.db` SQLite file so
//!   rollback snapshots and settings writes in `rikka.db` never contend with telemetry.
use crate::{Id, Result};
use rusqlite::{Connection, params};
use std::{
    collections::{BTreeMap, VecDeque},
    path::{Path, PathBuf},
    sync::{LazyLock, Mutex},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const TELEMETRY_DB_NAME: &str = "telemetry.db";
const LIVE_RING_CAP: usize = 150; // 5 minutes at 2s cadence
const BUCKET_SECS: u64 = 30;
const PRUNE_INTERVAL: Duration = Duration::from_secs(600);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkSample {
    pub ts: u64,
    pub rtt_ms: u32,
    pub max_rtt_ms: u32,
    pub jitter_ms: u32,
    pub loss_permille: u32,
    pub effective_hz: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TelemetryRange {
    Live5m,
    Hour1,
    Day1,
    Day7,
    Day30,
}

impl TelemetryRange {
    pub const fn window_secs(self) -> u64 {
        match self {
            Self::Live5m => 5 * 60,
            Self::Hour1 => 60 * 60,
            Self::Day1 => 24 * 60 * 60,
            Self::Day7 => 7 * 24 * 60 * 60,
            Self::Day30 => 30 * 24 * 60 * 60,
        }
    }
}

static LIVE_RING: LazyLock<Mutex<BTreeMap<Id, VecDeque<LinkSample>>>> =
    LazyLock::new(|| Mutex::new(BTreeMap::new()));

pub fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn db_path() -> Result<PathBuf> {
    Ok(crate::store::directory()?.join(TELEMETRY_DB_NAME))
}

fn open_db(path: &Path) -> Result<Connection> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let conn = Connection::open(path)?;
    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    conn.busy_timeout(Duration::from_secs(2))?;
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS link_samples (
            peer_id TEXT NOT NULL,
            ts INTEGER NOT NULL,
            rtt_ms INTEGER NOT NULL,
            max_rtt_ms INTEGER NOT NULL,
            jitter_ms INTEGER NOT NULL,
            loss_permille INTEGER NOT NULL,
            effective_hz INTEGER NOT NULL,
            PRIMARY KEY (peer_id, ts)
        ) WITHOUT ROWID;
        CREATE INDEX IF NOT EXISTS idx_link_samples_ts ON link_samples(ts);",
    )?;
    Ok(conn)
}

#[derive(Clone, Debug)]
struct PendingBucket {
    bucket_ts: u64,
    count: u32,
    sum_rtt: u64,
    max_rtt: u32,
    sum_jitter: u64,
    max_loss: u32,
    sum_hz: u64,
}

impl PendingBucket {
    fn new(bucket_ts: u64, sample: &LinkSample) -> Self {
        Self {
            bucket_ts,
            count: 1,
            sum_rtt: u64::from(sample.rtt_ms),
            max_rtt: sample.max_rtt_ms,
            sum_jitter: u64::from(sample.jitter_ms),
            max_loss: sample.loss_permille,
            sum_hz: u64::from(sample.effective_hz),
        }
    }

    fn push(&mut self, sample: &LinkSample) {
        self.count = self.count.saturating_add(1);
        self.sum_rtt = self.sum_rtt.saturating_add(u64::from(sample.rtt_ms));
        self.max_rtt = self.max_rtt.max(sample.max_rtt_ms);
        self.sum_jitter = self.sum_jitter.saturating_add(u64::from(sample.jitter_ms));
        self.max_loss = self.max_loss.max(sample.loss_permille);
        self.sum_hz = self.sum_hz.saturating_add(u64::from(sample.effective_hz));
    }

    fn finish(self) -> LinkSample {
        let n = u64::from(self.count.max(1));
        LinkSample {
            ts: self.bucket_ts,
            rtt_ms: (self.sum_rtt / n) as u32,
            max_rtt_ms: self.max_rtt,
            jitter_ms: (self.sum_jitter / n) as u32,
            loss_permille: self.max_loss,
            effective_hz: (self.sum_hz / n) as u32,
        }
    }
}

/// Session-side telemetry collector that feeds the in-memory ring buffer and
/// batches 30-second aggregated buckets for SQLite persistence.
#[derive(Default)]
pub(super) struct Collector {
    buckets: BTreeMap<Id, PendingBucket>,
    last_prune: Option<Instant>,
}

impl Collector {
    /// Record a 2-second sample into the live ring buffer and return any
    /// completed 30-second bucket ready to persist.
    pub fn record(&mut self, peer_id: &str, sample: LinkSample) -> Option<(Id, LinkSample)> {
        if let Ok(mut ring) = LIVE_RING.lock() {
            let buf = ring.entry(peer_id.to_owned()).or_default();
            if buf.len() >= LIVE_RING_CAP {
                buf.pop_front();
            }
            buf.push_back(sample.clone());
        }
        let bucket_ts = (sample.ts / BUCKET_SECS) * BUCKET_SECS;
        match self.buckets.get_mut(peer_id) {
            Some(existing) if existing.bucket_ts == bucket_ts => {
                existing.push(&sample);
                None
            }
            Some(existing) => {
                let finished = std::mem::replace(existing, PendingBucket::new(bucket_ts, &sample));
                Some((peer_id.to_owned(), finished.finish()))
            }
            None => {
                self.buckets
                    .insert(peer_id.to_owned(), PendingBucket::new(bucket_ts, &sample));
                None
            }
        }
    }

    pub fn should_prune(&mut self, now: Instant) -> bool {
        if self
            .last_prune
            .is_none_or(|last| now.saturating_duration_since(last) >= PRUNE_INTERVAL)
        {
            self.last_prune = Some(now);
            true
        } else {
            false
        }
    }

    pub fn clear_peer(&mut self, peer_id: Option<&str>) {
        match peer_id {
            Some(id) => {
                self.buckets.remove(id);
                if let Ok(mut ring) = LIVE_RING.lock() {
                    ring.remove(id);
                }
            }
            None => {
                self.buckets.clear();
                if let Ok(mut ring) = LIVE_RING.lock() {
                    ring.clear();
                }
            }
        }
    }
}

pub(super) fn persist_batch(
    rows: Vec<(Id, LinkSample)>,
    retention_days: u16,
    prune: bool,
) -> Result<()> {
    if retention_days == 0 {
        return Ok(());
    }
    let path = db_path()?;
    persist_batch_at(&path, &rows, retention_days, prune, now_unix_secs())
}

fn persist_batch_at(
    path: &Path,
    rows: &[(Id, LinkSample)],
    retention_days: u16,
    prune: bool,
    now_ts: u64,
) -> Result<()> {
    if rows.is_empty() && !prune {
        return Ok(());
    }
    let mut conn = open_db(path)?;
    let tx = conn.transaction()?;
    if !rows.is_empty() {
        let mut stmt = tx.prepare_cached(
            "INSERT OR REPLACE INTO link_samples
             (peer_id, ts, rtt_ms, max_rtt_ms, jitter_ms, loss_permille, effective_hz)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        )?;
        for (peer_id, s) in rows {
            stmt.execute(params![
                peer_id,
                s.ts as i64,
                s.rtt_ms,
                s.max_rtt_ms,
                s.jitter_ms,
                s.loss_permille,
                s.effective_hz,
            ])?;
        }
    }
    if prune && retention_days > 0 {
        let cutoff = now_ts.saturating_sub(u64::from(retention_days) * 86_400);
        tx.execute(
            "DELETE FROM link_samples WHERE ts < ?1",
            params![cutoff as i64],
        )?;
    }
    tx.commit()?;
    Ok(())
}

pub(super) fn prune_or_clear_db(retention_days: u16, peer_id: Option<Id>) -> Result<()> {
    let path = db_path()?;
    if !path.exists() {
        return Ok(());
    }
    prune_or_clear_at(&path, retention_days, peer_id.as_deref(), now_unix_secs())
}

fn prune_or_clear_at(
    path: &Path,
    retention_days: u16,
    peer_id: Option<&str>,
    now_ts: u64,
) -> Result<()> {
    let conn = open_db(path)?;
    if let Some(id) = peer_id {
        conn.execute("DELETE FROM link_samples WHERE peer_id = ?1", params![id])?;
    } else if retention_days == 0 {
        conn.execute("DELETE FROM link_samples", [])?;
    } else {
        let cutoff = now_ts.saturating_sub(u64::from(retention_days) * 86_400);
        conn.execute(
            "DELETE FROM link_samples WHERE ts < ?1",
            params![cutoff as i64],
        )?;
    }
    Ok(())
}

/// Read live 2-second samples from the in-memory ring buffer (last ~5 minutes).
pub fn live_link_samples(peer_id: &str) -> Vec<LinkSample> {
    LIVE_RING
        .lock()
        .ok()
        .and_then(|ring| ring.get(peer_id).map(|buf| buf.iter().cloned().collect()))
        .unwrap_or_default()
}

/// Query historical + live link samples for `peer_id` over `range`, downsampled
/// to at most `max_points` while preserving peak RTT and packet loss spikes.
pub fn query_link_history(
    peer_id: &str,
    range: TelemetryRange,
    max_points: usize,
) -> Vec<LinkSample> {
    let cap = max_points.max(2);
    if range == TelemetryRange::Live5m {
        return downsample(live_link_samples(peer_id), cap);
    }
    let now = now_unix_secs();
    let cutoff = now.saturating_sub(range.window_secs());
    let mut rows = db_path()
        .ok()
        .filter(|p| p.exists())
        .and_then(|p| query_db_at(&p, peer_id, cutoff).ok())
        .unwrap_or_default();
    let last_db_ts = rows.last().map_or(0, |s| s.ts);
    for live in live_link_samples(peer_id) {
        if live.ts > last_db_ts && live.ts >= cutoff {
            rows.push(live);
        }
    }
    downsample(rows, cap)
}

fn query_db_at(path: &Path, peer_id: &str, cutoff: u64) -> Result<Vec<LinkSample>> {
    let conn = open_db(path)?;
    let mut stmt = conn.prepare(
        "SELECT ts, rtt_ms, max_rtt_ms, jitter_ms, loss_permille, effective_hz
         FROM link_samples
         WHERE peer_id = ?1 AND ts >= ?2
         ORDER BY ts ASC",
    )?;
    let iter = stmt.query_map(params![peer_id, cutoff as i64], |row| {
        Ok(LinkSample {
            ts: row.get::<_, i64>(0)?.max(0) as u64,
            rtt_ms: row.get(1)?,
            max_rtt_ms: row.get(2)?,
            jitter_ms: row.get(3)?,
            loss_permille: row.get(4)?,
            effective_hz: row.get(5)?,
        })
    })?;
    let mut out = Vec::new();
    for item in iter {
        out.push(item?);
    }
    Ok(out)
}

/// Downsample sorted time-series points into at most `max_points` buckets,
/// averaging RTT/jitter/Hz while preserving peak RTT and peak loss spikes.
pub fn downsample(samples: Vec<LinkSample>, max_points: usize) -> Vec<LinkSample> {
    if samples.len() <= max_points || max_points < 2 {
        return samples;
    }
    let mut out = Vec::with_capacity(max_points);
    let total = samples.len();
    for i in 0..max_points {
        let start = i * total / max_points;
        let end = ((i + 1) * total / max_points).max(start + 1).min(total);
        let slice = &samples[start..end];
        let n = slice.len() as u64;
        let ts = slice[slice.len() - 1].ts;
        let rtt_ms = (slice.iter().map(|s| u64::from(s.rtt_ms)).sum::<u64>() / n) as u32;
        let max_rtt_ms = slice.iter().map(|s| s.max_rtt_ms).max().unwrap_or(0);
        let jitter_ms = (slice.iter().map(|s| u64::from(s.jitter_ms)).sum::<u64>() / n) as u32;
        let loss_permille = slice.iter().map(|s| s.loss_permille).max().unwrap_or(0);
        let effective_hz =
            (slice.iter().map(|s| u64::from(s.effective_hz)).sum::<u64>() / n) as u32;
        out.push(LinkSample {
            ts,
            rtt_ms,
            max_rtt_ms,
            jitter_ms,
            loss_permille,
            effective_hz,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bucket_aggregation_sqlite_roundtrip_and_pruning() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let db = dir.path().join("telemetry.db");
        let mut collector = Collector::default();

        // Two samples in bucket 1000..1030, then a sample in bucket 1030..1060 flushes the first.
        assert!(
            collector
                .record(
                    "peer-a",
                    LinkSample {
                        ts: 1000,
                        rtt_ms: 4,
                        max_rtt_ms: 4,
                        jitter_ms: 1,
                        loss_permille: 0,
                        effective_hz: 1000,
                    }
                )
                .is_none()
        );
        assert!(
            collector
                .record(
                    "peer-a",
                    LinkSample {
                        ts: 1010,
                        rtt_ms: 10,
                        max_rtt_ms: 10,
                        jitter_ms: 3,
                        loss_permille: 15,
                        effective_hz: 500,
                    }
                )
                .is_none()
        );
        let (peer, flushed) = collector
            .record(
                "peer-a",
                LinkSample {
                    ts: 1050,
                    rtt_ms: 6,
                    max_rtt_ms: 6,
                    jitter_ms: 1,
                    loss_permille: 0,
                    effective_hz: 1000,
                },
            )
            .expect("crossing 30s boundary should flush previous bucket");
        assert_eq!(peer, "peer-a");
        assert_eq!(flushed.rtt_ms, 7);
        assert_eq!(flushed.max_rtt_ms, 10);
        assert_eq!(flushed.jitter_ms, 2);
        assert_eq!(flushed.loss_permille, 15);

        persist_batch_at(&db, &[(peer, flushed.clone())], 7, false, 1050)?;
        let rows = query_db_at(&db, "peer-a", 0)?;
        assert_eq!(rows, vec![flushed]);

        // Pruning at 8 days later with 7-day retention removes the old row.
        prune_or_clear_at(&db, 7, None, 1050 + 8 * 86_400)?;
        assert!(query_db_at(&db, "peer-a", 0)?.is_empty());
        Ok(())
    }

    #[test]
    fn downsampling_preserves_latency_and_loss_spikes() {
        let mut samples = Vec::new();
        for i in 0..500u64 {
            let spike = i == 250;
            samples.push(LinkSample {
                ts: 1_700_000_000 + i * 30,
                rtt_ms: if spike { 85 } else { 3 },
                max_rtt_ms: if spike { 85 } else { 3 },
                jitter_ms: if spike { 20 } else { 1 },
                loss_permille: if spike { 40 } else { 0 },
                effective_hz: 1000,
            });
        }
        let reduced = downsample(samples, 100);
        assert_eq!(reduced.len(), 100);
        assert_eq!(reduced.iter().map(|s| s.max_rtt_ms).max(), Some(85));
        assert_eq!(reduced.iter().map(|s| s.loss_permille).max(), Some(40));
    }
}
