//! Each direction gets one stream for controls and a unique tag for late datagrams.
//! Stage results are exchanged on the stream before either endpoint advances.
use super::{Frame, RECORD, Result, Sink, records, wire};
use orvyn_core::pointer::{Button, Source};
use quinn::{Connection, RecvStream, SendStream};
use serde::{Deserialize, Serialize};
use std::{
    io::Write,
    path::PathBuf,
    time::{Duration, Instant},
};
mod metrics;
mod report;
use metrics::{Distribution, Meter, distribution};
pub use report::export;

#[derive(Clone)]
pub struct Plan {
    pub quick: bool,
    pub dir: PathBuf,
}
const PACKET_SIZE: usize = 1 + 8 + wire::SIZE;
const STAGE_LIMIT: Duration = Duration::from_secs(32);
const RATES: [usize; 8] = [125, 250, 333, 500, 1000, 2000, 4000, 8000];
#[derive(Debug, Serialize, Deserialize)]
struct Sender {
    enqueue: Distribution,
    cpu: Option<f64>,
    udp_bytes_per_sec: f64,
}
#[derive(Debug, Serialize, Deserialize)]
struct Receiver {
    arrival: Distribution,
    applied: Distribution,
    cpu: Option<f64>,
    age99: f64,
    buttons: u64,
    keys: u64,
}
#[derive(Debug, Serialize, Deserialize)]
struct Row {
    #[serde(default)]
    loopback: Option<bool>,
    round: usize,
    hz: usize,
    client_tx: bool,
    seconds: usize,
    sender: Sender,
    receiver: Receiver,
}

fn trace(hz: usize, seconds: usize) -> Vec<Frame> {
    let mut source = Source::default();
    let mut previous = (0, 0);
    (1..=hz * seconds)
        .map(|i| {
            let phase = i % hz;
            let t = (phase * 32000 / hz) as i32;
            let point = (16000 - (t - 16000).abs(), 8000 - (t % 16000 - 8000).abs());
            let position = source
                .sample(point.0 - previous.0, point.1 - previous.1)
                .unwrap();
            previous = point;
            let button = (phase == hz / 4 || phase == hz * 3 / 4).then_some(Button {
                usage: 1,
                down: phase == hz / 4,
            });
            if let Some(b) = button {
                source.button(b).unwrap();
            }
            let key = (phase == hz / 8 || phase == hz * 7 / 8).then_some(phase == hz / 8);
            Frame {
                position,
                button,
                key,
            }
        })
        .collect()
}

async fn transmit(
    c: &Connection,
    tx: &mut SendStream,
    frames: &[Frame],
    hz: usize,
    id: u8,
) -> Result<Sender> {
    let mut stamps = Vec::with_capacity(frames.len());
    let mut control = records(frames);
    let mut packet = [0u8; PACKET_SIZE];
    packet[0] = id;
    let mut edge = [0u8; RECORD + 8];
    let bytes = c.stats().udp_tx.bytes;
    let period = Duration::from_secs_f64(1. / hz as f64);
    let meter = Meter::start();
    let start = Instant::now();
    let mut due = start;
    for f in frames {
        packet[9..].copy_from_slice(&wire::encode(f.position));
        while Instant::now() < due {
            std::hint::spin_loop();
        }
        let now = Instant::now();
        if now - start > STAGE_LIMIT {
            return Err("sender exceeded time budget".into());
        }
        stamps.push(now);
        packet[1..9].copy_from_slice(&((now - start).as_nanos() as u64).to_be_bytes());
        c.send_datagram(packet.to_vec().into())?;
        due += period;
        if due <= now {
            due = now + period;
        }
        if f.button.is_some() || f.key.is_some() {
            edge[..8].copy_from_slice(&packet[1..9]);
            edge[8..].copy_from_slice(&control.next().unwrap());
            tx.write_all(&edge).await?;
        }
    }
    let cpu = meter.finish();
    let elapsed = start.elapsed().as_secs_f64();
    tokio::time::sleep(Duration::from_millis(50)).await;
    edge[..8].copy_from_slice(&packet[1..9]);
    edge[8..].copy_from_slice(&control.next().unwrap());
    tx.write_all(&edge).await?;
    Ok(Sender {
        enqueue: distribution(&stamps, hz),
        cpu,
        udp_bytes_per_sec: (c.stats().udp_tx.bytes - bytes) as f64 / elapsed,
    })
}

fn timestamp(bytes: &[u8]) -> Result<u64> {
    let nanos = u64::from_be_bytes(bytes.try_into()?);
    if Duration::from_nanos(nanos) > STAGE_LIMIT {
        return Err("sample outside the stage time limit".into());
    }
    Ok(nanos)
}

async fn receive(
    c: &Connection,
    rx: &mut RecvStream,
    frames: &[Frame],
    hz: usize,
    id: u8,
) -> Result<Receiver> {
    let n = frames.len();
    let mut sink = Sink {
        observations: Some(Vec::with_capacity(n)),
        ..Default::default()
    };
    let mut sent = vec![0; n + 1];
    let mut seen = vec![false; n + 1];
    let mut arrivals = Vec::with_capacity(n);
    let meter = Meter::start();
    for expected in records(frames) {
        let mut edge = [0; RECORD + 8];
        {
            let read = rx.read_exact(&mut edge);
            tokio::pin!(read);
            loop {
                // The same pinned read survives interleaved datagrams, even if
                // the reliable record is split across multiple QUIC packets.
                tokio::select! {
                    result = &mut read => {
                        result?;
                        break;
                    }
                    bytes = c.read_datagram() => {
                        let bytes = bytes?;
                        let now = Instant::now();
                        if bytes.len() != PACKET_SIZE {
                            return Err("bad sweep packet length".into());
                        }
                        if bytes[0] != id { continue; }
                        let seq = wire::decode(&bytes[9..])?.motion.seq as usize;
                        if !(1..=n).contains(&seq) {
                            return Err("bad sweep sequence".into());
                        }
                        if seen[seq] { continue; }
                        seen[seq] = true;
                        arrivals.push(now);
                        sent[seq] = timestamp(&bytes[1..9])?;
                        sink.datagram(&bytes[9..], frames)?;
                    }
                }
            }
        }
        if edge[8..] != expected {
            return Err("unexpected control record".into());
        }
        let seq = wire::decode(&expected[1..])?.motion.seq as usize;
        sent[seq] = timestamp(&edge[..8])?;
        sink.reliable(&expected, frames)?;
    }
    let cpu = meter.finish();
    let expected_edges = (n / hz * 2) as u64;
    if sink.buttons != expected_edges
        || sink.transitions != expected_edges
        || !sink.keys.advance(1).unwrap().is_empty()
        || sink.pos != (0, 0)
    {
        return Err("input state check failed".into());
    }
    let log = sink.observations.unwrap();
    Ok(Receiver {
        cpu,
        buttons: sink.buttons,
        keys: sink.transitions,
        arrival: distribution(&arrivals, hz),
        applied: distribution(&log.iter().map(|e| e.1).collect::<Vec<_>>(), hz),
        age99: metrics::age(&log, &sent),
    })
}

async fn exchange<T: Serialize, U: serde::de::DeserializeOwned>(
    tx: &mut SendStream,
    rx: &mut RecvStream,
    local: &T,
) -> Result<U> {
    let bytes = serde_json::to_vec(local)?;
    tx.write_all(&(bytes.len() as u32).to_be_bytes()).await?;
    tx.write_all(&bytes).await?;
    let mut len = [0; 4];
    rx.read_exact(&mut len).await?;
    let len = u32::from_be_bytes(len) as usize;
    if len > 8192 {
        return Err("summary too large".into());
    }
    let mut body = vec![0; len];
    rx.read_exact(&mut body).await?;
    Ok(serde_json::from_slice(&body)?)
}

async fn trial(
    c: &Connection,
    client: bool,
    round: usize,
    hz: usize,
    seconds: usize,
    client_tx: bool,
    id: u8,
) -> Result<Row> {
    let (mut tx, mut rx) = if client {
        c.open_bi().await?
    } else {
        c.accept_bi().await?
    };
    let frames = trace(hz, seconds);
    let header = [
        0x53,
        1,
        id,
        seconds as u8,
        client_tx as u8,
        (hz >> 8) as u8,
        hz as u8,
    ];
    tx.write_all(&header).await?;
    let mut peer = [0; 7];
    rx.read_exact(&mut peer).await?;
    if peer != header {
        return Err("mismatched sweep configurations".into());
    }
    let (sender, receiver) = if client == client_tx {
        let s = tokio::task::block_in_place(|| {
            tokio::runtime::Handle::current().block_on(transmit(c, &mut tx, &frames, hz, id))
        })?;
        let r = exchange(&mut tx, &mut rx, &s).await?;
        (s, r)
    } else {
        let r = receive(c, &mut rx, &frames, hz, id).await?;
        let s = exchange(&mut tx, &mut rx, &r).await?;
        (s, r)
    };
    tx.finish()?;
    rx.read_to_end(0).await?;
    if tx.stopped().await?.is_some() {
        return Err("trial aborted".into());
    }
    if sender.enqueue.count != frames.len()
        || receiver.buttons != (seconds * 2) as u64
        || receiver.keys != (seconds * 2) as u64
        || receiver.arrival.count > frames.len()
        || receiver.applied.count > frames.len()
    {
        return Err("invalid trial counts".into());
    }
    Ok(Row {
        loopback: Some(c.remote_address().ip().is_loopback()),
        round,
        hz,
        seconds,
        client_tx,
        sender,
        receiver,
    })
}

fn schedule(rounds: usize) -> Vec<(usize, usize, bool)> {
    let mut stages = Vec::with_capacity(rounds * RATES.len() * 2);
    for round in 1..=rounds {
        let mut rates = RATES;
        match round {
            2 => rates.reverse(),
            3 => rates.rotate_left(4),
            _ => {}
        }
        for hz in rates {
            for client_tx in [round != 2, round == 2] {
                stages.push((round, hz, client_tx));
            }
        }
    }
    stages
}

pub async fn run(c: &Connection, client: bool, plan: Plan) -> Result<()> {
    let (seconds, rounds) = if plan.quick { (1, 1) } else { (15, 3) };
    let role = if client { "client" } else { "host" };
    std::fs::create_dir_all(&plan.dir)?;
    let path = plan.dir.join(format!("sweep-{role}.jsonl"));
    let mut out = std::fs::File::create_new(&path).map_err(|error| {
        std::io::Error::new(
            error.kind(),
            format!(
                "{}: {error}. Use a fresh directory for each sweep.",
                path.display()
            ),
        )
    })?;
    let stages = schedule(rounds);
    let total = stages.len();
    println!(
        "Synthetic sweep: {} stages, {} s each. Sending can occupy one CPU core. {}",
        total,
        seconds,
        path.display()
    );
    for (index, (round, hz, client_tx)) in stages.into_iter().enumerate() {
        let id = (index + 1) as u8;
        println!(
            "[{id}/{}] round={round} target={hz} Hz {}",
            total,
            if client_tx {
                "client -> host"
            } else {
                "host -> client"
            }
        );
        let row = tokio::time::timeout(
            Duration::from_secs(50),
            trial(c, client, round, hz, seconds, client_tx, id),
        )
        .await??;
        println!(
            "  received={} applied={} gap_p99_ms={:.3} age_p99_ms={:.3}",
            row.receiver.arrival.count,
            row.receiver.applied.count,
            row.receiver.applied.p99,
            row.receiver.age99
        );
        serde_json::to_writer(&mut out, &row)?;
        writeln!(out)?;
        out.flush()?;
    }
    drop(out);
    export(&path)?;
    println!("PASS | {total} stages verified, synthetic input only");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn full_schedule_balances_both_directions() {
        let stages = schedule(3);
        assert_eq!(stages.len(), 48);
        assert_eq!(schedule(1).len(), 16);
        let unique: std::collections::HashSet<_> = stages.iter().collect();
        assert_eq!(unique.len(), stages.len());
        assert_eq!(stages[0], (1, 125, true));
        assert_eq!(stages[16], (2, 8000, false));
        assert_eq!(stages[32], (3, 1000, true));
        assert_eq!(
            stages.iter().map(|(_, hz, _)| hz * 15).sum::<usize>(),
            1_458_720
        );
    }
    #[test]
    fn all_rates_have_the_same_controls_and_endpoint() {
        for hz in RATES {
            let frames = trace(hz, 15);
            let mut sink = Sink::default();
            for record in records(&frames) {
                sink.reliable(&record, &frames).unwrap();
            }
            assert_eq!(frames.len(), 15 * hz);
            assert_eq!(sink.pos, (0, 0));
            assert_eq!((sink.buttons, sink.transitions), (30, 30));
            assert!(sink.keys.advance(1).unwrap().is_empty());
        }
    }
}
