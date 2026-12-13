use crate::{
    Result,
    wire::{self, COUNT, Frame, SIZE},
};
use orvyn_core::{
    InputState,
    pointer::{Boundary, Receiver, Step},
};
use quinn::{Connection, RecvStream, SendStream};
use std::time::{Duration, Instant};
use tokio::time::{MissedTickBehavior, interval};

const PINGS: usize = 100;
const RECORD: usize = SIZE + 1;

fn records(trace: &[Frame]) -> impl Iterator<Item = [u8; RECORD]> + '_ {
    trace.iter().filter_map(|f| {
        let code = if let Some(b) = f.button {
            if b.down { 1 } else { 2 }
        } else if let Some(down) = f.key {
            if down { 3 } else { 4 }
        } else if f.position.motion.seq == COUNT {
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
        if !(1..=COUNT).contains(&s.motion.seq) || trace[s.motion.seq as usize - 1].position != s {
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

async fn send(
    c: &Connection,
    tx: &mut SendStream,
    rx: &mut RecvStream,
    trace: &[Frame],
) -> Result<[u64; 4]> {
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
    let mut clock = interval(Duration::from_millis(4));
    clock.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut reliable = records(trace);
    let mut first = None;
    let mut prev = None;
    let mut max_gap = 0;
    for f in trace {
        clock.tick().await;
        let now = Instant::now();
        first.get_or_insert(now);
        if let Some(last) = prev.replace(now) {
            max_gap = max_gap.max((now - last).as_micros() as u64);
        }
        c.send_datagram(wire::encode(f.position).to_vec().into())?;
        if f.button.is_some() || f.key.is_some() {
            tx.write_all(&reliable.next().unwrap()).await?;
        }
    }
    tokio::time::sleep(Duration::from_millis(25)).await;
    tx.write_all(&reliable.next().unwrap()).await?;
    let mut ack = [0; 17];
    rx.read_exact(&mut ack).await?;
    if ack[0] != 1 {
        return Err("missing end confirmation".into());
    }
    println!(
        "Peer RX datagrams={}/{} max_update_gap_ms={:.3} buttons=8 keys=8 end_error=0",
        u64::from_be_bytes(ack[1..9].try_into()?),
        COUNT,
        u64::from_be_bytes(ack[9..].try_into()?) as f64 / 1000.
    );
    Ok([
        times[49],
        times[98],
        max_gap,
        (prev.unwrap() - first.unwrap()).as_micros() as u64,
    ])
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
    let mut sink = Sink::default();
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
        || sink.buttons != 8
        || sink.transitions != 8
        || !sink.keys.advance(1).unwrap().is_empty()
    {
        return Err("incomplete input path".into());
    }
    println!(
        "RX datagrams={}/{} applied={} max_update_gap_ms={:.3} buttons={} keys={} end_error=0",
        sink.received,
        COUNT,
        sink.applied,
        sink.max_gap as f64 / 1000.,
        sink.buttons,
        sink.transitions
    );
    tx.write_all(&[1]).await?;
    tx.write_all(&sink.received.to_be_bytes()).await?;
    tx.write_all(&sink.max_gap.to_be_bytes()).await?;
    Ok(())
}

pub async fn run(c: &Connection, client: bool) -> Result<()> {
    let (mut tx, mut rx) = if client {
        c.open_bi().await?
    } else {
        c.accept_bi().await?
    };
    let trace = wire::trace();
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
            let stats = send(c, &mut tx, &mut rx, &trace).await?;
            report("TX", stats);
            for n in stats {
                tx.write_all(&n.to_be_bytes()).await?;
            }
        } else {
            receive(c, &mut tx, &mut rx, &trace).await?;
            let mut stats = [0; 4];
            for n in &mut stats {
                let mut word = [0; 8];
                rx.read_exact(&mut word).await?;
                *n = u64::from_be_bytes(word);
            }
            report("Peer TX", stats);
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

fn report(label: &str, [p50, p99, gap, elapsed]: [u64; 4]) {
    println!(
        "{label} stream_echo_rtt_ms p50={:.3} p99={:.3} max_send_gap_ms={:.3} actual_hz={:.1}",
        p50 as f64 / 1000.,
        p99 as f64 / 1000.,
        gap as f64 / 1000.,
        (COUNT - 1) as f64 * 1e6 / elapsed.max(1) as f64
    );
}
