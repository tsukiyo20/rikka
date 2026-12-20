use crate::{
    Result,
    rate::{self, Gaps, Mode},
    wire::{self, Frame, SIZE},
};
use quinn::{Connection, RecvStream, SendStream};
use rikka_core::{
    InputState,
    pointer::{Boundary, Receiver, Step},
};
use std::time::{Duration, Instant};

pub mod sweep;

const PINGS: usize = 100;
const RECORD: usize = SIZE + 1;

fn records(trace: &[Frame]) -> impl Iterator<Item = [u8; RECORD]> + '_ {
    trace.iter().filter_map(|f| {
        let code = if let Some(b) = f.button {
            if b.down { 1 } else { 2 }
        } else if let Some(down) = f.key {
            if down { 3 } else { 4 }
        } else if f.position.motion.seq == trace.len() as u64 {
            5
        } else {
            return None;
        };
        let mut bytes = [0; RECORD];
        bytes[0] = code;
        bytes[1..].copy_from_slice(&wire::encode(f.position));
        Some(bytes)
    })
}

#[derive(Default)]
struct Sink {
    rx: Receiver,
    keys: InputState,
    pos: (i64, i64),
    received: u64,
    gaps: Gaps,
    observations: Option<Vec<(u64, Instant)>>,
    applied: u64,
    previous: Option<Instant>,
    max_gap: u64,
    buttons: u64,
    transitions: u64,
}

impl Sink {
    fn apply(&mut self, step: Option<Step>) {
        if let Some(s) = step {
            self.pos.0 += s.delta.0;
            self.pos.1 += s.delta.1;
            self.applied += 1;
            let now = Instant::now();
            if let Some(log) = &mut self.observations {
                log.push((s.seq, now));
            } else {
                self.gaps.mark(now);
            }
            if let Some(prev) = self.previous.replace(now) {
                self.max_gap = self.max_gap.max((now - prev).as_micros() as u64);
            }
        }
    }
    fn drain(&mut self) {
        let step = self.rx.drain();
        self.apply(step);
    }
    fn datagram(&mut self, bytes: &[u8], trace: &[Frame]) -> Result<()> {
        let s = wire::decode(bytes)?;
        if !(1..=trace.len() as u64).contains(&s.motion.seq)
            || trace[s.motion.seq as usize - 1].position != s
        {
            return Err("unexpected synthetic sample".into());
        }
        self.received += 1;
        self.rx.offer(s);
        self.drain();
        Ok(())
    }
    fn reliable(&mut self, record: &[u8; RECORD], trace: &[Frame]) -> Result<()> {
        let at = wire::decode(&record[1..])?;
        let frame = trace[at.motion.seq as usize - 1];
        if let Some(down) = frame.key {
            if !self.keys.key(0, 4, down) {
                return Err("key order mismatch".into());
            }
            self.transitions += 1;
        } else {
            let action = self
                .rx
                .boundary(Boundary {
                    at,
                    button: frame.button,
                })
                .ok_or("boundary rejected")?;
            self.apply(action.step);
            if self.pos != (at.motion.x, at.motion.y) || action.button != frame.button {
                return Err("button position mismatch".into());
            }
            self.buttons += u64::from(action.button.is_some());
            self.drain();
        }
        Ok(())
    }
}

async fn exchange(
    tx: &mut SendStream,
    rx: &mut RecvStream,
    label: &str,
    local: Option<[u64; 7]>,
) -> Result<()> {
    let stats = if let Some(stats) = local {
        for n in stats {
            tx.write_all(&n.to_be_bytes()).await?;
        }
        stats
    } else {
        let mut stats = [0; 7];
        for n in &mut stats {
            let mut word = [0; 8];
            rx.read_exact(&mut word).await?;
            *n = u64::from_be_bytes(word);
        }
        stats
    };
    rate::print(label, stats);
    Ok(())
}

async fn transmit(
    c: &Connection,
    tx: &mut SendStream,
    trace: &[Frame],
    mode: Mode,
) -> Result<[u64; 7]> {
    #[cfg(windows)]
    let _resolution = if mode == Mode::Tokio8k {
        Some(rate::Resolution::request()?)
    } else {
        None
    };
    let mut gaps = Gaps::new(trace.len());
    let mut clock = if mode == Mode::Tokio8k {
        let mut t = tokio::time::interval(rate::PERIOD);
        t.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        t
    } else {
        crate::timing::clock()
    };
    let mut reliable = records(trace);
    let mut due = Instant::now();
    let stop = due + Duration::from_secs(35);
    for f in trace {
        let bytes = wire::encode(f.position).to_vec().into();
        if mode == Mode::Deadline8k {
            while Instant::now() < due {
                std::hint::spin_loop();
            }
        } else {
            clock.tick().await;
        }
        let now = Instant::now();
        if now > stop {
            return Err("sender exceeded 35 seconds".into());
        }
        gaps.mark(now);
        c.send_datagram(bytes)?;
        due = rate::next_due(due, now);
        if f.button.is_some() || f.key.is_some() {
            tx.write_all(&reliable.next().unwrap()).await?;
        }
    }
    tokio::time::sleep(Duration::from_millis(25)).await;
    tx.write_all(&reliable.next().unwrap()).await?;
    Ok(gaps.summary())
}

async fn send(
    c: &Connection,
    tx: &mut SendStream,
    rx: &mut RecvStream,
    trace: &[Frame],
    mode: Mode,
) -> Result<([u64; 4], [u64; 7])> {
    let mut times = [0u64; PINGS];
    for (i, t) in times.iter_mut().enumerate() {
        let mut reply = [0];
        let start = Instant::now();
        tx.write_all(&[i as u8]).await?;
        rx.read_exact(&mut reply).await?;
        *t = start.elapsed().as_micros() as u64;
        if reply[0] != i as u8 {
            return Err("echo mismatch".into());
        }
    }
    times.sort_unstable();
    let stats = if mode == Mode::Deadline8k {
        tokio::task::block_in_place(|| {
            tokio::runtime::Handle::current().block_on(transmit(c, tx, trace, mode))
        })?
    } else {
        transmit(c, tx, trace, mode).await?
    };
    let mut ack = [0; 17];
    rx.read_exact(&mut ack).await?;
    if ack[0] != 1 {
        return Err("missing end confirmation".into());
    }
    println!(
        "Peer RX datagrams={}/{} max_update_gap_ms={:.3} end_error=0",
        u64::from_be_bytes(ack[1..9].try_into()?),
        trace.len(),
        u64::from_be_bytes(ack[9..].try_into()?) as f64 / 1000.
    );
    if mode != Mode::Normal {
        exchange(tx, rx, "Peer applied", None).await?;
    }
    Ok((
        [times[49], times[98], stats[4] / 1000, stats[1] / 1000],
        stats,
    ))
}

async fn receive(
    c: &Connection,
    tx: &mut SendStream,
    rx: &mut RecvStream,
    trace: &[Frame],
) -> Result<()> {
    for _ in 0..PINGS {
        let mut echo = [0];
        rx.read_exact(&mut echo).await?;
        tx.write_all(&echo).await?;
    }
    let mut sink = Sink {
        gaps: Gaps::new(trace.len()),
        ..Default::default()
    };
    for expected in records(trace) {
        let mut record = [0; RECORD];
        {
            // Retain the same read across datagrams, including fragmented records.
            let read = rx.read_exact(&mut record);
            tokio::pin!(read);
            loop {
                tokio::select! {
                    result=&mut read=>{result?;break;}
                    bytes=c.read_datagram()=>sink.datagram(&bytes?,trace)?,
                }
            }
        }
        if record != expected {
            return Err("ordered trace differs".into());
        }
        sink.reliable(&record, trace)?;
    }
    if sink.received == 0
        || sink.buttons != trace.len() as u64 / 125
        || sink.transitions != trace.len() as u64 / 125
        || !sink.keys.advance(1).unwrap().is_empty()
    {
        return Err("incomplete input path".into());
    }
    println!(
        "RX datagrams={}/{} applied={} max_update_gap_ms={:.3} buttons={} keys={} end_error=0",
        sink.received,
        trace.len(),
        sink.applied,
        sink.max_gap as f64 / 1000.,
        sink.buttons,
        sink.transitions
    );
    tx.write_all(&[1]).await?;
    tx.write_all(&sink.received.to_be_bytes()).await?;
    tx.write_all(&sink.max_gap.to_be_bytes()).await?;
    if trace.len() as u64 != wire::COUNT {
        exchange(tx, rx, "Applied", Some(sink.gaps.summary())).await?;
    }
    Ok(())
}

pub async fn run(c: &Connection, client: bool, mode: Mode) -> Result<()> {
    let (mut tx, mut rx) = if client {
        c.open_bi().await?
    } else {
        c.accept_bi().await?
    };
    if mode != Mode::Normal {
        let marker = [0x8f, mode.tag()];
        tx.write_all(&marker).await?;
        let mut other = [0; 2];
        rx.read_exact(&mut other).await?;
        if marker != other {
            return Err("use the same 8k option on both endpoints".into());
        }
    }
    let trace = wire::trace(mode.count());
    for first in [true, false] {
        println!(
            "{}",
            if first {
                "Client -> Host"
            } else {
                "Host -> Client"
            }
        );
        if first == client {
            let (stats, gaps) = send(c, &mut tx, &mut rx, &trace, mode).await?;
            report("TX", stats, mode.count());
            for n in stats {
                tx.write_all(&n.to_be_bytes()).await?;
            }
            if mode != Mode::Normal {
                exchange(&mut tx, &mut rx, "Enqueued", Some(gaps)).await?;
            }
        } else {
            receive(c, &mut tx, &mut rx, &trace).await?;
            let mut stats = [0; 4];
            for n in &mut stats {
                let mut word = [0; 8];
                rx.read_exact(&mut word).await?;
                *n = u64::from_be_bytes(word);
            }
            report("Peer TX", stats, mode.count());
            if mode != Mode::Normal {
                exchange(&mut tx, &mut rx, "Peer enqueued", None).await?;
            }
        }
    }
    tx.finish()?;
    if rx.read_to_end(0).await?.is_empty() && tx.stopped().await?.is_none() {
        println!("PASS | synthetic input only");
        Ok(())
    } else {
        Err("unexpected stream termination".into())
    }
}

fn report(label: &str, [p50, p99, gap, elapsed]: [u64; 4], count: u64) {
    println!(
        "{label} stream_echo_rtt_ms p50={:.3} p99={:.3} max_send_gap_ms={:.3} actual_hz={:.1}",
        p50 as f64 / 1000.,
        p99 as f64 / 1000.,
        gap as f64 / 1000.,
        (count - 1) as f64 * 1e6 / elapsed.max(1) as f64
    );
}
