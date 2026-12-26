//! Wake-on-LAN (WoL) magic packet builder, OS ARP MAC lookup, and LAN broadcast sender.
use std::net::{Ipv4Addr, SocketAddrV4, UdpSocket};

/// Build a standard 102-byte IEEE Wake-on-LAN magic packet:
/// 6 bytes of `0xFF` followed by 16 repetitions of the target 6-byte MAC address.
pub(super) fn magic_packet(mac: [u8; 6]) -> [u8; 102] {
    let mut buf = [0u8; 102];
    buf[..6].fill(0xff);
    for chunk in buf[6..].as_chunks_mut::<6>().0 {
        chunk.copy_from_slice(&mac);
    }
    buf
}

/// Format a 6-byte MAC address as lowercase colon-separated hex (`aa:bb:cc:dd:ee:ff`).
pub(super) fn format_mac(mac: [u8; 6]) -> String {
    format!(
        "{:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}",
        mac[0], mac[1], mac[2], mac[3], mac[4], mac[5]
    )
}

/// Parse a unicast non-zero MAC address (`aa:bb:cc:dd:ee:ff`, `aa-bb-cc-dd-ee-ff`,
/// or macOS `arp -n` single-digit octets like `a:0:1:2:3:4`).
pub(super) fn parse_mac(raw: &str) -> Option<[u8; 6]> {
    let sep = if raw.contains(':') {
        ':'
    } else if raw.contains('-') {
        '-'
    } else {
        return None;
    };
    let mut parts = raw.trim().split(sep);
    let mut mac = [0u8; 6];
    for slot in &mut mac {
        let oct = parts.next()?;
        if oct.is_empty() || oct.len() > 2 {
            return None;
        }
        *slot = u8::from_str_radix(oct, 16).ok()?;
    }
    if parts.next().is_some() {
        return None;
    }
    // Reject all-zero, broadcast, and multicast addresses.
    if mac == [0; 6] || mac == [0xff; 6] || (mac[0] & 1) != 0 {
        return None;
    }
    Some(mac)
}

fn directed_broadcast(ip: Ipv4Addr, netmask: Ipv4Addr) -> Option<Ipv4Addr> {
    if ip.is_loopback() || ip.is_unspecified() || netmask.is_unspecified() {
        return None;
    }
    let bcast = Ipv4Addr::from(u32::from(ip) | !u32::from(netmask));
    (bcast != ip && bcast != Ipv4Addr::BROADCAST).then_some(bcast)
}

/// Broadcast a Wake-on-LAN magic packet over UDP port 9 on the global broadcast
/// address and every active private IPv4 interface's subnet broadcast address.
pub(super) fn send(mac: [u8; 6]) {
    let packet = magic_packet(mac);
    let sock = match UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)) {
        Ok(sock) => sock,
        Err(err) => {
            tracing::warn!(error = %err, "Wake-on-LAN socket bind failed");
            return;
        }
    };
    if let Err(err) = sock.set_broadcast(true) {
        tracing::warn!(error = %err, "Wake-on-LAN set_broadcast failed");
        return;
    }
    let mut sent = vec![Ipv4Addr::BROADCAST];
    let mut delivered = 0usize;
    match sock.send_to(&packet, SocketAddrV4::new(Ipv4Addr::BROADCAST, 9)) {
        Ok(_) => delivered += 1,
        Err(err) => {
            tracing::warn!(target = "255.255.255.255:9", error = %err, "Wake-on-LAN broadcast failed")
        }
    }
    if let Ok(ifaces) = if_addrs::get_if_addrs() {
        for iface in ifaces {
            let if_addrs::IfAddr::V4(v4) = iface.addr else {
                continue;
            };
            if !(v4.ip.is_private() || v4.ip.is_link_local()) {
                continue;
            }
            if let Some(bcast) = directed_broadcast(v4.ip, v4.netmask)
                && !sent.contains(&bcast)
            {
                sent.push(bcast);
                match sock.send_to(&packet, SocketAddrV4::new(bcast, 9)) {
                    Ok(_) => delivered += 1,
                    Err(err) => {
                        tracing::warn!(target = %bcast, error = %err, "Wake-on-LAN directed broadcast failed")
                    }
                }
            }
        }
    }
    if delivered > 0 {
        tracing::info!(
            mac = %format_mac(mac),
            targets = delivered,
            "sent Wake-on-LAN magic packet"
        );
    } else {
        tracing::warn!(mac = %format_mac(mac), "all Wake-on-LAN UDP broadcasts failed");
    }
}

#[cfg(any(target_os = "macos", test))]
fn parse_macos_arp(output: &str) -> Option<[u8; 6]> {
    // Example: "? (192.168.1.50) at a:1b:2c:3d:4e:5f on en0 ifscope [ethernet]"
    let after_at = output.split(" at ").nth(1)?;
    let token = after_at.split_whitespace().next()?;
    parse_mac(token)
}

#[cfg(any(target_os = "linux", test))]
fn parse_linux_arp(contents: &str, ip: Ipv4Addr) -> Option<[u8; 6]> {
    let target = ip.to_string();
    for line in contents.lines().skip(1) {
        let mut cols = line.split_whitespace();
        if cols.next() == Some(target.as_str()) {
            let mac = cols.nth(2)?;
            return parse_mac(mac);
        }
    }
    None
}

/// Look up the unicast MAC address for a recently reached LAN IPv4 peer from
/// the OS ARP table. Runs on a blocking worker thread, never on the actor loop.
pub(super) fn lookup_mac(ip: Ipv4Addr) -> Option<[u8; 6]> {
    if ip.is_loopback() || ip.is_unspecified() {
        return None;
    }
    #[cfg(target_os = "macos")]
    {
        let out = std::process::Command::new("/usr/sbin/arp")
            .args(["-n", &ip.to_string()])
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        parse_macos_arp(&String::from_utf8_lossy(&out.stdout))
    }
    #[cfg(target_os = "linux")]
    {
        let contents = std::fs::read_to_string("/proc/net/arp").ok()?;
        parse_linux_arp(&contents, ip)
    }
    #[cfg(windows)]
    {
        #[link(name = "iphlpapi")]
        unsafe extern "system" {
            fn SendARP(dest_ip: u32, src_ip: u32, mac_addr: *mut u8, phy_addr_len: *mut u32)
            -> u32;
        }
        let dest_ip = u32::from_ne_bytes(ip.octets());
        let mut mac = [0u8; 6];
        let mut len: u32 = 6;
        // SAFETY: `mac` is a 6-byte stack buffer matching `len == 6`.
        let status = unsafe { SendARP(dest_ip, 0, mac.as_mut_ptr(), &raw mut len) };
        if status == 0 && len == 6 {
            parse_mac(&format_mac(mac))
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn magic_packet_has_six_ff_bytes_and_sixteen_mac_copies() {
        let mac = [0x10, 0x22, 0x33, 0x44, 0x55, 0x66];
        let pkt = magic_packet(mac);
        assert_eq!(pkt.len(), 102);
        assert_eq!(&pkt[..6], &[0xff; 6]);
        for i in 0..16 {
            assert_eq!(&pkt[6 + i * 6..12 + i * 6], &mac);
        }
    }

    #[test]
    fn parse_mac_accepts_unicast_and_rejects_invalid_or_multicast() {
        assert_eq!(
            parse_mac("10:22:33:44:55:66"),
            Some([0x10, 0x22, 0x33, 0x44, 0x55, 0x66])
        );
        assert_eq!(
            parse_mac("a:0:1:2:3:4"),
            Some([0x0a, 0x00, 0x01, 0x02, 0x03, 0x04])
        );
        assert_eq!(
            parse_mac("10-22-33-44-55-66"),
            Some([0x10, 0x22, 0x33, 0x44, 0x55, 0x66])
        );
        assert_eq!(parse_mac("00:00:00:00:00:00"), None);
        assert_eq!(parse_mac("ff:ff:ff:ff:ff:ff"), None);
        assert_eq!(parse_mac("01:00:5e:00:00:fb"), None);
        assert_eq!(parse_mac("(incomplete)"), None);
    }

    #[test]
    fn parses_macos_and_linux_arp_tables() {
        let mac_out = "? (192.168.1.50) at a:1b:2c:3d:4e:5f on en0 ifscope [ethernet]\n";
        assert_eq!(
            parse_macos_arp(mac_out),
            Some([0x0a, 0x1b, 0x2c, 0x3d, 0x4e, 0x5f])
        );
        assert_eq!(
            parse_macos_arp("? (192.168.1.50) at (incomplete) on en0\n"),
            None
        );

        let linux_arp = "IP address HW type Flags HW address Mask Device\n\
                         192.168.1.50 0x1 0x2 10:22:33:44:55:66 * eth0\n";
        assert_eq!(
            parse_linux_arp(linux_arp, Ipv4Addr::new(192, 168, 1, 50)),
            Some([0x10, 0x22, 0x33, 0x44, 0x55, 0x66])
        );
        assert_eq!(
            parse_linux_arp(linux_arp, Ipv4Addr::new(192, 168, 1, 99)),
            None
        );
    }

    #[test]
    fn directed_broadcast_computes_subnet_broadcast() {
        assert_eq!(
            directed_broadcast(
                Ipv4Addr::new(192, 168, 1, 42),
                Ipv4Addr::new(255, 255, 255, 0)
            ),
            Some(Ipv4Addr::new(192, 168, 1, 255))
        );
        assert_eq!(
            directed_broadcast(Ipv4Addr::LOCALHOST, Ipv4Addr::new(255, 0, 0, 0)),
            None
        );
    }
}
