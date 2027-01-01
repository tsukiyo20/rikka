//! Clipboard framing, grant handshake and concurrent revision arbitration.
use super::{Board, LIMIT, RemoteClipData, Result, summarize};
use quinn::{Connection, RecvStream, SendStream};
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::{
    sync::{Notify, mpsc},
    time::timeout,
};

const OFFER: u8 = 1;
const REQUEST: u8 = 2;
const DATA: u8 = 3;

struct Message {
    kind: u8,
    id: u64,
    data: Vec<u8>,
}
async fn send(tx: &mut SendStream, kind: u8, id: u64, data: &[u8]) -> Result<()> {
    let mut header = [0; 13];
    header[0] = kind;
    header[1..9].copy_from_slice(&id.to_be_bytes());
    header[9..].copy_from_slice(&(data.len() as u32).to_be_bytes());
    tx.write_all(&header).await?;
    for (i, chunk) in data.chunks(65536).enumerate() {
        if i > 0 {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        tx.write_all(chunk).await?;
    }
    Ok(())
}
fn parse(header: [u8; 13]) -> Result<(u8, u64, usize)> {
    let kind = header[0];
    let id = u64::from_be_bytes(header[1..9].try_into()?);
    let size = u32::from_be_bytes(header[9..].try_into()?) as usize;
    if id == 0 || !matches!((kind, size), (OFFER | REQUEST, 0) | (DATA, 1..=LIMIT)) {
        return Err("bad clipboard header".into());
    }
    Ok((kind, id, size))
}
async fn read(mut rx: RecvStream, out: mpsc::Sender<Message>) -> Result<()> {
    loop {
        let mut header = [0; 13];
        rx.read_exact(&mut header).await?;
        let (kind, id, len) = parse(header)?;
        let mut data = vec![0; len];
        if len > 0 {
            timeout(Duration::from_secs(30), rx.read_exact(&mut data)).await??;
        }
        out.send(Message { kind, id, data })
            .await
            .map_err(|_| "clipboard closed")?;
    }
}
#[allow(clippy::too_many_arguments)]
pub(super) async fn run(
    c: &Connection,
    open: bool,
    local: u64,
    peer: u64,
    status: &AtomicBool,
    live: &Arc<AtomicBool>,
    board: &Board,
    auto_apply: &AtomicBool,
    remote_slot: &Mutex<Option<RemoteClipData>>,
    changed: &Notify,
) -> Result<()> {
    let (mut tx, mut rx) = if open {
        c.open_bi().await?
    } else {
        c.accept_bi().await?
    };
    tx.set_priority(-10)?;
    let hello = |a: u64, b: u64| [&b"RCB1"[..], &a.to_be_bytes(), &b.to_be_bytes()].concat();
    tx.write_all(&hello(local, peer)).await?;
    let mut response = [0; 20];
    timeout(Duration::from_secs(5), rx.read_exact(&mut response)).await??;
    if response.as_slice() != hello(peer, local) {
        return Err("stale clipboard grant".into());
    }
    let mut seen = board.current().await?;
    status.store(true, Ordering::Release);
    let (out, mut inbox) = mpsc::channel(1);
    // macOS NSPasteboard::changeCount queries pboard over Mach IPC; poll calmly
    // in production to minimize background wakeups while staying faster than a
    // human copy -> switch screen -> paste cycle.
    #[cfg(test)]
    const POLL_INTERVAL: Duration = Duration::from_millis(80);
    #[cfg(all(not(test), target_os = "macos"))]
    const POLL_INTERVAL: Duration = Duration::from_millis(150);
    #[cfg(all(not(test), not(target_os = "macos")))]
    const POLL_INTERVAL: Duration = Duration::from_millis(100);
    let mut timer = tokio::time::interval(POLL_INTERVAL);
    timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut serial = 0;
    let mut offered = None;
    let mut pending = None;
    let manage = async {
        loop {
            tokio::select! {
                _=timer.tick()=>{
                    let now=board.current().await?;
                    if now==seen {continue}
                    // Check offerability before advancing `seen` so a transient OS clipboard
                    // lock (e.g. Windows OpenClipboard contention) retries on the next tick.
                    let Ok(offerable) = board.can_offer(now).await else {
                        continue;
                    };
                    seen=now;
                    pending=None;
                    offered=None;
                    if offerable {
                        if serial==u64::MAX{return Err("clipboard serial exhausted".into())}
                        serial+=1;
                        offered=Some((serial,now));
                        send(&mut tx,OFFER,serial,&[]).await?;
                    }
                }
                msg=inbox.recv()=>{
                    let Message{kind,id,data}=msg.ok_or("clipboard closed")?;
                    match kind {
                        OFFER=>{
                            // Resolve concurrent offers by device order without a wall clock.
                            let newer=id>serial || (id==serial&&!open);
                            serial=serial.max(id);
                            let should_request = if auto_apply.load(Ordering::Acquire) {
                                newer && board.current().await?==seen
                            } else {
                                true
                            };
                            if should_request {
                                pending=Some((id,seen));
                                send(&mut tx,REQUEST,id,&[]).await?;
                            }
                        }
                        REQUEST=>{
                            if let Some((_,rev))=offered.filter(|(n,_)|*n==id){
                                offered=None;
                                match board.export(rev,live.clone()).await {
                                    Ok(bytes) => send(&mut tx,DATA,id,&bytes).await?,
                                    Err(err) => {
                                        tracing::warn!(error = %err, "clipboard export failed");
                                    }
                                }
                            }
                        }
                        DATA=>{
                            if let Some((_,rev))=pending.filter(|(n,_)|*n==id){
                                pending=None;
                                match summarize(&data) {
                                    Ok(preview) => {
                                        if let Ok(mut guard) = remote_slot.lock() {
                                            *guard = Some(RemoteClipData {
                                                payload: data.clone(),
                                                preview,
                                            });
                                        }
                                        changed.notify_one();
                                    }
                                    Err(err) => {
                                        tracing::warn!(error = %err, "ignored invalid remote clipboard payload");
                                        continue;
                                    }
                                }
                                if auto_apply.load(Ordering::Acquire) {
                                    match board.import(rev,data,live.clone()).await {
                                        Ok(next_seen) => {
                                            seen = next_seen;
                                            offered = None;
                                        }
                                        Err(err) => {
                                            tracing::warn!(error = %err, "clipboard import failed; keeping stream open");
                                        }
                                    }
                                }
                            }
                        }
                        _=>return Err::<(),crate::Error>("unknown clipboard message".into()),
                    }
                }
            }
        }
    };
    tokio::try_join!(read(rx, out), manage)?;
    Ok(())
}

#[test]
fn rejects_oversized_message_before_allocation() {
    let mut frame = [0xff; 13];
    frame[0] = DATA;
    assert!(parse(frame).is_err());
}
