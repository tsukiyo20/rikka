//! One sleeping worker while enabled. Shutdown wakes both accept and an in-flight read.
use super::{LOCAL, Reply, Request, endpoint, handle, publish};
use mio::{Events, Interest, Poll, Token, Waker, net::TcpListener};
use std::{
    fs, io,
    net::{Shutdown, TcpStream},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    thread::{self, JoinHandle},
};

const LISTEN: Token = Token(0);
const STOP: Token = Token(1);

#[derive(Default)]
struct State {
    stopping: bool,
    active: Option<TcpStream>,
}

pub struct Server {
    state: Arc<Mutex<State>>,
    wake: Waker,
    worker: Option<JoinHandle<io::Result<()>>>,
    path: PathBuf,
}

fn remove(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

/// Only the desktop instance holding the profile lock may remove stale credentials.
pub fn clear_stale_endpoint(id: &str) -> io::Result<()> {
    remove(&endpoint(id)?)
}

impl Server {
    /// The caller must hold exclusive ownership of the profile until the server is dropped.
    pub fn start(id: &str, run: impl Fn(Request) -> Reply + Send + 'static) -> io::Result<Self> {
        let path = endpoint(id)?;
        let mut poll = Poll::new()?;
        let wake = Waker::new(poll.registry(), STOP)?;
        let mut listener = TcpListener::bind((LOCAL, 0).into())?;
        poll.registry()
            .register(&mut listener, LISTEN, Interest::READABLE)?;
        let state = Arc::new(Mutex::new(State::default()));
        let shared = Arc::clone(&state);
        let key = publish(&path, listener.local_addr()?.port())?;
        let worker = thread::Builder::new()
            .name("rikka-cli".into())
            .spawn(move || {
                let mut events = Events::with_capacity(4);
                loop {
                    match poll.poll(&mut events, None) {
                        Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                        result => result?,
                    }
                    if events.iter().any(|e| e.token() == STOP) {
                        return Ok(());
                    }
                    loop {
                        let stream: TcpStream = match listener.accept() {
                            Ok((stream, _)) => stream.into(),
                            Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                            Err(e)
                                if matches!(
                                    e.kind(),
                                    io::ErrorKind::Interrupted
                                        | io::ErrorKind::ConnectionAborted
                                        | io::ErrorKind::ConnectionReset
                                ) =>
                            {
                                continue;
                            }
                            Err(e) => return Err(e),
                        };
                        stream.set_nonblocking(false)?;
                        {
                            let mut guard = shared.lock().unwrap();
                            if guard.stopping {
                                return Ok(());
                            }
                            guard.active = Some(stream.try_clone()?);
                        }
                        let _ = handle(stream, &key, &|request| {
                            if shared.lock().unwrap().stopping {
                                return Err("Automation disabled".into());
                            }
                            run(request)
                        });
                        let mut guard = shared.lock().unwrap();
                        guard.active = None;
                        if guard.stopping {
                            return Ok(());
                        }
                    }
                }
            })
            .inspect_err(|_| {
                let _ = remove(&path);
            })?;
        Ok(Self {
            state,
            wake,
            worker: Some(worker),
            path,
        })
    }

    fn shutdown(&mut self) -> io::Result<()> {
        let Some(worker) = self.worker.take() else {
            return Ok(());
        };
        {
            let mut guard = self.state.lock().unwrap();
            guard.stopping = true;
            if let Some(stream) = guard.active.take() {
                let _ = stream.shutdown(Shutdown::Both);
            }
        }
        let _ = self.wake.wake();
        let result = worker
            .join()
            .unwrap_or_else(|_| Err(io::Error::other("CLI worker panicked")));
        remove(&self.path)?;
        result
    }

    pub fn stop(mut self) -> io::Result<()> {
        self.shutdown()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::time::{Duration, Instant};

    #[test]
    fn repeated_stops_release_listener_worker_and_credentials() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let id = dir.path().to_str().unwrap();
        let path = endpoint(id)?;
        fs::write(&path, b"stale")?;
        clear_stale_endpoint(id)?;
        clear_stale_endpoint(id)?;
        let mut previous = None;
        for _ in 0..10 {
            let marker = Arc::new(());
            let captured = Arc::clone(&marker);
            let server = Server::start(id, move |_| {
                let _keep = &captured;
                Ok(serde_json::json!(true))
            })?;
            let bytes = fs::read(&path)?;
            let port = u16::from_be_bytes([bytes[0], bytes[1]]);
            let secret = bytes[2..].to_vec();
            assert_ne!(previous.as_ref(), Some(&secret));
            previous = Some(secret);
            assert_eq!(
                super::super::request(id, &Request::Status),
                Ok(serde_json::json!(true))
            );
            server.stop()?;
            assert_eq!(Arc::strong_count(&marker), 1);
            assert!(!path.exists());
            assert!(TcpStream::connect((LOCAL, port)).is_err());
        }
        Ok(())
    }

    #[test]
    fn disabling_interrupts_an_incomplete_handshake() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let id = dir.path().to_str().unwrap();
        let server = Server::start(id, |_| panic!("no authenticated request"))?;
        let bytes = fs::read(endpoint(id)?)?;
        let port = u16::from_be_bytes([bytes[0], bytes[1]]);
        let mut stream = TcpStream::connect((LOCAL, port))?;
        stream.set_read_timeout(Some(Duration::from_secs(3)))?;
        stream.write_all(&[0; 32])?;
        // Read the server's full challenge but never answer it.
        stream.read_exact(&mut [0; 68])?;
        let start = Instant::now();
        drop(server);
        assert!(start.elapsed() < Duration::from_secs(1));
        match stream.read(&mut [0]) {
            Ok(0) => (),
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::ConnectionReset | io::ErrorKind::ConnectionAborted
                ) => {}
            result => panic!("connection not closed: {result:?}"),
        }
        assert!(!endpoint(id)?.exists());
        Ok(())
    }
}
