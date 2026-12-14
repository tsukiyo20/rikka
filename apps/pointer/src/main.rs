//! One interactive session. Never reuse a benchmark endpoint for input.
#[cfg(target_os = "macos")]
mod mac;
mod pair;
mod pointer;
#[cfg(windows)]
mod windows;
use std::time::Duration;
type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
const PORT: u16 = 49752;

#[cfg(any(target_os = "macos", test))]
fn settings(args: &[String]) -> Result<(u32, bool)> {
    let mut hz = 500;
    let mut left = false;
    let mut args = args.iter();
    while let Some(a) = args.next() {
        match a.as_str() {
            "--hz" => hz = args.next().ok_or("missing Hz")?.parse()?,
            "--left" => left = true,
            _ => return Err("usage: orvyn-pointer [--hz 125..8000] [--left]".into()),
        }
    }
    if !(125..=8000).contains(&hz) {
        return Err("expected 125..8000 Hz".into());
    }
    Ok((hz, left))
}

#[tokio::main]
async fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    #[cfg(target_os = "macos")]
    {
        let (hz, left) = settings(&args)?;
        mac::preflight()?;
        let (endpoint, conn, mut tx, mut rx) = pair::host(PORT).await?;
        let mut size = [0; 8];
        tokio::time::timeout(Duration::from_secs(10), rx.read_exact(&mut size)).await??;
        let screen = pointer::Screen::decode(size)?;
        println!(
            "Paired. Windows on the {} at up to {hz} Hz. Esc stops sharing.",
            if left { "left" } else { "right" }
        );
        let (out, mut events) = tokio::sync::mpsc::channel::<pointer::Frame>(64);
        let link = conn.clone();
        tokio::spawn(async move {
            let write = async {
                while let Some(frame) = events.recv().await {
                    tx.write_all(&frame.bytes()).await?;
                }
                Ok::<_, quinn::WriteError>(())
            };
            tokio::select! {_=write=>{},_=tokio::signal::ctrl_c()=>{},_=link.closed()=>{}}
            link.close(0u32.into(), b"stopped");
        });
        let result = mac::run(conn.clone(), out, screen, hz, left);
        conn.close(0u32.into(), b"stopped");
        endpoint.wait_idle().await;
        result
    }
    #[cfg(windows)]
    {
        let [ip] = args.as_slice() else {
            return Err("usage: orvyn-pointer.exe <Mac LAN IPv4>".into());
        };
        let (ep, conn, mut tx, rx) =
            pair::join((ip.parse::<std::net::Ipv4Addr>()?, PORT).into()).await?;
        let screen = windows::screen()?;
        tx.write_all(&screen.bytes()).await?;
        println!("Mouse sharing active. Press Esc to disconnect.");
        let result = tokio::select! {
            r=windows::run(&conn,rx,screen)=>r,
            _=tokio::signal::ctrl_c()=>Ok(())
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
    assert_eq!(settings(&[]).unwrap(), (500, false));
    assert_eq!(
        settings(&["--left".into(), "--hz".into(), "8000".into()]).unwrap(),
        (8000, true)
    );
    assert!(settings(&["--hz".into(), "0".into()]).is_err());
}
