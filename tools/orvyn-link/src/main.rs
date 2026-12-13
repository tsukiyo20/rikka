mod bench;
mod rate;
use rate::Mode;
mod timing;
mod wire;
use quinn::{ClientConfig, Endpoint, ServerConfig};
use rustls::{
    RootCertStore,
    pki_types::{CertificateDer, PrivatePkcs8KeyDer},
};
use std::{net::SocketAddr, path::Path, sync::Arc, time::Duration};
use tokio::time::timeout;
type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
const NAME: &str = "orvyn.test";

fn host(addr: SocketAddr) -> Result<(Endpoint, Vec<u8>)> {
    let cert = rcgen::generate_simple_self_signed(vec![NAME.into()])?;
    let key = PrivatePkcs8KeyDer::from(cert.signing_key.serialize_der());
    let der = cert.cert.der().clone();
    let config = ServerConfig::with_single_cert(vec![der.clone()], key.into())?;
    Ok((Endpoint::server(config, addr)?, der.to_vec()))
}

async fn serve(ep: Endpoint, mode: Mode) -> Result<()> {
    let incoming = timeout(Duration::from_secs(600), ep.accept())
        .await?
        .ok_or("endpoint closed")?;
    let conn = timeout(Duration::from_secs(15), incoming).await??;
    timeout(Duration::from_secs(90), bench::run(&conn, false, mode)).await??;
    drop(conn);
    ep.wait_idle().await;
    Ok(())
}

async fn connect(addr: SocketAddr, cert: Vec<u8>, mode: Mode) -> Result<()> {
    let mut roots = RootCertStore::empty();
    roots.add(CertificateDer::from(cert))?;
    let mut ep = Endpoint::client("0.0.0.0:0".parse()?)?;
    ep.set_default_client_config(ClientConfig::with_root_certificates(Arc::new(roots))?);
    let conn = timeout(Duration::from_secs(15), ep.connect(addr, NAME)?).await??;
    timeout(Duration::from_secs(90), bench::run(&conn, true, mode)).await??;
    drop(conn);
    ep.wait_idle().await;
    Ok(())
}

async fn loopback(mode: Mode) -> Result<()> {
    let (ep, cert) = host("127.0.0.1:0".parse()?)?;
    let addr = ep.local_addr()?;
    // The deadline sender briefly owns its task. Let the peer run independently.
    let server = tokio::spawn(serve(ep, mode));
    tokio::try_join!(async { server.await? }, connect(addr, cert, mode))?;
    Ok(())
}

#[tokio::main]
async fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let (rate, args) = match args.as_slice() {
        [flag, tail @ ..] if flag == "--8k" => (Mode::Deadline8k, tail),
        [flag, tail @ ..] if flag == "--8k-tokio" => (Mode::Tokio8k, tail),
        other => (Mode::Normal, other),
    };
    if rate != Mode::Normal {
        println!("8 kHz synthetic test | {rate:?} | 80000 samples per direction");
    }
    match args {
        [mode] if mode == "diagnose" && rate == Mode::Normal => {
            timing::baseline().await;
            println!("QUIC loopback | both endpoints are on this machine");
            loopback(rate).await
        }
        [mode] if mode == "loopback" => loopback(rate).await,
        [mode, addr, path] if mode == "host" => {
            let (ep, cert) = host(addr.parse()?)?;
            let dir = Path::new(path);
            std::fs::create_dir_all(dir)?;
            std::fs::write(dir.join("server.der"), cert)?;
            std::fs::write(dir.join("address.txt"), ep.local_addr()?.to_string())?;
            println!(
                "Listening on {} for one synthetic test (10 minute limit)",
                ep.local_addr()?
            );
            serve(ep, rate).await
        }
        [mode, path] if mode == "join" => {
            let dir = Path::new(path);
            let addr = std::fs::read_to_string(dir.join("address.txt"))?
                .trim()
                .parse()?;
            connect(addr, std::fs::read(dir.join("server.der"))?, rate).await
        }
        _ => Err(
            "usage: orvyn-link diagnose | [--8k | --8k-tokio] loopback | host <IPv4:port> <session-dir> | join <session-dir>"
                .into(),
        ),
    }
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    #[ignore = "runs an 8-second local QUIC exchange"]
    async fn local_quic() {
        super::loopback(super::Mode::Normal).await.unwrap();
    }
}
