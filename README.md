<div align="center">
  <img src="apps/desktop/Rikka.svg" width="88" height="88" alt="Rikka logo">
  <h1>Rikka</h1>
  <p><strong>One mouse and keyboard for your Mac and Windows PC.</strong><br>
  Move the pointer past the edge of one screen and type on the other computer. Move back when you’re done. Either computer can take the lead.</p>

  <p>
    <a href="https://github.com/tsukiyolab/rikka/releases/latest"><img src="https://img.shields.io/github/v/release/tsukiyolab/rikka?style=flat-square&color=007aff" alt="Latest release"></a>
    <a href="LICENSE"><img src="https://img.shields.io/badge/license-GPL--3.0-green?style=flat-square" alt="GPL-3.0"></a>
    <a href="DEVELOPMENT.md"><img src="https://img.shields.io/badge/Rust-Edition%202024-orange?style=flat-square" alt="Rust Edition 2024"></a>
    <a href="#get-started"><img src="https://img.shields.io/badge/platform-macOS%20%7C%20Windows%20x64-lightgrey?style=flat-square" alt="Platforms: macOS and Windows x64"></a>
  </p>

  <p>
    <strong>English</strong> · <a href="README.zh-CN.md">简体中文</a>
    &nbsp;|&nbsp;
    <a href="https://github.com/tsukiyolab/rikka/releases">Download</a> ·
    <a href="docs/start.md">Quick Start</a> ·
    <a href="docs/privacy.md">Privacy</a>
  </p>
</div>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/workspace-dark.png">
  <img src="docs/media/workspace.png" alt="Rikka Workspace with a Mac and Windows PC side by side. The blue edge shows where the pointer can cross.">
</picture>

## 30-second tour

https://github.com/user-attachments/assets/52fd1cab-8134-41d2-a166-158b50acaee6

*The 30-second tour uses the native app with sample devices and animated examples of input and file sharing.*

## What you can do

- **Keep both computers in reach.** Arrange the displays to match your desk. Pair a third computer directly with the one holding your keyboard to move across all three.
- **Smooth, high-rate pointer crossing.** Adaptive polling up to **1000 Hz** (plus experimental **2000 / 4000 / 8000 Hz** modes for high-polling gaming mice) with overshoot-preserving edge transitions.
- **Copy on one, paste on the other.** Share text, formatted notes, images, files and folders. With compatible versions on both devices, file contents transfer on demand. Clipboard sharing is on by default for new pairings and adjustable per device in **Sharing**.
- **Send a folder without a shared drive.** Drop files or folders on a device card, or drag them across a shared screen edge. Choose whether to confirm incoming transfers per device.
- **Bring back a familiar desk.** Save named workspace layouts and remember local window positions. Trigger a layout when a device connects, a display arrangement changes, or an app comes to the foreground.
- **Switch a shared monitor.** On compatible DDC/CI hardware, link the monitor’s inputs to your computers and grant permission on both sides. Changing a layout alone leaves the hardware input untouched.
- **Choose who controls what.** Allow control in either direction independently. Pause input from the tray while files keep moving, or pause all sharing without losing your pairings.

## Native & private by design

- **Pure Rust, native UI — no Electron.** Built with Rust and Native Shell (NSH) for a small footprint and instant startup — the universal macOS app bundle (Apple silicon + Intel) is **~36 MB**, with **~31 MB** memory footprint and **~0% CPU** at idle on macOS (Apple M4), and **~20+ MB** at idle on Windows.
- **Direct encrypted LAN links.** Discovers nearby computers over mDNS on your private network. Pair once by comparing six digits; paired devices reconnect directly over encrypted QUIC without a Rikka account or cloud relay.
- **OS-backed key protection.** Local identity keys are protected with DPAPI on Windows and a dedicated local key file on macOS. See [Privacy and permissions](docs/privacy.md) for full details.
- **5 built-in interface languages.** English, 简体中文, 繁體中文, 日本語, and 한국어 (switchable in **General → Language**).

## Why Rikka?

| | Rikka | Traditional Client/Server KVM | Minimal P2P KVM |
| --- | --- | --- | --- |
| **Architecture** | Peer-to-peer (either computer can lead) | Fixed Server / Client | Peer-to-peer |
| **UI & Footprint** | Pure Rust + native UI (~31 MB idle RAM) | Qt C++ | GTK / CLI |
| **Gaming Mouse Polling** | Adaptive 1000 Hz + 2000–8000 Hz modes | Standard OS rate | Standard OS rate |
| **Shared Monitor DDC/CI** | Built-in input switching & quick bar | — | — |
| **File / Folder Transfer** | Built-in File Drop Island + folder sync | — | — |
| **Transport & Pairing** | Direct QUIC + 6-digit Ed25519 SAS | TLS / manual IP | UDP / DTLS |

## Get started

| Platform | [Download from Releases](https://github.com/tsukiyolab/rikka/releases) |
| --- | --- |
| macOS · Apple silicon and Intel | Open the universal DMG and drag Rikka into Applications. Allow Accessibility for input control. |
| Windows x64 *(ARM64 untested)* | Run the MSI for a per-user install, or extract the entire portable ZIP into its own folder. |

> [!NOTE]
> **First-launch security prompts (unsigned builds):**
> - **macOS:** If Gatekeeper says Rikka cannot be opened or is damaged because it is not notarized, drag Rikka into **Applications** and run:
>   ```sh
>   xattr -cr /Applications/Rikka.app
>   ```
> - **Windows:** Because the MSI and portable binaries are not Authenticode-signed yet, Windows SmartScreen may show *"Windows protected your PC"*. Click **More info → Run anyway** (and allow Private Network access if Windows Firewall prompts).
>
> Use matching versions on both computers. To receive pre-releases in-app, select **General → Update channel → Beta** on each computer.

1. Open Rikka on both computers on the same private network.
2. In **Devices**, select **Pair**. Confirm **Codes Match** on both screens only if the six digits agree.
3. In **Workspace**, drag the computers together. Move the pointer through the blue edge, click a text field, and start typing.

## Roadmap

- [ ] Linux desktop support (Wayland & X11)
- [ ] Graduate continuous cross-screen file drag-and-drop from experimental to stable
- [ ] Tune 2000–8000 Hz ultra-high polling rate delivery across Wi-Fi and wired LANs
- [x] Manual IP / cross-subnet & VPN pairing for networks where mDNS discovery is restricted
- [ ] Expanded workspace automation triggers and multi-device topology presets

## Documentation & community

- **Users:** [Quick start & troubleshooting](docs/start.md) · [Detailed feature guide](apps/desktop/README.md) · [Privacy & permissions](docs/privacy.md) · [Changelog](CHANGELOG.md)
- **Security:** [Report a vulnerability](SECURITY.md)
- **Contributors:** [Contributing guide](CONTRIBUTING.md) · [Build & architecture](DEVELOPMENT.md) · [Release guide](apps/desktop/release/README.md)

Built in Rust with NSH. Licensed under [GPL-3.0-only](LICENSE).
