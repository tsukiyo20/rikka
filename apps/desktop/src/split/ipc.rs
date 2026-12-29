//! A private socket pair per UI lifetime. No listening socket, shared path,
//! keyboard frames or synchronous calls from the session actor.
use super::shell::{self, Action, Status};
#[derive(serde::Serialize, serde::Deserialize)]
enum Request {
    Session(Box<Command>),
    Shell(Action),
}
#[derive(serde::Serialize, serde::Deserialize)]
enum Event {
    Snapshot(Box<Snapshot>),
    Shell(Status),
}
use rikka_session::{Client, Command, Snapshot};
use serde::{Serialize, de::DeserializeOwned};
use std::{
    io::{self, Read, Write},
    net::Shutdown,
    os::unix::net::UnixStream,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};
use tokio::sync::{mpsc, oneshot, watch};

const LIMIT: usize = 16 * 1024 * 1024;

fn write_frame(mut out: impl Write, value: &impl Serialize) -> io::Result<()> {
    let body = serde_json::to_vec(value)?;
    if body.len() > LIMIT {
        return Err(io::Error::other("oversize UI frame"));
    }
    out.write_all(&(body.len() as u32).to_be_bytes())?;
    out.write_all(&body)
}

fn read_frame<T: DeserializeOwned>(mut input: impl Read) -> io::Result<T> {
    let mut size = [0; 4];
    input.read_exact(&mut size)?;
    let len = u32::from_be_bytes(size) as usize;
    if !(1..=LIMIT).contains(&len) {
        return Err(io::Error::other("invalid UI frame length"));
    }
    let mut body = vec![0; len];
    input.read_exact(&mut body)?;
    Ok(serde_json::from_slice(&body)?)
}

// Reserve the control path for permission changes, emergency pause and quit.
// Match the actor's own split so a burst of layout or hover updates cannot
// displace a revocation. Both producers are local UI code.
#[derive(Clone)]
struct Queue {
    normal: mpsc::Sender<Command>,
    control: mpsc::UnboundedSender<Command>,
}

struct Pending {
    normal: mpsc::Receiver<Command>,
    control: mpsc::UnboundedReceiver<Command>,
}

impl Queue {
    fn new() -> (Self, Pending) {
        let (tx, normal) = mpsc::channel(64);
        let (urgent, control) = mpsc::unbounded_channel();
        (
            Self {
                normal: tx,
                control: urgent,
            },
            Pending { normal, control },
        )
    }
    fn push(&self, cmd: Command) -> bool {
        if cmd.priority_control() {
            self.control.send(cmd).is_ok()
        } else {
            self.normal.try_send(cmd).is_ok()
        }
    }
}

impl Pending {
    async fn next(&mut self) -> Option<Command> {
        tokio::select! {
            biased;
            Some(c)=self.control.recv()=>Some(c),
            c=self.normal.recv()=>c,
        }
    }
}

// Only the child has a proxy. The parent retains the real Client.
#[derive(Clone)]
pub(crate) struct Proxy {
    tx: Queue,
    actions: mpsc::UnboundedSender<Action>,
    pub(super) status: watch::Receiver<Status>,
    rx: watch::Receiver<Snapshot>,
    stopping: Arc<AtomicBool>,
}

impl Proxy {
    pub(super) fn attach(stream: UnixStream) -> io::Result<Self> {
        let output = stream.try_clone()?;
        output.set_write_timeout(Some(Duration::from_secs(2)))?;
        let first = read_frame(&stream)?;
        let (info, status) = watch::channel(read_frame(&stream)?);
        let (actions, mut requests) = mpsc::unbounded_channel();
        let (updates, rx) = watch::channel(first);
        let (tx, mut commands) = Queue::new();
        let stopping = Arc::new(AtomicBool::new(false));
        let requested = stopping.clone();
        thread::spawn(move || {
            while let Ok(value) = read_frame(&stream) {
                match value {
                    Event::Snapshot(s) => {
                        updates.send_replace(*s);
                    }
                    Event::Shell(s) => {
                        info.send_replace(s);
                    }
                }
            }
            // A dead Core must not leave a detached, apparently working UI.
            if !requested.load(Ordering::Acquire) {
                std::process::exit(1);
            }
        });
        thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .build()
                .unwrap();
            while let Some(cmd) = rt.block_on(async {
                tokio::select! {
                    cmd=commands.next()=>cmd.map(|c|Request::Session(Box::new(c))),
                    a=requests.recv()=>a.map(Request::Shell),
                }
            }) {
                if write_frame(&output, &cmd).is_err() {
                    let _ = output.shutdown(Shutdown::Both);
                    break;
                }
            }
        });
        Ok(Self {
            tx,
            rx,
            stopping,
            actions,
            status,
        })
    }
    pub(crate) fn action(&self, a: Action) {
        let _ = self.actions.send(a);
    }
    pub(crate) fn snapshot(&self) -> Snapshot {
        self.rx.borrow().clone()
    }
    pub(crate) async fn changed(&mut self) -> Option<Snapshot> {
        self.rx.changed().await.ok()?;
        Some(self.rx.borrow_and_update().clone())
    }
    pub(crate) fn send(&self, cmd: Command) {
        if !self.tx.push(cmd) {
            eprintln!("Rikka UI command queue unavailable");
        }
    }
    pub(crate) fn stop(&self) {
        if let Err(err) = self.stop_before_restart() {
            eprintln!("Rikka Core shutdown failed: {err}");
        }
    }

    pub(crate) fn stop_before_restart(&self) -> io::Result<()> {
        let parent = std::env::var(super::PARENT)
            .ok()
            .and_then(|v| v.parse::<i32>().ok())
            .ok_or_else(|| io::Error::other("missing Core PID"))?;
        if !self.stopping.swap(true, Ordering::AcqRel) && !self.tx.push(Command::Shutdown) {
            self.stopping.store(false, Ordering::Release);
            return Err(io::Error::other("cannot queue Core shutdown"));
        }
        // EOF alone does not prove Core has exited. A relaunched process
        // must be able to take the exclusive session lock immediately.
        for _ in 0..400 {
            // SAFETY: getppid takes no arguments and has no preconditions.
            if unsafe { libc::getppid() } != parent {
                return Ok(());
            }
            thread::sleep(Duration::from_millis(10));
        }
        Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "Core is still running",
        ))
    }
}

pub(super) fn serve(stream: UnixStream, mut client: Client) -> io::Result<thread::JoinHandle<()>> {
    let output = stream.try_clone()?;
    let (stop, mut done) = oneshot::channel::<()>();
    let session = client.clone();
    thread::spawn(move || {
        // Never hold a watch borrow across serialization or a socket write.
        // Backpressure coalesces snapshots on this worker only.
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let mut info = shell::STATUS.subscribe();
        let initial = info.borrow_and_update().clone();
        if write_frame(&output, &client.snapshot())
            .and_then(|_| write_frame(&output, &initial))
            .is_err()
        {
            let _ = output.shutdown(Shutdown::Both);
            return;
        }
        let mut stopped = false;
        loop {
            let next = rt.block_on(async {
                tokio::select! {
                    _ = &mut done => None,
                    snapshot = client.changed(), if !stopped => {
                        // Keep the UI usable for diagnostics and Quit after a vault
                        // or session failure. A closed watch is permanently ready.
                        let value=snapshot.unwrap_or_else(||{
                            stopped=true;
                            let mut s=client.snapshot();
                            s.service_stopped=true;
                            s
                        });
                        Some(Event::Snapshot(Box::new(value)))
                    },
                    _=info.changed()=>Some(Event::Shell(info.borrow_and_update().clone())),
                }
            });
            let Some(next) = next else { break };
            if write_frame(&output, &next).is_err() {
                break;
            }
        }
        let _ = output.shutdown(Shutdown::Both);
    });
    let reader = thread::spawn(move || {
        while let Ok(command) = read_frame::<Request>(&stream) {
            let command = match command {
                Request::Shell(a) => {
                    shell::receive(a);
                    continue;
                }
                Request::Session(c) => *c,
            };
            match command {
                Command::Shutdown => super::quit(),
                Command::LocalScreenLocked
                | Command::LocalScreenUnlocked
                | Command::ProbeResults(_)
                | Command::ReportLocalDisplays(_) => continue,
                other => session.send(other),
            }
        }
        let _ = stop.send(());
        let _ = stream.shutdown(Shutdown::Both);
    });
    Ok(reader)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn saturation_preserves_revocation_order_and_shutdown() {
        let (queue, mut rx) = Queue::new();
        for _ in 0..64 {
            assert!(queue.push(Command::Scan));
        }
        assert!(!queue.push(Command::Scan));
        assert!(queue.push(Command::SetKeyboard(true)));
        assert!(queue.push(Command::SetKeyboard(false)));
        assert!(queue.push(Command::Shutdown));
        tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(async {
                assert!(matches!(rx.next().await, Some(Command::SetKeyboard(true))));
                assert!(matches!(rx.next().await, Some(Command::SetKeyboard(false))));
                assert!(matches!(rx.next().await, Some(Command::Shutdown)));
                assert!(matches!(rx.next().await, Some(Command::Scan)));
            });
    }

    #[test]
    fn rejects_invalid_or_truncated_lengths() {
        for len in [0, LIMIT + 1, 32] {
            assert!(read_frame::<Command>(&((len as u32).to_be_bytes())[..]).is_err());
        }
        assert!(read_frame::<Command>(&b"\0\0\0\x04null"[..]).is_err());
    }
    #[test]
    fn mixed_frames_keep_session_and_shell_messages_distinct() {
        let (a, b) = UnixStream::pair().unwrap();
        write_frame(&a, &Request::Shell(Action::Island)).unwrap();
        write_frame(&a, &Request::Session(Box::new(Command::Scan))).unwrap();
        assert!(matches!(
            read_frame::<Request>(&b),
            Ok(Request::Shell(Action::Island))
        ));
        assert!(
            matches!(read_frame::<Request>(&b),Ok(Request::Session(c)) if matches!(*c,Command::Scan))
        );
        let status = Status::default();
        write_frame(&b, &Event::Shell(status.clone())).unwrap();
        assert!(matches!(read_frame::<Event>(&a),Ok(Event::Shell(s)) if s==status));
    }
    #[test]
    fn snapshots_and_commands_round_trip() {
        let (a, b) = UnixStream::pair().unwrap();
        let mut s = Snapshot::default();
        s.grants.insert(("mac".into(), "屏幕".into()), true);
        write_frame(&a, &s).unwrap();
        assert_eq!(read_frame::<Snapshot>(&b).unwrap(), s);
        write_frame(&b, &Command::SetKeyboard(true)).unwrap();
        assert!(matches!(read_frame(&a), Ok(Command::SetKeyboard(true))));
    }
}
