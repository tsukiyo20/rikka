//! Race pinned TLS handshakes, then identify exactly one connection. A live
//! input session never migrates just because a different address looks faster.
use super::{Duration, Instant, Result};
use quinn::{ClientConfig, Connection, Endpoint};
use std::net::{Ipv4Addr, SocketAddr};
use tokio::{task::JoinSet, time::timeout_at};

#[derive(Clone, Copy, Default, Debug)]
pub(super) struct History {
    pub last: Option<(Option<Ipv4Addr>, Ipv4Addr)>,
    pub penalty: u32,
    pub sampled: Option<Instant>,
}
pub(super) fn lan_available() -> Option<bool> {
    Some(if_addrs::get_if_addrs().ok()?.iter().any(
        |i| matches!(i.ip(),std::net::IpAddr::V4(ip) if !ip.is_loopback() && !ip.is_unspecified()),
    ))
}
fn candidates(
    addrs: &[SocketAddr],
    local: &[(Ipv4Addr, Ipv4Addr)],
) -> Vec<(SocketAddr, Option<Ipv4Addr>)> {
    let mut paths = Vec::new();
    let mut extra = Vec::new();
    for &addr in addrs.iter().take(8) {
        let SocketAddr::V4(v4) = addr else { continue };
        paths.push((addr, None));
        let direct = local.iter().filter(|(ip, mask)| {
            *ip != *v4.ip()
                && !mask.is_unspecified()
                && (ip.to_bits() ^ v4.ip().to_bits()) & mask.to_bits() == 0
        });
        for &(ip, _) in direct {
            if !extra.contains(&(addr, Some(ip))) {
                extra.push((addr, Some(ip)))
            }
        }
    }
    // Preserve the system route even if binding a specific source fails.
    if local.len() > 1 {
        paths.extend(extra.into_iter().take(8))
    }
    paths
}

// Quinn exposes the destination IP only on the accepting side. A connected
// UDP socket queries the OS route without sending another probe packet.
fn default_source(addr: SocketAddr) -> Option<Ipv4Addr> {
    let sock = std::net::UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    sock.connect(addr).ok()?;
    match sock.local_addr().ok()? {
        SocketAddr::V4(a) => Some(*a.ip()),
        _ => None,
    }
}
pub(super) fn source(conn: &Connection) -> Option<Ipv4Addr> {
    match conn.local_ip()? {
        std::net::IpAddr::V4(ip) => Some(ip),
        _ => None,
    }
}
fn rank(
    history: History,
    local: Option<Ipv4Addr>,
    remote: Ipv4Addr,
    rtt: Duration,
    elapsed: Duration,
    lost: u64,
) -> u64 {
    let base = rtt.as_micros() as u64 + elapsed.as_micros() as u64 / 4 + lost.min(10) * 10_000;
    let same = history.last == Some((local, remote))
        && history
            .sampled
            .is_some_and(|t| t.elapsed() < Duration::from_secs(90));
    if same {
        (base + u64::from(history.penalty) * 1000).saturating_sub(1500)
    } else {
        base
    }
}
pub(super) async fn race(
    ep: &Endpoint,
    cfg: ClientConfig,
    addrs: &[SocketAddr],
    history: History,
) -> Result<(Connection, Option<Ipv4Addr>)> {
    let targets = addrs.to_vec();
    let routes = tokio::task::spawn_blocking(move || {
        let local = if_addrs::get_if_addrs()
            .unwrap_or_default()
            .into_iter()
            .filter_map(|i| match i.addr {
                if_addrs::IfAddr::V4(v) if v.ip.is_private() || v.ip.is_link_local() => {
                    Some((v.ip, v.netmask))
                }
                _ => None,
            })
            .collect::<Vec<_>>();
        let defaults = targets
            .iter()
            .map(|&remote| (remote, default_source(remote)))
            .collect::<std::collections::BTreeMap<_, _>>();
        candidates(&targets, &local)
            .into_iter()
            .filter_map(|(remote, bind)| {
                let default = defaults[&remote];
                if bind.is_some() && bind == default {
                    return None;
                }
                Some((remote, bind, bind.or(default)))
            })
            .collect::<Vec<_>>()
    })
    .await?;
    let mut jobs = JoinSet::new();
    for (remote, bind, local) in routes {
        let ep = match bind {
            None => ep.clone(),
            Some(ip) => match Endpoint::client((ip, 0).into()) {
                Ok(client) => client,
                Err(_) => continue,
            },
        };
        let cfg = cfg.clone();
        jobs.spawn(async move {
            let start = Instant::now();
            let conn = ep
                .connect_with(cfg, remote, super::wire::DNS)
                .ok()?
                .await
                .ok()?;
            let std::net::IpAddr::V4(ip) = remote.ip() else {
                return None;
            };
            let p = conn.stats().path;
            let score = rank(history, local, ip, p.rtt, start.elapsed(), p.lost_packets);
            Some((score, conn, local))
        });
    }
    let mut deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    let mut best: Option<(u64, Connection, Option<Ipv4Addr>)> = None;
    while let Ok(Some(result)) = timeout_at(deadline, jobs.join_next()).await {
        let Ok(Some(candidate)) = result else {
            continue;
        };
        if best.is_none() {
            deadline = deadline.min(tokio::time::Instant::now() + Duration::from_millis(35));
        }
        if best.as_ref().is_none_or(|old| candidate.0 < old.0) {
            if let Some(old) = best.replace(candidate) {
                old.1.close(0u32.into(), b"other path selected");
            }
        } else {
            candidate.1.close(0u32.into(), b"other path selected");
        }
    }
    let (_, conn, bind) = best.ok_or("unreachable peer")?;
    Ok((conn, bind))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn direct_sources_are_scoped_and_system_routes_survive() {
        let a = Ipv4Addr::new(192, 168, 1, 2);
        let b = Ipv4Addr::new(10, 0, 0, 2);
        let mask = Ipv4Addr::new(255, 255, 255, 0);
        let dest = SocketAddr::from(([10, 0, 0, 5], 7777));
        assert_eq!(
            candidates(&[dest], &[(a, mask), (b, mask)]),
            vec![(dest, None), (dest, Some(b))]
        );
    }
    #[test]
    fn recent_path_has_hysteresis_but_loss_overrides_it() {
        let remote = Ipv4Addr::LOCALHOST;
        let mut h = History {
            last: Some((None, remote)),
            sampled: Some(Instant::now()),
            penalty: 0,
        };
        let score = |h, ms| {
            rank(
                h,
                None,
                remote,
                Duration::from_millis(ms),
                Duration::ZERO,
                0,
            )
        };
        assert!(score(h, 4) < score(History::default(), 3));
        h.penalty = 10;
        assert!(score(h, 4) > score(History::default(), 6));
    }
}
