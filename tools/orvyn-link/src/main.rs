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

#[derive(Clone)]
enum Test {
    Single(Mode),
    Sweep(bench::sweep::Plan),
}
async fn run(conn: &quinn::Connection, client: bool, test: Test) -> Result<()> {
    match test {
        Test::Single(mode) => {
            timeout(Duration::from_secs(90), bench::run(conn, client, mode)).await?
        }
        Test::Sweep(plan) => bench::sweep::run(conn, client, plan).await,
    }
}

async fn serve(ep: Endpoint, test: Test) -> Result<()> {
    let incoming = timeout(Duration::from_secs(600), ep.accept())
        .await?
        .ok_or("endpoint closed")?;
    let conn = timeout(Duration::from_secs(15), incoming).await??;
    run(&conn, false, test).await?;
    drop(conn);
    ep.wait_idle().await;
    Ok(())
}

async fn connect(addr: SocketAddr, cert: Vec<u8>, test: Test) -> Result<()> {
    let mut roots = RootCertStore::empty();
    roots.add(CertificateDer::from(cert))?;
    let mut ep = Endpoint::client("0.0.0.0:0".parse()?)?;
    ep.set_default_client_config(ClientConfig::with_root_certificates(Arc::new(roots))?);
    let conn = timeout(Duration::from_secs(15), ep.connect(addr, NAME)?).await??;
    run(&conn, true, test).await?;
    drop(conn);
    ep.wait_idle().await;
    Ok(())
}

async fn loopback(test: Test) -> Result<()> {
    let (ep, cert) = host("127.0.0.1:0".parse()?)?;
    let addr = ep.local_addr()?;
    // The deadline sender briefly owns its task. Let the peer run independently.
    let server = tokio::spawn(serve(ep, test.clone()));
    tokio::try_join!(async { server.await? }, connect(addr, cert, test))?;
    Ok(())
}

#[tokio::main]
async fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if let [action, path] = args.as_slice()
        && action == "report"
    {
        return bench::sweep::export(Path::new(path));
    }
    let (sweep, args) = match args.as_slice() {
        [flag, tail @ ..] if flag == "--sweep" || flag == "--quick-sweep" => {
            (Some(flag == "--quick-sweep"), tail)
        }
        other => (None, other),
    };
    let (rate, args) = match args {
        [flag, tail @ ..] if flag == "--8k" => (Mode::Deadline8k, tail),
        [flag, tail @ ..] if flag == "--8k-tokio" => (Mode::Tokio8k, tail),
        other => (Mode::Normal, other),
    };
    if sweep.is_some() && rate != Mode::Normal {
        return Err("choose one pacing mode".into());
    }
    if rate != Mode::Normal {
        println!("8 kHz synthetic test | {rate:?} | 80000 samples per direction");
    }
    let test = |path: &Path| match sweep {
        Some(quick) => Test::Sweep(bench::sweep::Plan {
            quick,
            dir: path.to_owned(),
        }),
        None => Test::Single(rate),
    };
    match args {
        [mode, dir] if mode == "loopback" && sweep.is_some() => {
            loopback(test(Path::new(dir))).await
        }
        [mode] if mode == "diagnose" && sweep.is_none() && rate == Mode::Normal => {
            timing::baseline().await;
            println!("QUIC loopback | both endpoints are on this machine");
            loopback(Test::Single(rate)).await
        }
        [mode] if mode == "loopback" && sweep.is_none() => {
            loopback(Test::Single(rate)).await
        }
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
            serve(ep, test(dir)).await
        }
        [mode, path] if mode == "join" => {
            let dir = Path::new(path);
            let addr = std::fs::read_to_string(dir.join("address.txt"))?
                .trim()
                .parse()?;
            connect(addr, std::fs::read(dir.join("server.der"))?, test(dir)).await
        }
        _ => Err(
            "usage: orvyn-link diagnose | report <file.jsonl> | [--8k | --8k-tokio | --sweep | --quick-sweep] (loopback [output-dir] | host <IPv4:port> <session-dir> | join <session-dir>)"
                .into(),
        ),
    }
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    #[ignore = "runs an 8-second local QUIC exchange"]
    async fn local_quic() {
        super::loopback(super::Test::Single(super::Mode::Normal))
            .await
            .unwrap();
    }
}
