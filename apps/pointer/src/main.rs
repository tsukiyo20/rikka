//! One interactive session. Never reuse a benchmark endpoint for input.
mod pair;

use rikka_input::StopHandle;
#[cfg(any(target_os = "macos", test))]
use rikka_input::{Edge, ShareConfig};
#[cfg(target_os = "macos")]
use rikka_input::{Frame, Screen};
use std::{
    sync::{Arc, atomic::AtomicBool},
    time::Duration,
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
const PORT: u16 = 49752;

#[cfg(any(target_os = "macos", test))]
fn settings(args: &[String]) -> Result<ShareConfig> {
    let mut hz = rikka_input::config::DEFAULT_HZ;
    let mut edge = Edge::Right;
    let mut args = args.iter();
    while let Some(a) = args.next() {
        match a.as_str() {
            "--hz" => hz = args.next().ok_or("missing Hz")?.parse()?,
            "--left" => edge = Edge::Left,
            "--right" => edge = Edge::Right,
            "--top" => edge = Edge::Top,
            "--bottom" => edge = Edge::Bottom,
            _ => {
                return Err(
                    "usage: rikka-pointer [--hz 125..8000] [--left|--right|--top|--bottom]".into(),
                );
            }
        }
    }
    ShareConfig::new(edge, hz)
}

#[tokio::main]
async fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    #[cfg(target_os = "macos")]
    {
        let config = settings(&args)?;
        rikka_input::mac::preflight()?;
        let (endpoint, conn, mut tx, mut rx) = pair::host(PORT).await?;
        let mut size = [0; 8];
        tokio::time::timeout(Duration::from_secs(10), rx.read_exact(&mut size)).await??;
        let screen = Screen::decode(size)?;
        println!(
            "Paired. Windows on the {} at up to {} Hz. Ctrl+C stops sharing.",
            if config.edge.is_left() {
                "left"
            } else {
                "right"
            },
            config.hz
        );
        let (out, mut events) = tokio::sync::mpsc::channel::<Frame>(64);
        let stop = StopHandle::new();
        let stop_writer = stop.clone();
        let link = conn.clone();
        tokio::spawn(async move {
            let write = async {
                while let Some(frame) = events.recv().await {
                    tx.write_all(&frame.bytes()).await?;
                }
                Ok::<_, quinn::WriteError>(())
            };
            tokio::select! {
                _ = write => {},
                _ = tokio::signal::ctrl_c() => { stop_writer.stop(); },
                _ = link.closed() => { stop_writer.stop(); },
            }
            link.close(0u32.into(), b"stopped");
        });
        let receiving = Arc::new(AtomicBool::new(false));
        let result = rikka_input::mac::run_capture(
            conn.clone(),
            out,
            screen,
            config,
            receiving,
            stop.clone(),
        );
        stop.stop();
        conn.close(0u32.into(), b"stopped");
        endpoint.wait_idle().await;
        result
    }
    #[cfg(windows)]
    {
        let [ip] = args.as_slice() else {
            return Err("usage: rikka-pointer.exe <Mac LAN IPv4>".into());
        };
        let (ep, conn, mut tx, rx) =
            pair::join((ip.parse::<std::net::Ipv4Addr>()?, PORT).into()).await?;
        let screen = rikka_input::windows::screen()?;
        tx.write_all(&screen.bytes()).await?;
        println!("Mouse sharing active. Press Ctrl+C to disconnect.");
        let stop = StopHandle::new();
        let receiving = Arc::new(AtomicBool::new(false));
        let result = tokio::select! {
            r = rikka_input::windows::run_inject(&conn, rx, screen, receiving, stop.clone()) => r,
            _ = tokio::signal::ctrl_c() => {
                stop.stop();
                Ok(())
            }
        };
        conn.close(0u32.into(), b"stopped");
        ep.wait_idle().await;
        result
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = args;
        Err("Requires macOS or Windows".into())
    }
}

#[test]
fn rate_limits() {
    assert_eq!(
        settings(&[]).unwrap(),
        ShareConfig {
            edge: Edge::Right,
            hz: 500
        }
    );
    assert_eq!(
        settings(&["--left".into(), "--hz".into(), "8000".into()]).unwrap(),
        ShareConfig {
            edge: Edge::Left,
            hz: 8000
        }
    );
    assert!(settings(&["--hz".into(), "0".into()]).is_err());
}
