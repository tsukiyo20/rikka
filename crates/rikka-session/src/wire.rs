//! Discovery data only bootstraps TLS. Each endpoint must additionally prove
//! ownership of its persistent key on this exact QUIC connection.
use crate::{Id, Result};
use base64::{Engine, engine::general_purpose::STANDARD};
use mdns_sd::{ResolvedService, ServiceInfo};
use quinn::{Connection, Endpoint, RecvStream, SendStream};
use ring::signature::{self, Ed25519KeyPair, KeyPair};
use std::{collections::HashMap, net::SocketAddr, sync::Arc, time::Duration};

pub const SERVICE: &str = "_rikka._udp.local.";
pub const PROTOCOL_VERSION: u32 = 1;
/// Preferred QUIC UDP port so peers with cached addresses can reconnect
/// directly even when mDNS is quiet during display/network sleep.
pub const DEFAULT_PORT: u16 = 24810;
pub(super) const DNS: &str = "desktop.rikka.invalid";

/// Skip WebPKI/ephemeral cert pinning when dialing a peer directly by IP or
/// reconnecting via a cached endpoint after the peer restarted with a fresh
/// self-signed cert. Peer authentication is enforced immediately afterwards in
/// `Local::identify` via an Ed25519 signature over the TLS exporter binding
/// (`EXPORTER-Rikka-desktop-v1`) plus trusted-ID check or 6-digit SAS code.
#[derive(Debug)]
struct IdentityBoundTlsVerifier(Arc<rustls::crypto::CryptoProvider>);

impl rustls::client::danger::ServerCertVerifier for IdentityBoundTlsVerifier {
    fn verify_server_cert(
        &self,
        _end_entity: &rustls::pki_types::CertificateDer<'_>,
        _intermediates: &[rustls::pki_types::CertificateDer<'_>],
        _server_name: &rustls::pki_types::ServerName<'_>,
        _ocsp_response: &[u8],
        _now: rustls::pki_types::UnixTime,
    ) -> std::result::Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        Ok(rustls::client::danger::ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &rustls::pki_types::CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> std::result::Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(
            message,
            cert,
            dss,
            &self.0.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &rustls::pki_types::CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> std::result::Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(
            message,
            cert,
            dss,
            &self.0.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

fn direct_client_config() -> Result<quinn::ClientConfig> {
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let tls = rustls::ClientConfig::builder_with_provider(provider.clone())
        .with_safe_default_protocol_versions()?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(IdentityBoundTlsVerifier(provider)))
        .with_no_client_auth();
    let quic = quinn::crypto::rustls::QuicClientConfig::try_from(tls)?;
    let mut cfg = quinn::ClientConfig::new(Arc::new(quic));
    cfg.transport_config(transport());
    Ok(cfg)
}

/// Parse a user-entered target such as `192.168.1.10`, `100.64.0.5:24810`,
/// `[fe80::1]:24810`, or `my-mac.local` into `(host, port)`.
pub fn parse_connect_target(raw: &str) -> Option<(String, u16)> {
    let s = raw.trim();
    if s.is_empty() || s.len() > 255 || s.chars().any(char::is_whitespace) {
        return None;
    }
    if let Ok(addr) = s.parse::<SocketAddr>() {
        return (addr.port() > 0).then(|| (addr.ip().to_string(), addr.port()));
    }
    if let Ok(ip) = s.parse::<std::net::IpAddr>() {
        return Some((ip.to_string(), DEFAULT_PORT));
    }
    if let Some(rest) = s.strip_prefix('[') {
        let (host, tail) = rest.split_once(']')?;
        if host.is_empty() {
            return None;
        }
        let port = if tail.is_empty() {
            DEFAULT_PORT
        } else {
            tail.strip_prefix(':')?.parse::<u16>().ok()?
        };
        return (port > 0).then(|| (host.to_owned(), port));
    }
    if let Some((host, port_str)) = s.rsplit_once(':')
        && !host.contains(':')
    {
        let port = port_str.parse::<u16>().ok()?;
        return (!host.is_empty() && port > 0).then(|| (host.to_owned(), port));
    }
    Some((s.to_owned(), DEFAULT_PORT))
}

pub(super) fn is_cgnat_or_vpn(ip: std::net::Ipv4Addr) -> bool {
    let o = ip.octets();
    // RFC 6598 Shared Address Space (100.64.0.0/10), used by Tailscale and many mesh VPNs.
    o[0] == 100 && (o[1] & 0xC0) == 64
}

pub(super) fn is_routable_lan_v6(ip: std::net::Ipv6Addr) -> bool {
    if ip.is_loopback() || ip.is_unspecified() || ip.is_multicast() {
        return false;
    }
    let seg0 = ip.segments()[0];
    // Skip link-local fe80::/10 (requires OS interface scope ID) and IPv4-mapped addresses.
    let is_link_local = (seg0 & 0xffc0) == 0xfe80;
    !is_link_local && ip.to_ipv4_mapped().is_none()
}

pub(super) fn normalize_ip(ip: std::net::IpAddr) -> std::net::IpAddr {
    match ip {
        std::net::IpAddr::V6(v6) => v6
            .to_ipv4_mapped()
            .map_or(std::net::IpAddr::V6(v6), std::net::IpAddr::V4),
        v4 => v4,
    }
}

pub(super) fn normalize_addr(addr: SocketAddr) -> SocketAddr {
    SocketAddr::new(normalize_ip(addr.ip()), addr.port())
}

/// RFC 4594 Real-Time Interactive DSCP CS4 (32 << 2 = 0x80), mapped by Wi-Fi
/// WMM routers to the high-priority `AC_VI` hardware queue without triggering
/// strict voice-queue rate-limiters on bulk QUIC traffic.
const LOW_LATENCY_TOS: u32 = 0x80;

fn apply_low_latency_qos(sock: &socket2::Socket, is_v6: bool) {
    // Best-effort: never fail socket binding if OS policy restricts QoS bits.
    let _ = sock.set_tos_v4(LOW_LATENCY_TOS);
    #[cfg(not(windows))]
    if is_v6 {
        let _ = sock.set_tclass_v6(LOW_LATENCY_TOS);
    }
    #[cfg(windows)]
    let _ = is_v6;
}

fn bind_dual_stack_udp(port: u16) -> std::io::Result<std::net::UdpSocket> {
    let sock = socket2::Socket::new(
        socket2::Domain::IPV6,
        socket2::Type::DGRAM,
        Some(socket2::Protocol::UDP),
    )?;
    sock.set_only_v6(false)?;
    sock.set_nonblocking(true)?;
    apply_low_latency_qos(&sock, true);
    let addr: SocketAddr = (std::net::Ipv6Addr::UNSPECIFIED, port).into();
    sock.bind(&addr.into())?;
    Ok(sock.into())
}

pub(super) fn bind_client_endpoint(ip: std::net::IpAddr) -> std::io::Result<Endpoint> {
    let domain = match ip {
        std::net::IpAddr::V4(_) => socket2::Domain::IPV4,
        std::net::IpAddr::V6(_) => socket2::Domain::IPV6,
    };
    let sock = socket2::Socket::new(domain, socket2::Type::DGRAM, Some(socket2::Protocol::UDP))?;
    sock.set_nonblocking(true)?;
    apply_low_latency_qos(&sock, ip.is_ipv6());
    let addr: SocketAddr = (ip, 0).into();
    sock.bind(&addr.into())?;
    let std_sock: std::net::UdpSocket = sock.into();
    let rt = quinn::default_runtime()
        .ok_or_else(|| std::io::Error::other("quinn async runtime unavailable"))?;
    Endpoint::new(quinn::EndpointConfig::default(), None, std_sock, rt)
}

fn bind_endpoint(cfg: quinn::ServerConfig, port: u16) -> Result<Endpoint> {
    if let Ok(sock) = bind_dual_stack_udp(port)
        && let Some(rt) = quinn::default_runtime()
        && let Ok(ep) = Endpoint::new(
            quinn::EndpointConfig::default(),
            Some(cfg.clone()),
            sock,
            rt,
        )
    {
        return Ok(ep);
    }
    let sock = socket2::Socket::new(
        socket2::Domain::IPV4,
        socket2::Type::DGRAM,
        Some(socket2::Protocol::UDP),
    )?;
    sock.set_nonblocking(true)?;
    apply_low_latency_qos(&sock, false);
    let addr: SocketAddr = ([0, 0, 0, 0], port).into();
    sock.bind(&addr.into())?;
    if let Some(rt) = quinn::default_runtime() {
        return Ok(Endpoint::new(
            quinn::EndpointConfig::default(),
            Some(cfg),
            sock.into(),
            rt,
        )?);
    }
    Ok(Endpoint::server(cfg, ([0, 0, 0, 0], port).into())?)
}
pub struct Local {
    pub id: Id,
    pub name: String,
    pub app_version: String,
    key: Ed25519KeyPair,
    pub ep: Endpoint,
    pub(super) cert: Vec<u8>,
}
#[derive(Clone)]
pub struct Peer {
    pub id: Id,
    pub name: String,
    pub os: String,
    pub protocol_version: u32,
    pub app_version: Option<String>,
    pub service: String,
    pub addrs: Vec<SocketAddr>,
    pub cert: Vec<u8>,
}
pub struct Link {
    pub source: Option<std::net::IpAddr>,
    pub id: Id,
    pub name: String,
    pub conn: Connection,
    pub code: String,
    pub manual: bool,
    tx: SendStream,
    rx: RecvStream,
}
fn transport() -> Arc<quinn::TransportConfig> {
    let mut config = quinn::TransportConfig::default();
    config
        .keep_alive_interval(Some(Duration::from_secs(2)))
        .max_idle_timeout(Some(Duration::from_secs(12).try_into().unwrap()))
        .max_concurrent_bidi_streams(4u32.into())
        .max_concurrent_uni_streams(6u32.into())
        .datagram_send_buffer_size(65_536)
        .datagram_receive_buffer_size(Some(65_536));
    Arc::new(config)
}
pub fn clean(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_alphanumeric() || " -_.".contains(*c))
        .take(32)
        .collect::<String>()
        .trim()
        .to_owned()
}
impl Local {
    #[cfg(test)]
    pub fn new(name: String, key: Ed25519KeyPair) -> Result<Self> {
        Self::with_app_version(name, String::new(), key)
    }
    pub fn with_app_version(
        name: String,
        app_version: String,
        key: Ed25519KeyPair,
    ) -> Result<Self> {
        let cert = rcgen::generate_simple_self_signed(vec![DNS.into()])?;
        let tls = rustls::pki_types::PrivatePkcs8KeyDer::from(cert.signing_key.serialize_der());
        let der = cert.cert.der().clone();
        let mut cfg = quinn::ServerConfig::with_single_cert(vec![der.clone()], tls.into())?;
        cfg.transport_config(transport());
        let ep = if cfg!(test) {
            bind_endpoint(cfg, 0)?
        } else {
            bind_endpoint(cfg.clone(), DEFAULT_PORT).or_else(|_| bind_endpoint(cfg, 0))?
        };
        Ok(Self {
            ep,
            id: hex::encode(key.public_key()),
            key,
            name,
            app_version: clean(&app_version),
            cert: der.to_vec(),
        })
    }
    pub fn advertisement(&self) -> Result<ServiceInfo> {
        let label = format!("rikka-{}", &self.id[..24]);
        let mut props = HashMap::from([
            ("id".to_owned(), self.id.clone()),
            ("name".to_owned(), self.name.clone()),
            ("os".to_owned(), std::env::consts::OS.to_owned()),
            ("v".to_owned(), PROTOCOL_VERSION.to_string()),
        ]);
        if !self.app_version.is_empty() {
            props.insert("app".to_owned(), self.app_version.clone());
        }
        for (i, chunk) in STANDARD
            .encode(&self.cert)
            .as_bytes()
            .chunks(220)
            .enumerate()
        {
            props.insert(format!("c{i}"), String::from_utf8(chunk.to_vec())?);
        }
        Ok(ServiceInfo::new(
            SERVICE,
            &label,
            &format!("{label}.local."),
            "",
            self.ep.local_addr()?.port(),
            props,
        )?
        .enable_addr_auto())
    }
    #[cfg(test)]
    pub async fn dial(&self, peer: &Peer, manual: bool) -> Result<Link> {
        self.dial_ranked(peer, manual, Default::default()).await
    }
    pub async fn dial_direct(
        &self,
        addr: SocketAddr,
        expected_id: Option<&Id>,
        manual: bool,
    ) -> Result<Link> {
        let cfg = direct_client_config()?;
        let conn = self.ep.connect_with(cfg, addr, DNS)?.await?;
        let link = self.identify(conn, Some(manual)).await?;
        if let Some(expected) = expected_id
            && link.id != *expected
        {
            return Err("unexpected identity".into());
        }
        Ok(link)
    }
    pub async fn dial_ranked(
        &self,
        peer: &Peer,
        manual: bool,
        history: super::paths::History,
    ) -> Result<Link> {
        let cfg = if peer.cert.is_empty() {
            direct_client_config()?
        } else {
            let mut roots = rustls::RootCertStore::empty();
            roots.add(peer.cert.clone().into())?;
            let mut cfg = quinn::ClientConfig::with_root_certificates(Arc::new(roots))?;
            cfg.transport_config(transport());
            cfg
        };
        let (conn, bind) = super::paths::race(&self.ep, cfg, &peer.addrs, history).await?;
        let mut link = self.identify(conn, Some(manual)).await?;
        if link.id != peer.id {
            return Err("unexpected identity".into());
        }
        link.source = bind.or(link.source);
        Ok(link)
    }
    pub async fn identify(&self, conn: Connection, mode: Option<bool>) -> Result<Link> {
        let initiator = mode.is_some();
        let (mut tx, mut rx) = if initiator {
            conn.open_bi().await?
        } else {
            conn.accept_bi().await?
        };
        let mut binding = [0; 32];
        conn.export_keying_material(&mut binding, b"EXPORTER-Rikka-desktop-v1", b"")
            .map_err(|_| "no TLS binding")?;
        let mut flag = [0u8];
        if let Some(manual) = mode {
            tx.write_all(&[manual as u8]).await?;
        } else {
            rx.read_exact(&mut flag).await?;
        }
        let manual = mode.unwrap_or(flag[0] == 1);
        let proof = |role: bool, name: &str| {
            let mut data = b"rikka/identity/v1".to_vec();
            data.extend(binding);
            data.extend([role as u8, manual as u8]);
            data.extend(name.as_bytes());
            data
        };
        let mut hello = Vec::from(self.key.public_key().as_ref());
        hello.extend(self.key.sign(&proof(initiator, &self.name)).as_ref());
        hello.push(self.name.len().try_into()?);
        hello.extend(self.name.as_bytes());
        tx.write_all(&hello).await?;
        let mut header = [0; 97];
        rx.read_exact(&mut header).await?;
        let mut bytes = vec![0; header[96] as usize];
        rx.read_exact(&mut bytes).await?;
        let name = String::from_utf8(bytes)?;
        let id = hex::encode(&header[..32]);
        if id == self.id || name.is_empty() || name != clean(&name) || flag[0] > 1 {
            return Err("invalid peer".into());
        }
        signature::UnparsedPublicKey::new(&signature::ED25519, &header[..32])
            .verify(&proof(!initiator, &name), &header[32..96])
            .map_err(|_| "signature mismatch")?;
        let mut digits = [0; 4];
        let context = if initiator {
            format!("{}{}", self.id, id)
        } else {
            format!("{}{}", id, self.id)
        };
        conn.export_keying_material(
            &mut digits,
            b"EXPORTER-Rikka-confirm-v1",
            context.as_bytes(),
        )
        .map_err(|_| "no code")?;
        Ok(Link {
            source: super::paths::source(&conn),
            id,
            name,
            conn,
            manual,
            tx,
            rx,
            code: format!("{:06}", u32::from_be_bytes(digits) % 1_000_000),
        })
    }
}
impl Peer {
    pub fn parse(info: &ResolvedService) -> Option<Self> {
        let prop = |k: &str| info.get_property_val_str(k);
        let id = prop("id")?.to_owned();
        let name = clean(prop("name")?);
        let protocol_version: u32 = prop("v")?.parse().ok()?;
        if protocol_version == 0 || id.len() != 64 || hex::decode(&id).is_err() || name.is_empty() {
            return None;
        }
        let app_version = prop("app").map(clean).filter(|s| !s.is_empty());
        let cert = STANDARD
            .decode(
                (0..6)
                    .map_while(|i| prop(&format!("c{i}")))
                    .collect::<String>(),
            )
            .unwrap_or_default();
        let mut addrs: Vec<_> = info
            .get_addresses_v4()
            .into_iter()
            .filter(|ip| ip.is_private() || ip.is_link_local() || is_cgnat_or_vpn(*ip))
            .map(|ip| SocketAddr::from((ip, info.port)))
            .collect();
        let mut v6_addrs: Vec<_> = info
            .get_addresses()
            .iter()
            .filter_map(|ip| match ip.to_ip_addr() {
                std::net::IpAddr::V6(v6) if is_routable_lan_v6(v6) => {
                    Some(SocketAddr::from((v6, info.port)))
                }
                _ => None,
            })
            .collect();
        addrs.sort();
        v6_addrs.sort();
        addrs.extend(v6_addrs);
        addrs.truncate(8);
        if protocol_version == PROTOCOL_VERSION && (addrs.is_empty() || cert.is_empty()) {
            return None;
        }
        Some(Self {
            id,
            name,
            os: prop("os").unwrap_or_default().to_owned(),
            protocol_version,
            app_version,
            service: info.fullname.clone(),
            cert,
            addrs,
        })
    }
}
impl Link {
    pub async fn approve(mut self, local: tokio::sync::oneshot::Receiver<()>) -> Result<()> {
        let send = async {
            local.await?;
            self.tx.write_all(b"Y").await?;
            Ok::<_, crate::Error>(())
        };
        let receive = async {
            let mut answer = [0];
            self.rx.read_exact(&mut answer).await?;
            if answer != *b"Y" {
                return Err("declined".into());
            }
            Ok::<_, crate::Error>(())
        };
        tokio::try_join!(send, receive)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_connect_target_and_cgnat_checks() {
        assert_eq!(
            parse_connect_target("192.168.1.10"),
            Some(("192.168.1.10".into(), DEFAULT_PORT))
        );
        assert_eq!(
            parse_connect_target("100.64.1.2:25000"),
            Some(("100.64.1.2".into(), 25000))
        );
        assert_eq!(
            parse_connect_target("my-mac.local"),
            Some(("my-mac.local".into(), DEFAULT_PORT))
        );
        assert_eq!(
            parse_connect_target("[fe80::1]:24810"),
            Some(("fe80::1".into(), 24810))
        );
        assert_eq!(parse_connect_target(""), None);
        assert_eq!(parse_connect_target("bad host"), None);
        assert_eq!(parse_connect_target("192.168.1.1:0"), None);

        assert!(is_cgnat_or_vpn(std::net::Ipv4Addr::new(100, 64, 0, 1)));
        assert!(is_cgnat_or_vpn(std::net::Ipv4Addr::new(100, 127, 255, 254)));
        assert!(!is_cgnat_or_vpn(std::net::Ipv4Addr::new(100, 128, 0, 1)));
        assert!(!is_cgnat_or_vpn(std::net::Ipv4Addr::new(8, 8, 8, 8)));

        assert!(is_routable_lan_v6("fd7a:115c:a1e0::1".parse().unwrap()));
        assert!(!is_routable_lan_v6("fe80::1".parse().unwrap()));
        assert!(!is_routable_lan_v6("::1".parse().unwrap()));
    }

    #[tokio::test]
    async fn dial_direct_supports_ipv6_loopback_on_dual_stack_endpoint() -> Result<()> {
        let rng = ring::rand::SystemRandom::new();
        let a_pkcs8 = Ed25519KeyPair::generate_pkcs8(&rng).map_err(|_| "gen a")?;
        let b_pkcs8 = Ed25519KeyPair::generate_pkcs8(&rng).map_err(|_| "gen b")?;
        let a_key = Ed25519KeyPair::from_pkcs8(a_pkcs8.as_ref()).map_err(|_| "key a")?;
        let b_key = Ed25519KeyPair::from_pkcs8(b_pkcs8.as_ref()).map_err(|_| "key b")?;
        let a = Local::new("Alpha".into(), a_key)?;
        let b = Local::new("Beta".into(), b_key)?;
        if !b.ep.local_addr()?.is_ipv6() {
            return Ok(());
        }
        let addr = SocketAddr::from((std::net::Ipv6Addr::LOCALHOST, b.ep.local_addr()?.port()));
        let accept = async {
            let incoming = b.ep.accept().await.ok_or("closed")?;
            b.identify(incoming.await?, None).await
        };
        let (dialed, accepted) = tokio::try_join!(a.dial_direct(addr, None, true), accept)?;
        assert_eq!(dialed.id, b.id);
        assert_eq!(accepted.id, a.id);
        assert_eq!(dialed.code, accepted.code);
        Ok(())
    }

    #[tokio::test]
    async fn dial_direct_authenticates_peer_without_pre_shared_tls_cert() -> Result<()> {
        let rng = ring::rand::SystemRandom::new();
        let a_pkcs8 = Ed25519KeyPair::generate_pkcs8(&rng).map_err(|_| "gen a")?;
        let b_pkcs8 = Ed25519KeyPair::generate_pkcs8(&rng).map_err(|_| "gen b")?;
        let a_key = Ed25519KeyPair::from_pkcs8(a_pkcs8.as_ref()).map_err(|_| "key a")?;
        let b_key = Ed25519KeyPair::from_pkcs8(b_pkcs8.as_ref()).map_err(|_| "key b")?;
        let a = Local::new("Alpha".into(), a_key)?;
        let b = Local::new("Beta".into(), b_key)?;
        let addr = SocketAddr::from(([127, 0, 0, 1], b.ep.local_addr()?.port()));
        let accept = async {
            let incoming = b.ep.accept().await.ok_or("closed")?;
            b.identify(incoming.await?, None).await
        };
        let (dialed, accepted) = tokio::try_join!(a.dial_direct(addr, None, true), accept)?;
        assert_eq!(dialed.id, b.id);
        assert_eq!(accepted.id, a.id);
        assert_eq!(dialed.code, accepted.code);
        Ok(())
    }
}
