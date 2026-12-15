# Orvyn Desktop

A native Rust and NSH app for macOS and Windows. This build discovers nearby devices, pairs them and keeps a trusted QUIC connection open. Trusted peers can share mouse input in either direction. Orvyn checks Esc for emergency pause. Keyboard forwarding and physical monitor input switching are still planned. Use this build on both computers for display exchange.

## Pair two computers

1. Open Orvyn on both computers on the same private IPv4 LAN. Allow local network access on macOS and private network access on Windows if prompted.
2. Open Devices (设备). Select Pair (配对) beside the other computer on either screen.
3. Compare the six digits on both screens. Only if they match, click Codes match (验证码一致) on both computers within 90 seconds. Choose Cancel (取消) if you do not recognize the request.
4. Check that both devices appear as Connected (已连接). Quit and reopen one app. It should reconnect without a prompt. General offers optional launch at login. Closing the window leaves sharing running. Use the tray to quit.
5. To revoke access, open the ••• menu, select Unpair (解除配对) and confirm (确认解除). This removes local trust and closes the connection. The remote computer may retain a disconnected record. To pair again, initiate from the computer that removed the pairing.

If a device does not appear, choose Search again (重新搜索). Check that both apps are open, the network allows multicast DNS and direct UDP between devices, and that neither computer is on an isolated guest network. The app publishes its computer name, public identity and temporary certificate through mDNS on enabled interfaces. Use a trusted LAN.

## Implementation

The Rust session worker advertises and browses `_orvyn._udp.local.`. Each side signs a TLS exporter binding with its persistent Ed25519 key. First contact requires both confirmations. Reconnection verifies both saved identities. The smaller public key initiates automatic connections to prevent duplicate sessions. A new identity after a reset requires fresh approval. SQLite holds trusted public keys, topology and preferences. Windows protects the local signing key with user-scoped DPAPI. On macOS, Orvyn seals the signing key with AES-256-GCM. A separate random key lives in `~/Library/Application Support/dev.orvyn.desktop/orvyn.identity-key` with mode 0600 inside a 0700 directory. The app makes no Keychain requests. A copy of the database alone cannot recover the signing key. Anyone who can read both files can decrypt it. Protect backups of both files. Trust records and preferences remain readable in SQLite.

Existing plaintext SQLite identities migrate on first open. Migration preserves the public key. Missing keys or failed authentication stop startup to prevent silently replacing an existing identity. Restore the matching key and database together.

## Test the workspace

1. Only pair computers you trust with mouse input. Both sides must enable sharing. Allow Accessibility on the Mac. The app can reconnect after a restart.
2. Drag the remote group to an edge and release at the snap outline. Each computer maintains its own arrangement. Cross a blue segment, click, scroll and return. Test a partial overlap and check that the rest of the edge stays local. Each reachable peer needs a direct seam with a local display.
3. Test a second peer on another edge. Hiding a device suspends its input channel. Press Esc on either end to pause locally and stop the shared channel. Resume on the computer that paused.
4. Check Devices for QUIC round-trip time, smoothed variation between RTT samples (Δ), and the configured sending cap. These are transport estimates. Measure actual delivery separately. Fixed 500 Hz is the default. Auto backs off to 250 Hz on elevated delay, variation or packet loss, then returns to 500 Hz after three healthy samples. Rates above 1000 Hz are experimental.
5. Check connection recovery after sleep and display hotplug. The ≈ mark denotes an estimated backing resolution on scaled displays. The canvas uses OS pointer coordinates.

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

The Mac test build uses an ad hoc signature. The Windows test binary is unsigned. Rebuilding may require renewing Accessibility permission. The separate [pointer experiment](../pointer/README.md) has its own session and permissions.
