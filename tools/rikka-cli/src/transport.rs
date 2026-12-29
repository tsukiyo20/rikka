//! A fresh endpoint per desktop launch. Only loopback is used. The per-user
//! credential never travels over the socket. Authenticate before dispatch.
use super::{Reply, Request};
use ring::{
    hmac,
    rand::{SecureRandom, SystemRandom},
};
use std::{
    fs,
    io::{self, Read, Write},
    net::{Ipv4Addr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

const LOCAL: Ipv4Addr = Ipv4Addr::LOCALHOST;
const LIMIT: Duration = Duration::from_secs(2);
const MAX_REQUEST: usize = 4096;
const MAX_RESPONSE: usize = 1024 * 1024;

fn endpoint(id: &str) -> io::Result<PathBuf> {
    Ok(dirs::data_local_dir()
        .ok_or_else(|| io::Error::other("no local data directory"))?
        .join(id)
        .join("control-v1"))
}

fn random() -> io::Result<[u8; 32]> {
    let mut bytes = [0; 32];
    SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| io::Error::other("random source unavailable"))?;
    Ok(bytes)
}

fn publish(path: &Path, port: u16) -> io::Result<hmac::Key> {
    let parent = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    fs::create_dir_all(parent)?;
    let secret = random()?;
    // Private (0600 on Unix, inherited local profile ACL on Windows).
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    file.write_all(&port.to_be_bytes())?;
    file.write_all(&secret)?;
    file.persist(path)?;
    Ok(hmac::Key::new(hmac::HMAC_SHA256, &secret))
}

struct Connection {
    stream: TcpStream,
    deadline: Instant,
}
impl Connection {
    fn new(stream: TcpStream) -> io::Result<Self> {
        stream.set_nodelay(true)?;
        stream.set_write_timeout(Some(LIMIT))?;
        Ok(Self {
            stream,
            deadline: Instant::now() + LIMIT,
        })
    }
    fn read(&mut self, mut buf: &mut [u8]) -> io::Result<()> {
        while !buf.is_empty() {
            let left = self
                .deadline
                .checked_duration_since(Instant::now())
                .ok_or(io::ErrorKind::TimedOut)?;
            self.stream.set_read_timeout(Some(left))?;
            let n = self.stream.read(buf)?;
            if n == 0 {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            buf = &mut buf[n..];
        }
        Ok(())
    }
    fn send(&mut self, key: &hmac::Key, context: &[u8], data: &[u8], max: usize) -> io::Result<()> {
        if data.len() > max {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let tag = hmac::sign(key, &[context, data].concat());
        self.stream
            .write_all(&[&(data.len() as u32).to_be_bytes()[..], tag.as_ref(), data].concat())
    }
    fn receive(&mut self, key: &hmac::Key, context: &[u8], max: usize) -> io::Result<Vec<u8>> {
        let mut size = [0; 4];
        self.read(&mut size)?;
        let len = u32::from_be_bytes(size) as usize;
        if len > max {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let mut tag = [0; 32];
        self.read(&mut tag)?;
        let mut data = vec![0; len];
        self.read(&mut data)?;
        hmac::verify(key, &[context, &data].concat(), &tag)
            .map_err(|_| io::ErrorKind::PermissionDenied)?;
        Ok(data)
    }
}

fn handle(stream: TcpStream, key: &hmac::Key, run: &impl Fn(Request) -> Reply) -> io::Result<()> {
    let mut conn = Connection::new(stream)?;
    let mut nonce = [0; 32];
    conn.read(&mut nonce)?;
    let challenge = random()?;
    conn.send(key, &[b"hello".as_slice(), &nonce].concat(), &challenge, 32)?;
    let data = conn.receive(
        key,
        &[b"request".as_slice(), &challenge].concat(),
        MAX_REQUEST,
    )?;
    let request: Request = serde_json::from_slice(&data)?;
    let reply = run(request);
    conn.send(
        key,
        &[b"reply".as_slice(), &nonce].concat(),
        &serde_json::to_vec(&reply)?,
        MAX_RESPONSE,
    )
}

/// Run on a dedicated blocking thread, only after the desktop holds its instance lock.
pub fn serve(id: &str, run: impl Fn(Request) -> Reply) -> io::Result<()> {
    let listener = TcpListener::bind((LOCAL, 0))?;
    let key = publish(&endpoint(id)?, listener.local_addr()?.port())?;
    for stream in listener.incoming() {
        let _ = handle(stream?, &key, &run);
    }
    Ok(())
}

fn exchange(path: &Path, request: &Request) -> io::Result<Reply> {
    let mut bytes = [0; 34];
    fs::File::open(path)?.read_exact(&mut bytes)?;
    let port = u16::from_be_bytes([bytes[0], bytes[1]]);
    let key = hmac::Key::new(hmac::HMAC_SHA256, &bytes[2..]);
    let mut conn = Connection::new(TcpStream::connect_timeout(&(LOCAL, port).into(), LIMIT)?)?;
    // Never disclose the workspace name to a recycled port.
    let nonce = random()?;
    conn.stream.write_all(&nonce)?;
    let challenge = conn.receive(&key, &[b"hello".as_slice(), &nonce].concat(), 32)?;
    conn.send(
        &key,
        &[b"request".as_slice(), &challenge].concat(),
        &serde_json::to_vec(request)?,
        MAX_REQUEST,
    )?;
    let reply = conn.receive(&key, &[b"reply".as_slice(), &nonce].concat(), MAX_RESPONSE)?;
    Ok(serde_json::from_slice(&reply)?)
}

pub fn request(id: &str, command: &Request) -> Reply {
    endpoint(id).and_then(|path|exchange(&path,command))
        .map_err(|e|format!("No verified reply from Rikka ({e}). Check the desktop app and profile before retrying."))?
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::thread;

    #[test]
    fn round_trip_rotates_credentials_and_reports_rejections() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("endpoint");
        let listener = TcpListener::bind((LOCAL, 0))?;
        let port = listener.local_addr()?.port();
        let obsolete = publish(&file, port)?;
        let key = publish(&file, port)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(&file)?.permissions().mode() & 0o077, 0);
        }
        let server = thread::spawn(move || -> io::Result<()> {
            let run = |req| match req {
                Request::Status => Ok(json!({"paused":false})),
                Request::Resume => Err("review required".into()),
                _ => panic!("unexpected command"),
            };
            let _err = handle(listener.accept()?.0, &obsolete, &|_| {
                panic!("bad authentication")
            })
            .unwrap_err();

            for _ in 0..2 {
                handle(listener.accept()?.0, &key, &run)?;
            }
            Ok(())
        });
        assert_eq!(
            exchange(&file, &Request::Pause).unwrap_err().kind(),
            io::ErrorKind::PermissionDenied
        );
        assert_eq!(
            exchange(&file, &Request::Status)?,
            Ok(json!({"paused":false}))
        );
        assert_eq!(
            exchange(&file, &Request::Resume)?,
            Err("review required".into())
        );
        server.join().unwrap()
    }

    #[test]
    fn large_or_replayed_frames_never_dispatch() -> io::Result<()> {
        let listener = TcpListener::bind((LOCAL, 0))?;
        let addr = listener.local_addr()?;
        let key = hmac::Key::new(hmac::HMAC_SHA256, &random()?);
        let server_key = key.clone();
        let server = thread::spawn(move || -> io::Result<()> {
            for expected in [io::ErrorKind::InvalidData, io::ErrorKind::PermissionDenied] {
                let err = handle(listener.accept()?.0, &server_key, &|_| panic!()).unwrap_err();
                assert_eq!(err.kind(), expected);
            }
            Ok(())
        });
        let hello = || -> io::Result<_> {
            let mut conn = Connection::new(TcpStream::connect(addr)?)?;
            let nonce = random()?;
            conn.stream.write_all(&nonce)?;
            let challenge = conn.receive(&key, &[b"hello".as_slice(), &nonce].concat(), 32)?;
            Ok((conn, challenge))
        };
        let (mut first, old) = hello()?;
        first.stream.write_all(&u32::MAX.to_be_bytes())?;
        let (mut second, _) = hello()?;
        let data = serde_json::to_vec(&Request::LockAll)?;
        second.send(
            &key,
            &[b"request".as_slice(), &old].concat(),
            &data,
            MAX_REQUEST,
        )?;
        server.join().unwrap()
    }
}
