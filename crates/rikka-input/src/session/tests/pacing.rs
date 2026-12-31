//! Manual release-mode loopback measurement. No OS cursor or keyboard injection.
use super::*;
use std::time::Instant;
type Event = (u8, u64, u64);
struct Sink(Arc<Mutex<Vec<(Event, Instant)>>>);
impl Sink {
    fn record(&self, f: Frame) {
        let t = Instant::now();
        self.0
            .lock()
            .unwrap()
            .push(((f.kind, f.at.motion.epoch, f.at.motion.seq), t));
    }
}
impl crate::inject::MouseSink for Sink {
    fn inject(&mut self, f: Frame) -> Result<()> {
        self.record(f);
        Ok(())
    }
    fn release_buttons(&mut self) {
        let t = Instant::now();
        self.0.lock().unwrap().push(((EXIT, 0, 0), t));
    }
}
impl crate::inject::KeySink for Sink {
    fn apply(&mut self, f: Frame) -> Result<()> {
        self.record(f);
        Ok(())
    }
    fn release(&mut self) -> Result<()> {
        Ok(())
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "wall clock benchmark, run alone in release mode"]
async fn motion_loopback() -> Result<()> {
    let read =
        |key: &str, default| std::env::var(key).map_or(default, |s| s.parse::<u32>().unwrap());
    let hz = read("TARGET_HZ", 500);
    let input = read("INPUT_HZ", hz);
    let rounds = read("ROUNDS", 150) as usize;
    let span = read("SPAN_MS", 20);
    use crate::{capture::Capture, routing::Routes};
    let (_server, a, _client, b) = quic_pair().await?;
    let mut tx = a.open_uni().await?;
    let screen = Screen {
        width: 1920,
        height: 1080,
    };
    let (sender, mut rx) = mpsc::channel::<Frame>(256);
    let writer = tokio::spawn(async move {
        while let Some(f) = rx.recv().await {
            tx.write_all(&f.bytes()).await.unwrap();
        }
    });
    let log = Arc::new(Mutex::new(Vec::with_capacity(
        rounds * (input as usize * span as usize / 1000 + 5),
    )));
    let output = log.clone();
    let receiver = tokio::spawn(async move {
        let stream = b.accept_uni().await?;
        let stop = StopHandle::new();
        stop.keyboard.store(true, Ordering::Release);
        crate::inject::run(
            &b,
            stream,
            screen,
            Arc::default(),
            stop,
            Sink(output.clone()),
            Sink(output),
        )
        .await
    });
    let ctrl = StopHandle::new();
    ctrl.keyboard.store(true, Ordering::Release);
    let routes = Routes::single(screen, screen, crate::Edge::Right);
    let mut hook = Capture::new(a, sender, ctrl, Arc::default(), routes, hz);
    hook.motion = crate::routing::Motion::start(&hook.routes, (1919, 500));
    let mut stamps = Vec::with_capacity(rounds * (input as usize * span as usize / 1000 + 5));
    let mut exits = Vec::with_capacity(rounds);
    let n = (input * span / 1000) as usize;
    let step = Duration::from_nanos(1_000_000_000 / u64::from(input));
    let start = Instant::now();
    let mut gaps = Vec::new();
    for r in 0..rounds {
        let at = Instant::now();
        assert!(hook.begin((1, 500))?);
        let epoch = hook.epoch;
        stamps.push(((ENTER, epoch, hook.source.snapshot().motion.seq), at));
        for j in 0..n {
            let due = start + step * ((r * n + j + 1) as u32);
            if let Some(left) = due.checked_duration_since(Instant::now()) {
                std::thread::sleep(left);
            }
            let at = Instant::now();
            hook.absolute(if (j / 500).is_multiple_of(2) { 1 } else { -1 }, 0)?;
            let seq = hook.source.snapshot().motion.seq;
            if !hook.dirty {
                gaps.push(at);
            }
            stamps.push(((MOVE, epoch, seq), at));
            if j == n / 4 || j == n * 3 / 4 {
                let kind = if j == n / 4 { KEY_DOWN } else { KEY_UP };
                stamps.push(((kind, epoch, seq), Instant::now()));
                hook.ordered(kind, 30)?;
            }
        }
        exits.push(Instant::now());
        hook.ordered(EXIT, 0)?;
        hook.remote = false;
    }
    let elapsed = start.elapsed().as_secs_f64();
    tokio::time::sleep(Duration::from_millis(150)).await;
    if receiver.is_finished() {
        receiver.await??;
        return Err("early receiver termination".into());
    }
    let emitted = hook.conn.stats().frame_tx.datagram;
    let mut intervals: Vec<_> = gaps.windows(2).map(|p| (p[1] - p[0]).as_micros()).collect();
    intervals.sort_unstable();
    eprintln!(
        "PACE {input} {hz} {span} {:.1} {} {} {} {}",
        emitted as f64 / elapsed,
        intervals[0],
        intervals[intervals.len() / 2],
        intervals[intervals.len() * 99 / 100],
        intervals.last().unwrap()
    );
    let times: std::collections::HashMap<_, _> = stamps.into_iter().collect();
    let mut buckets: [Vec<u64>; 4] = Default::default();
    let mut idx = 0;
    let mut keys: usize = 0;
    for &(event, t) in log.lock().unwrap().iter() {
        let (bucket, at) = match event.0 {
            EXIT => {
                let at = exits[idx];
                idx += 1;
                (1, at)
            }
            ENTER => (0, times[&event]),
            KEY_DOWN | KEY_UP => {
                assert_eq!(
                    event.0,
                    if keys.is_multiple_of(2) {
                        KEY_DOWN
                    } else {
                        KEY_UP
                    }
                );
                keys += 1;
                (2, times[&event])
            }
            MOVE => (3, times[&event]),
            _ => continue,
        };
        buckets[bucket].push(t.duration_since(at).as_micros() as u64);
    }
    assert_eq!((buckets[0].len(), idx, keys), (rounds, rounds, 2 * rounds));
    for (name, mut values) in ["enter", "exit", "key", "motion"].into_iter().zip(buckets) {
        values.sort_unstable();
        let len = values.len();
        eprintln!(
            "LAT {hz} {name} {len} {} {} {} {} {:.1} {:.1} {:.1}",
            values[len / 2],
            values[len * 95 / 100],
            values[len * 99 / 100],
            values[len - 1],
            (n * rounds) as f64 / elapsed,
            emitted as f64 / elapsed,
            len as f64 / elapsed
        );
    }
    writer.abort();

    Ok(())
}

#[tokio::test]
async fn pending_motion_tracks_live_rate_and_never_delays_keys_or_exit() -> Result<()> {
    use crate::{capture::Capture, routing::Routes};
    let (_server, conn, _client, peer) = quic_pair().await?;
    let screen = Screen {
        width: 1920,
        height: 1080,
    };
    let (tx, mut rx) = mpsc::channel(16);
    let ctrl = StopHandle::new();
    ctrl.keyboard.store(true, Ordering::Release);
    let mut hook = Capture::new(
        conn,
        tx,
        ctrl,
        Arc::default(),
        Routes::single(screen, screen, crate::Edge::Right),
        500,
    );
    assert!(hook.begin((1, 500))?);
    assert_eq!(rx.try_recv()?.kind, ENTER);
    for (rate, micros) in [(0, 2000), (8000, 125), (500, 2000)] {
        hook.control.rate.store(rate, Ordering::Relaxed);
        let due = hook.next;
        hook.source.sample(1, 0).unwrap();
        hook.dirty = true;
        hook.flush(due - Duration::from_nanos(1))?;
        assert!(hook.dirty);
        hook.source.sample(2, 0).unwrap();
        hook.flush(due)?;
        assert!(!hook.dirty);
        assert_eq!(hook.next, due + Duration::from_micros(micros));
        let bytes = timeout(Duration::from_secs(2), peer.read_datagram()).await??;
        assert_eq!(
            Frame::parse(&bytes, screen, true)?.at.motion,
            hook.source.snapshot().motion
        );
    }
    hook.source.sample(1, 0).unwrap();
    hook.dirty = true;
    hook.ordered(KEY_DOWN, 30)?;
    hook.ordered(KEY_UP, 30)?;
    hook.ordered(EXIT, 0)?;
    for kind in [crate::REST, KEY_DOWN, KEY_UP, EXIT] {
        let f = rx.try_recv()?;
        assert_eq!(f.kind, kind);
        assert_eq!(f.at.motion, hook.source.snapshot().motion);
    }
    assert!(!hook.dirty);
    Ok(())
}

#[tokio::test]
async fn relative_motion_accumulates_until_deadline_and_does_not_replay_after_stall() -> Result<()>
{
    use crate::{capture::Capture, routing::Routes};
    let (_server, conn, _client, peer) = quic_pair().await?;
    let screen = Screen {
        width: 1920,
        height: 1080,
    };
    let (tx, _rx) = mpsc::channel(16);
    let ctrl = StopHandle::new();
    ctrl.keyboard.store(true, Ordering::Release);
    ctrl.game.store(true, Ordering::Release);
    let mut hook = Capture::new(
        conn,
        tx,
        ctrl,
        Arc::default(),
        Routes::single(screen, screen, crate::Edge::Right),
        8000,
    );
    assert!(hook.begin((1, 500))?);
    hook.relative.set(true, hook.epoch);
    let due = hook.next;
    hook.relative.sample(-5, 3)?;
    hook.dirty = true;
    hook.flush(due - Duration::from_micros(1))?;
    assert!(hook.dirty);
    hook.relative.sample(1, -7)?;
    let late = due + Duration::from_millis(50);
    hook.flush(late)?;
    assert!(!hook.dirty);
    let bytes = timeout(Duration::from_secs(2), peer.read_datagram()).await??;
    let frame = Frame::parse(&bytes, screen, true)?;
    assert_eq!(frame.kind, REL_MOVE);
    assert_eq!((frame.at.motion.x, frame.at.motion.y), (-4, -4));
    hook.relative.sample(1, 1)?;
    hook.dirty = true;
    hook.flush(late + Duration::from_micros(1))?;
    assert!(hook.dirty);
    hook.ordered(KEY_DOWN, 30)?;
    assert!(!hook.dirty);
    Ok(())
}
