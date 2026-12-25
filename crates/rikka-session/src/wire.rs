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
    pub source: Option<std::net::Ipv4Addr>,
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
        .datagram_send_buffer_size(1024)
        .datagram_receive_buffer_size(Some(4096));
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
            Endpoint::server(cfg, ([0, 0, 0, 0], 0).into())?
        } else {
            Endpoint::server(cfg.clone(), ([0, 0, 0, 0], DEFAULT_PORT).into())
                .or_else(|_| Endpoint::server(cfg, ([0, 0, 0, 0], 0).into()))?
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
    pub async fn dial_ranked(
        &self,
        peer: &Peer,
        manual: bool,
        history: super::paths::History,
    ) -> Result<Link> {
        let mut roots = rustls::RootCertStore::empty();
        roots.add(peer.cert.clone().into())?;
        let mut cfg = quinn::ClientConfig::with_root_certificates(Arc::new(roots))?;
        cfg.transport_config(transport());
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
            .filter(|ip| ip.is_private() || ip.is_link_local())
            .map(|ip| SocketAddr::from((ip, info.port)))
            .collect();
        addrs.sort();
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
