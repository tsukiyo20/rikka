# Orvyn Desktop

A native Rust and NSH app for macOS and Windows. This build discovers nearby devices, pairs them and keeps a trusted QUIC connection open. It does not read or control your mouse or keyboard. The display layout page is a local preview.

## Pair two computers

1. Open Orvyn on both computers on the same private IPv4 LAN. Allow local network access on macOS and private network access on Windows if prompted.
2. Open Devices (设备). Select Pair (配对) beside the other computer on either screen.
3. Compare the six digits on both screens. Only if they match, click Codes match (验证码一致) on both computers within 90 seconds. Choose Cancel (取消) if you do not recognize the request.
4. Check that both devices appear as Connected (已连接). Quit and reopen one app. It should reconnect without a prompt. No login item is installed.
5. To revoke access, select Unpair (解除配对) and confirm (确认解除). This removes local trust and closes the connection. The remote computer may retain a disconnected record. To pair again, initiate from the computer that removed the pairing.

If a device does not appear, choose Search again (重新搜索). Check that both apps are open, the network allows multicast DNS and direct UDP between devices, and that neither computer is on an isolated guest network. The app publishes its computer name, public identity and temporary certificate through mDNS on enabled interfaces. Use a trusted LAN.

## Implementation

The Rust session worker advertises and browses `_orvyn._udp.local.`. Each side signs a TLS exporter binding with its persistent Ed25519 key. First contact requires both confirmations. Reconnection verifies both saved identities. The smaller public key initiates automatic connections to prevent duplicate sessions. A new identity after a reset requires fresh approval. Keys and the trust list are stored together in macOS Keychain or protected with user-scoped Windows DPAPI.

The app runs without a JavaScript runtime. From the repository root:

```sh
cargo run --locked --release -p nsh-app-orvyn
cargo test --locked -p nsh-app-orvyn -p orvyn-session
cargo test --locked -p orvyn-session mdns -- --ignored
```

The last test starts two temporary identities and uses real multicast on a private network. It checks discovery, pairing, reconnection and revocation without reading or changing the system trust store.

To build the Apple Silicon app and Windows x64 ZIP on macOS, install the Rust GNU Windows target and MinGW tools, then run:

```sh
apps/desktop/package-mac.sh "$PWD/target/packages"
```

The Mac test build uses an ad hoc signature. The Windows test binary is unsigned. Rebuilding may prompt for Keychain access again. The separate [pointer experiment](../pointer/README.md) has its own session and permissions.
