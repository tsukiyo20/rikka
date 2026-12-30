<div align="center">
  <img src="apps/desktop/Rikka.svg" width="88" height="88" alt="Rikka logo">
  <h1>Rikka</h1>
  <p><strong>Many computers. One seamless desk.</strong><br>
  Peer-to-peer keyboard, mouse, clipboard, file drag-and-drop, zero-driver LAN audio forwarding, shared monitor switching, and Rikka Island across macOS and Windows.<br>
  Free &amp; open source · Encrypted LAN (QUIC) · 100% Rust Native UI · No account required</p>

  <p>
    <a href="https://github.com/tsukiyolab/rikka/releases/latest"><img src="https://img.shields.io/github/v/release/tsukiyolab/rikka?style=flat&logo=github&logoColor=white&labelColor=24292f&color=0969da" alt="Latest release"></a>
    <a href="DEVELOPMENT.md"><img src="docs/media/badges/rust.svg" alt="Rust Edition 2024"></a>
    <a href="https://nsh.dev/"><img src="docs/media/badges/nsh.svg" alt="NSH Native UI"></a>
    <a href="#get-started"><img src="docs/media/badges/macos.svg" alt="macOS"></a>
    <a href="#get-started"><img src="docs/media/badges/windows.svg" alt="Windows x64"></a>
    <a href="LICENSE"><img src="docs/media/badges/license.svg" alt="GPL-3.0-only"></a>
  </p>

  <p>
    <strong>English</strong> · <a href="README.zh-CN.md">简体中文</a>
    &nbsp;|&nbsp;
    <a href="https://rikka.tsukiyooo.com/">Website</a> ·
    <strong><a href="https://rikka.tsukiyooo.com/download/Rikka.dmg">Download for Mac</a></strong> ·
    <strong><a href="https://rikka.tsukiyooo.com/download/Rikka.msi">Download for Windows</a></strong> ·
    <a href="https://rikka.tsukiyooo.com/guide/">User Guide</a> ·
    <a href="https://rikka.tsukiyooo.com/privacy/">Privacy</a>
  </p>
</div>

<p align="center">
  <a href="https://rikka.tsukiyooo.com/#demo">Try the interactive demo</a>　·　
  <a href="#installation-and-first-launch-warnings">First-launch help</a>　·　<a href="https://github.com/tsukiyolab/rikka/releases/latest">GitHub Releases</a>
</p>

https://github.com/user-attachments/assets/93f48941-886b-4676-b7a7-392930e31b1b

> **First time?** Open Rikka on both computers, confirm the 6-digit pairing code in **Devices**, and glide your cursor across the blue seam in **Workspace**. [Quick start guide →](https://rikka.tsukiyooo.com/guide/#pair)

> [!IMPORTANT]
> **Please stick to Stable releases unless you have a specific reason to test.**
> Do not download Beta builds or switch to the **Beta** update channel for daily use. The author uses Rikka on their own desk during development; running a second local test instance causes single-instance/system-hook state conflicts, so the author publishes Beta releases to self-update and test directly in a single-Rikka environment. As a result, **Beta builds do not guarantee baseline stability** and may contain unfinished or breaking changes.

---

## Everything Rikka Does at a Glance

| Pillar | Capabilities |
| :--- | :--- |
| **Input & Control** | • Peer-to-peer keyboard, mouse &amp; MacBook trackpad gesture forwarding across **2 to N** Macs and Windows PCs<br>• Adaptive **125–1000 Hz** polling (plus experimental **2000–8000 Hz**), Game Mode (relative pointer), Ctrl↔Cmd &amp; custom key remaps<br>• Jump computers by global shortcut, lock pointer in full-screen apps, **Sync Lock All**, and **Wake-on-LAN** |
| **Rikka Island (Dynamic Island)** | • Floating obsidian capsule with organic spring morphing and zero permanent close-button clutter<br>• **Temporary File Shelf**: zero-copy stash for local files with real image thumbnails &amp; file-type cards — drag straight into any app or send to any online computer<br>• **Live Activities**: real-time file transfer progress, live audio forwarding indicator, remote **Now Playing** song/video title, artwork &amp; Play/Pause, plus one-click Audio / Screen / Lock / Pause quick controls |
| **Zero-Driver LAN Audio** | • Stream system sound between Macs and PCs **without installing virtual audio drivers** (macOS CoreAudio Process Tap + Windows WASAPI Loopback)<br>• Dual codec modes: pure-Rust **Opus (~128 kbps)** for Wi-Fi and **Lossless 48 kHz PCM** for wired LAN<br>• Independent **per-device audio routing** for single-headphone or multi-headphone desks, with built-in hearing-safety soft limiter |
| **Files &amp; Clipboard** | • **Cross-screen edge drag-and-drop**: files ≤ 50 MB stage ahead of time so you can drop straight into chat apps or browsers; larger files transfer on demand<br>• **Shared Clipboard**: instant text, screenshots, and file batches (up to 1,024 items / 256 MiB) fetched on paste<br>• Direct peer send &amp; receive confirmation controls |
| **Shared Monitor &amp; Workspaces** | • **Single-Monitor Switching**: link 2–4 computers wired to one monitor, switch DDC/CI inputs and hand off mouse &amp; keyboard together via one shortcut<br>• Auto-forward input when no local display is visible (great for standard monitors without a built-in USB switch)<br>• Save &amp; restore display layouts, window positions, and automatic workspace rules |
| **Native, Private &amp; Scriptable** | • Pure **Rust + [NSH](https://nsh.dev/)** native UI (no Electron/WebView), localized in **5 languages** (EN / 简体中文 / 繁體中文 / 日本語 / 한국어)<br>• Direct **encrypted QUIC** over your LAN — zero cloud relay, zero accounts, DPAPI / local key storage<br>• Opt-in **`rikka` CLI** for Raycast, Stream Deck, Apple Shortcuts, and shell automation |

---

## Visual Workspace &amp; Shared Monitor Switching

<p align="center">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/workspace-dark.png">
  <img width="680" src="docs/media/workspace.png" alt="Rikka Workspace with a Mac and Windows PC side by side. The blue edge shows where the pointer can cross.">
</picture>
</p>

- **Arrange your desk visually:** Drag computers together in **Workspace**. The **blue seam** marks where your pointer and files cross seamlessly.
- **One monitor, multiple computers:** Link each computer's input port right from the Workspace **Shared monitor switching** card, assign a shortcut, and switch both display signal and keyboard/mouse control in one keystroke.
- **Desk Audio Hub:** Route any computer's system sound to your main headphones (or split across multiple headphones) right from Workspace — zero drivers, synced across every device.

---

## Three Ways to Move Files

[Try copy &amp; paste](https://rikka.tsukiyooo.com/?demo=clipboard#demo) · [Try dragging a file](https://rikka.tsukiyooo.com/?demo=files#demo)

| When you want to… | Use | How it works |
| :--- | :--- | :--- |
| Paste a screenshot, snippet, or small file | **Shared Clipboard** | Copy on one computer and paste on another; file contents stream on demand |
| Drop directly into a chat box, browser, or folder | **Cross-screen Edge Drag** | Drag past the blue screen edge; files ≤ 50 MB pre-stage automatically for direct drops |
| Park files across windows or send to any device | **Rikka Island &amp; Shelf** | Press `⌃⌥⇧F` / `Ctrl+Alt+Shift+F` to stash files as thumbnail cards or drop directly onto a device |

---

## Performance &amp; Privacy

- **High-refresh input:** Adaptive 125–1000 Hz polling backs off smoothly under Wi-Fi congestion and ramps back up as links recover, with optional 2000–8000 Hz caps for high-polling mice.
- **Smart multi-path selection:** Automatically prefers the lowest-latency, lowest-loss path when both Ethernet and Wi-Fi are connected.
- **LAN-only encrypted trust mesh:** Discover peers over local mDNS (or **Connect by IP** on restricted networks), verify 6 digits once, and introduce trusted devices with one click. Explore [transport simulation](tools/rikka-lab/README.md) and [LAN benchmarks](tools/rikka-link/README.md).

---

## Get Started

| Platform | Installation |
| :--- | :--- |
| **macOS** (Apple silicon &amp; Intel) | [Download universal DMG](https://rikka.tsukiyooo.com/download/Rikka.dmg) and drag Rikka into Applications |
| **Windows x64** | [Download MSI installer](https://rikka.tsukiyooo.com/download/Rikka.msi) or extract the portable ZIP from [GitHub Releases](https://github.com/tsukiyolab/rikka/releases/latest) |

### Installation and First-Launch Warnings

Download Rikka only from the [official website](https://rikka.tsukiyooo.com/) or [GitHub Releases](https://github.com/tsukiyolab/rikka/releases/latest) and verify SHA-256 digests under release Assets if desired.

- **macOS:** Rikka is not yet Apple-notarized. After dragging to Applications, if macOS blocks the first launch, open **System Settings → Privacy &amp; Security** and click [Open Anyway](https://support.apple.com/en-us/102445), or clear the download quarantine flag in Terminal:
  ```sh
  xattr -d com.apple.quarantine /Applications/Rikka.app
  ```
- **Windows:** Builds are currently unsigned. On [SmartScreen](https://learn.microsoft.com/windows/apps/package-and-deploy/publish-first-app), click **More info → Run anyway** after verifying the source. Allow Windows Firewall only on trusted private networks.

### Quick 3-Step Setup

1. **Open Rikka** on computers on the same trusted LAN (on macOS, grant Accessibility when prompted).
2. **Pair once** in **Devices → Pair** by confirming the 6-digit code (or use **Connect by IP** if mDNS is blocked).
3. **Arrange screens** in **Workspace** and glide across the blue seam. To try upcoming features early, switch **General → Update channel → Beta**.

---

## Roadmap

- [x] Zero-driver LAN audio forwarding (Opus &amp; Lossless PCM, multi-headphone per-device routing)
- [x] Rikka Island redesign with Temporary File Shelf, thumbnail cards, Live Activities &amp; remote Now Playing
- [x] Single-monitor multi-host switching (2–4 computers) with automatic input handoff
- [x] Opt-in local CLI (`rikka`) for automation tools
- [x] Connect by IP for networks where mDNS is restricted
- [ ] Linux desktop support (Wayland &amp; X11)
- [ ] Tune 2000–8000 Hz ultra-high polling delivery across Wi-Fi and wired LANs

---

## Documentation &amp; Community

- **Users:** [Quick start &amp; troubleshooting](docs/start.md) · [Detailed feature guide](apps/desktop/README.md) · [Privacy &amp; permissions](docs/privacy.md) · [Changelog](CHANGELOG.md)
- **Feedback:** [Report a bug](https://github.com/tsukiyolab/rikka/issues/new?template=bug_report.yml) · [Request a feature](https://github.com/tsukiyolab/rikka/issues/new?template=feature_request.yml) · [Share monitor compatibility](https://github.com/tsukiyolab/rikka/issues/new?template=monitor.yml)
- **Security &amp; Contributors:** [Security policy](SECURITY.md) · [Contributing guide](CONTRIBUTING.md) · [Build &amp; architecture](DEVELOPMENT.md)

Built in Rust with [NSH](https://nsh.dev/). Licensed under [GPL-3.0-only](LICENSE).
