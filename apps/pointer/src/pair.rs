//! TCP supplies only an untrusted, ephemeral public certificate. Both users
//! compare TLS exporter digits out of band before any mouse code can run.
use super::{Duration, Result};
use quinn::{Connection, Endpoint, RecvStream, SendStream, TransportConfig};
use std::sync::Arc;
use tokio::time::timeout;
const NAME: &str = "pointer.orvyn.invalid";
const WAIT: Duration = Duration::from_secs(90);
type Session = (Endpoint, Connection, SendStream, RecvStream);

fn transport() -> Arc<TransportConfig> {
    let mut config = TransportConfig::default();
    config
        .keep_alive_interval(Some(Duration::from_millis(250)))
        .max_idle_timeout(Some(Duration::from_millis(1500).try_into().unwrap()))
        .datagram_send_buffer_size(1024)
        .datagram_receive_buffer_size(Some(4096));
    Arc::new(config)
}

fn digits(c: &Connection, role: &[u8]) -> Result<String> {
    let mut bytes = [0; 4];
    c.export_keying_material(&mut bytes, b"EXPORTER-Orvyn-pointer-v1", role)
        .map_err(|_| "TLS pairing unavailable")?;
    Ok(format!("{:06}", u32::from_be_bytes(bytes) % 1_000_000))
}

async fn confirm(c: &Connection) -> Result<()> {
    let mac = digits(c, b"mac")?;
    let win = digits(c, b"windows")?;
    let (code, expected) = if cfg!(windows) {
        (win, mac)
    } else {
        (mac, win)
    };
    println!(
        "Peer {}. This session permits mouse control of Windows.\nType the 6 digits shown on the OTHER computer to allow it, or Enter to cancel.\nThis screen shows {code}",
        c.remote_address()
    );
    let (tx, rx) = tokio::sync::oneshot::channel();
    std::thread::spawn(move || {
        let mut line = String::new();
        if std::io::stdin().read_line(&mut line).is_ok() {
            let _ = tx.send(line);
        }
    });
    tokio::select! {
        line=timeout(WAIT,rx)=>if line??.trim()!=expected{return Err("pairing declined or mismatch".into())},
        _=c.closed()=>return Err("peer disconnected".into())
    }
    Ok(())
}

#[cfg(any(target_os = "macos", test))]
async fn listen(port: u16) -> Result<(Endpoint, tokio::net::TcpListener, Vec<u8>)> {
    let cert = rcgen::generate_simple_self_signed(vec![NAME.into()])?;
    let key = rustls::pki_types::PrivatePkcs8KeyDer::from(cert.signing_key.serialize_der());
    let der = cert.cert.der().clone();
    let mut config = quinn::ServerConfig::with_single_cert(vec![der.clone()], key.into())?;
    config.transport_config(transport());
    let ep = Endpoint::server(config, ([0, 0, 0, 0], port).into())?;
    let tcp = tokio::net::TcpListener::bind(ep.local_addr()?).await?;
    Ok((ep, tcp, der.to_vec()))
}

#[cfg(any(target_os = "macos", test))]
async fn accept(ep: &Endpoint, tcp: tokio::net::TcpListener, der: Vec<u8>) -> Result<Connection> {
    let (mut socket, peer) = tcp.accept().await?;
    use tokio::io::AsyncWriteExt;
    socket.write_u16(der.len().try_into()?).await?;
    socket.write_all(&der).await?;
    drop(socket);
    drop(tcp);
    let incoming = ep.accept().await.ok_or("endpoint closed")?;
    if incoming.remote_address().ip() != peer.ip() {
        return Err("unexpected peer".into());
    }
    Ok(incoming.await?)
}

#[cfg(target_os = "macos")]
pub async fn host(port: u16) -> Result<Session> {
    let (ep, tcp, der) = listen(port).await?;
    println!("Waiting for Windows on TCP + UDP {port} for 3 minutes.");
    let c = timeout(Duration::from_secs(180), accept(&ep, tcp, der)).await??;
    confirm(&c).await?;
    let (mut tx, mut rx) = timeout(WAIT, c.accept_bi()).await??;
    let mut hello = [0; 4];
    timeout(WAIT, rx.read_exact(&mut hello)).await??;
    if &hello != b"ORV1" {
        return Err("version mismatch".into());
    }
    tx.write_all(b"OK").await?;
    Ok((ep, c, tx, rx))
}

#[cfg(any(windows, test))]
async fn connect(addr: std::net::SocketAddr) -> Result<(Endpoint, Connection)> {
    let mut tcp = tokio::net::TcpStream::connect(addr).await?;
    use tokio::io::AsyncReadExt;
    let mut der = vec![0; tcp.read_u16().await? as usize];
    tcp.read_exact(&mut der).await?;
    let mut roots = rustls::RootCertStore::empty();
    roots.add(der.into())?;
    let mut config = quinn::ClientConfig::with_root_certificates(Arc::new(roots))?;
    config.transport_config(transport());
    let mut ep = Endpoint::client(([0, 0, 0, 0], 0).into())?;
    ep.set_default_client_config(config);
    let c = ep.connect(addr, NAME)?.await?;
    Ok((ep, c))
}

#[cfg(windows)]
pub async fn join(addr: std::net::SocketAddr) -> Result<Session> {
    let (ep, c) = timeout(Duration::from_secs(10), connect(addr)).await??;
    confirm(&c).await?;
    let (mut tx, mut rx) = c.open_bi().await?;
    tx.write_all(b"ORV1").await?;
    let mut ack = [0; 2];
    timeout(WAIT, rx.read_exact(&mut ack)).await??;
    if &ack != b"OK" {
        return Err("Mac did not confirm".into());
    }
    Ok((ep, c, tx, rx))
}

#[tokio::test]
async fn pairing_and_pointer_over_quic() -> Result<()> {
    let (ep, tcp, der) = listen(0).await.unwrap();
    let addr = ([127, 0, 0, 1], ep.local_addr().unwrap().port()).into();
    let (a, (_client, b)) = tokio::try_join!(accept(&ep, tcp, der), connect(addr)).unwrap();
    for role in [b"mac".as_slice(), b"windows"] {
        assert_eq!(digits(&a, role)?, digits(&b, role)?);
    }
    use crate::pointer::*;
    use orvyn_core::pointer::Source;
    let screen = Screen {
        width: 1440,
        height: 900,
    };
    let mut src = Source::new(1);
    let mut gate = Gate::default();
    let mut positions = vec![];
    let mut record = |f: Frame| {
        positions.push(f.at.motion.x);
        Ok(())
    };
    let mut tx = a.open_uni().await?;
    let enter = Frame {
        kind: ENTER,
        at: src.sample(3, 20).unwrap(),
        value: 0,
    };
    tx.write_all(&enter.bytes()).await?;
    let mut rx = b.accept_uni().await?;
    let mut bytes = [0; LEN];
    rx.read_exact(&mut bytes).await?;
    gate.apply(Frame::parse(&bytes, screen, false)?, &mut record)?;
    let motion = Frame {
        kind: MOVE,
        at: src.sample(100, 4).unwrap(),
        value: 0,
    };
    a.send_datagram(motion.bytes().to_vec().into())?;
    let data = timeout(Duration::from_secs(2), b.read_datagram()).await??;
    gate.apply(Frame::parse(&data, screen, true)?, &mut record)?;
    // Deliberately omit the last motion datagram.
    let rest = Frame {
        kind: REST,
        at: src.sample(29, 0).unwrap(),
        value: 0,
    };
    tx.write_all(&rest.bytes()).await?;
    rx.read_exact(&mut bytes).await?;
    gate.apply(Frame::parse(&bytes, screen, false)?, &mut record)?;
    assert_eq!(positions, [3, 103, 132]);
    Ok(())
}
