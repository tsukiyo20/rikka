use super::*;

#[tokio::test]
#[ignore = "manual QUIC benchmark with mock OS sinks"]
async fn measure_focus_roundtrip() -> Result<()> {
    let (_server, a, _client, b) = quic_pair().await?;
    let mut tx = a.open_uni().await?;
    let frame = |epoch, kind| {
        Frame {
            kind,
            at: Source::new(epoch).sample(2, 8).unwrap(),
            value: 0,
        }
        .bytes()
    };
    tx.write_all(&frame(1, ENTER)).await?;
    let rx = b.accept_uni().await?;
    let stop = StopHandle::new();
    let receiving = Arc::new(AtomicBool::new(false));
    let task = tokio::spawn(mock_inject(
        b,
        rx,
        Screen {
            width: 100,
            height: 100,
        },
        receiving.clone(),
        stop.clone(),
        Default::default(),
    ));
    let wait = |active| {
        let receiving = receiving.clone();
        async move {
            timeout(Duration::from_secs(2), async {
                while receiving.load(Ordering::Acquire) != active {
                    tokio::task::yield_now().await;
                }
            })
            .await
        }
    };
    wait(true).await?;
    tokio::time::sleep(Duration::from_secs(3)).await;
    let checks = stop.idle_checks.load(Ordering::Relaxed);
    let mut times = Vec::new();
    for epoch in 2..=1001 {
        let begin = std::time::Instant::now();
        tx.write_all(&frame(epoch - 1, EXIT)).await?;
        wait(false).await?;
        tx.write_all(&frame(epoch, ENTER)).await?;
        wait(true).await?;
        times.push(begin.elapsed().as_micros());
    }
    times.sort_unstable();
    eprintln!(
        "idle_checks_3s={checks} QUIC exit+enter us median={} p95={} p99={}",
        times[499], times[949], times[989]
    );
    tx.finish()?;
    timeout(Duration::from_secs(2), task).await???;
    Ok(())
}

/// Timestamp the actual receive callback. No OS input is injected. Pace
/// motion with an absolute timeline and wait for each sample so that a
/// lost datagram fails the benchmark instead of skewing percentiles.
#[tokio::test]
#[ignore = "manual loopback pointer and keyboard latency benchmark"]
async fn measure_paced_input() -> Result<()> {
    use std::time::Instant;
    #[derive(Clone)]
    struct Sink(mpsc::UnboundedSender<(u8, Instant)>);
    impl crate::inject::MouseSink for Sink {
        fn inject(&mut self, f: Frame) -> Result<()> {
            self.0.send((f.kind, Instant::now()))?;
            Ok(())
        }
        fn release_buttons(&mut self) {}
    }
    impl crate::inject::KeySink for Sink {
        fn apply(&mut self, f: Frame) -> Result<()> {
            self.0.send((f.kind, Instant::now()))?;
            Ok(())
        }
        fn release(&mut self) -> Result<()> {
            Ok(())
        }
    }
    let (_server, a, _client, b) = quic_pair().await?;
    let mut tx = a.open_uni().await?;
    let mut src = Source::new(1);
    let enter = Frame {
        kind: ENTER,
        at: src.sample(2, 8).unwrap(),
        value: 0,
    };
    tx.write_all(&enter.bytes()).await?;
    let rx = b.accept_uni().await?;
    let stop = StopHandle::new();
    stop.keyboard.store(true, Ordering::Release);
    let (log, mut events) = mpsc::unbounded_channel();
    let task = tokio::spawn(async move {
        crate::inject::run(
            &b,
            rx,
            Screen {
                width: 100,
                height: 100,
            },
            Default::default(),
            stop,
            Sink(log.clone()),
            Sink(log),
        )
        .await
    });
    let limit = Duration::from_secs(2);
    assert_eq!(timeout(limit, events.recv()).await?.unwrap().0, ENTER);
    let mut motion = Vec::new();
    let mut keys = Vec::new();
    let start = Instant::now();
    for i in 0..1000 {
        tokio::time::sleep_until((start + Duration::from_millis(2 * i)).into()).await;
        let packet = Frame {
            kind: MOVE,
            at: src.sample(if i % 2 == 0 { 1 } else { -1 }, 0).unwrap(),
            value: 0,
        }
        .bytes()
        .to_vec();
        let sent = Instant::now();
        a.send_datagram(packet.into())?;
        let (kind, time) = timeout(limit, events.recv()).await?.unwrap();
        assert_eq!(kind, MOVE);
        motion.push(time.duration_since(sent).as_micros());
        if i % 10 == 0 {
            for kind in [KEY_DOWN, KEY_UP] {
                let frame = Frame {
                    kind,
                    at: src
                        .button(Button {
                            usage: 1,
                            down: kind == KEY_DOWN,
                        })
                        .unwrap()
                        .at,
                    value: 1,
                };
                let sent = Instant::now();
                tx.write_all(&frame.bytes()).await?;
                let (actual, time) = timeout(limit, events.recv()).await?.unwrap();
                assert_eq!(actual, kind);
                keys.push(time.duration_since(sent).as_micros());
            }
        }
    }
    for (name, mut values) in [("motion", motion), ("keys", keys)] {
        values.sort_unstable();
        let n = values.len();
        eprintln!(
            "{name} n={n} us median={} p95={} p99={}",
            values[n / 2 - 1],
            values[n * 95 / 100 - 1],
            values[n * 99 / 100 - 1]
        );
    }
    tx.finish()?;
    timeout(limit, task).await???;
    Ok(())
}
