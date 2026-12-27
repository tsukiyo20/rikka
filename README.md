<div align="center">
  <img src="apps/desktop/Rikka.svg" width="88" height="88" alt="Rikka logo">
  <h1>Rikka</h1>
  <p><strong>Many computers. One workspace.</strong><br>
  Share a keyboard, mouse and clipboard across Macs and Windows PCs. Move files, switch monitor inputs and restore window layouts.<br>
  Free and open source · Encrypted LAN · No account required</p>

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

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/desk-dark.webp">
  <img src="docs/media/desk-light.webp" alt="Illustration of two Macs and a Windows PC sharing a desk">
</picture>

<p align="center">
  <a href="https://rikka.tsukiyooo.com/#demo">Try the interactive demo</a>　·　
  <a href="#installation-and-first-launch-warnings">First-launch help</a>　·　<a href="https://github.com/tsukiyolab/rikka/releases/latest">GitHub downloads</a>
</p>

https://github.com/user-attachments/assets/93f48941-886b-4676-b7a7-392930e31b1b

**First time?** Open Rikka on both computers, compare the pairing codes in Devices and move your pointer across the blue edge in Workspace. [Try your first crossing](https://rikka.tsukiyooo.com/guide/#pair)

## Work across the computers on your desk

Each computer runs its own apps and can keep its own screen. You only need a compatible shared monitor if you want to switch its physical input.

- **Move your pointer to switch computers.** Your keyboard follows across the screen edge. Rikka’s peer-to-peer software KVM lets any computer take the lead. Pair each computer directly with the one your keyboard is plugged into.
- **Move work between apps.** Take a screenshot on your Mac and paste it into a Windows document. When your footage is ready, drop the project folder on the File Drop Island to send it to your editing computer.
- **Put both monitors to work.** Start with one screen each for your Mac and PC. When it’s time to edit, switch monitor inputs and apply your Editing workspace from the Mac. Both screens now show the Mac, with the preview and timeline back in their saved positions.

<details>
<summary>Can I keep using the keyboard and mouse plugged into my PC when both screens show my Mac?</summary>

Yes. In Workspace on the PC, select your Mac under **Forward when no screen is visible**. Keep both computers connected with mouse and keyboard sharing enabled. The PC must still detect the displays, and their assignments in Rikka must match their actual inputs.

Input switching requires compatible DDC/CI monitors, mapped ports and permission on both computers. A monitor with a built-in hardware KVM may also switch the USB devices. [See setup instructions](apps/desktop/README.md#forward-input-when-all-local-displays-show-other-computers)

</details>

## Arrange your desk

<p align="center">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/workspace-dark.png">
  <img width="680" src="docs/media/workspace.png" alt="Rikka Workspace with a Mac and Windows PC side by side. The blue edge shows where the pointer can cross.">
</picture>
</p>

Drag the computers together in Workspace. **A blue seam marks where the pointer can cross.** Displays attached to the same computer move as a group. Use the operating system’s display settings to arrange them within that group.

### Save and switch workspaces

Use the workspace name menu to save layouts for writing, editing or other tasks. Each can remember the positions of open windows on this computer. Set a rule to apply a preset when a laptop reconnects, a display arrangement returns or an app comes to the foreground.

**Applying a layout alone keeps the current monitor inputs.** To move a display to another computer, choose **Switch inputs and apply layout** and confirm the changes. Input switching, window restoration and scene automation are in beta. [Try switching monitor inputs](https://rikka.tsukiyooo.com/#displays)

### Three ways to move files

[Try copy and paste](https://rikka.tsukiyooo.com/?demo=clipboard#demo) · [Try dragging a file](https://rikka.tsukiyooo.com/?demo=files#demo)

| When you want to… | Use | How it works |
| --- | --- | --- |
| Insert a screenshot, formatted text or a small file | Shared clipboard | Copy here and paste there. Compatible versions fetch file contents on demand |
| Hand off a project folder | File Drop Island or device card | Drop files or folders onto the destination and confirm if prompted |
| Drop directly into a folder or app | Cross-screen drag and drop | Drag to the shared edge and follow the destination prompt. Continuous dragging is experimental |

Clipboard file transfers support up to 1,024 items and 256 MiB per batch. Use **File transfer** for larger projects.

A clipboard manager can request files before you paste. The receive confirmation setting covers direct sends and releases at the screen edge. Clipboard files and continuous drags skip that prompt. [Check file sharing permissions](https://rikka.tsukiyooo.com/privacy/#files)

<details>
<summary>Shortcuts, trackpad gestures, full-screen protection, sync lock and Wake-on-LAN</summary>

| When you want to… | Try this |
| --- | --- |
| Control a PC from your MacBook | Forward trackpad gestures to pinch or swipe on the other computer |
| Use a Windows keyboard on a Mac | Map Ctrl to Command or customize individual keys |
| Present or play in full screen | Lock the pointer to the current screen while an app is in full screen |
| Switch without reaching the edge | Assign a shortcut to change computers and press it again to return |
| Leave your desk | Choose **Lock All Devices** in the tray. Enable automatic sync on computers that should initiate locking. You can deny remote locking per paired computer in Sharing. Check any unconfirmed devices directly. |
| Wake another computer | Choose Wake in Devices on supported Wake-on-LAN setups |

</details>

## Native UI and input performance

- **Rust and [NSH](https://nsh.dev/)** power a native desktop interface without a WebView. Choose English, Simplified Chinese, Traditional Chinese, Japanese or Korean.
- **The default mouse sending cap is 500 Hz.** Movement past an edge carries over to the next screen. In Auto mode, Rikka switches between 125, 250, 500 and 1000 Hz, backing off when packets drop or latency rises and stepping back up as the connection recovers.
- **High polling rates.** Experimental 2000, 4000 and 8000 Hz settings control the sending cap. Actual delivery depends on the mouse, operating system and network.
- **Ethernet and Wi-Fi connected?** During pairing and reconnection, Rikka compares available paths using handshake time, round-trip time, loss and recent stability.

Explore the [transport simulation](tools/rikka-lab/README.md) and [LAN benchmark instructions](tools/rikka-link/README.md). Simulated results do not measure end-to-end input latency.

## Local connections and privacy

Rikka discovers nearby computers over mDNS. Compare six digits for a direct pairing. A computer paired with two others can also introduce them without another code check. Paired computers exchange input, clipboard contents and files directly over encrypted QUIC. No account or cloud relay is required.

**New pairings enable two-way input control and clipboard sharing by default.** Pair only with computers you trust. Adjust permissions per device in **Sharing**, or pause input from the tray while files keep moving.

Windows protects local identity keys with DPAPI. macOS uses a separate local key file. [Read about data and permissions](https://rikka.tsukiyooo.com/privacy/)

## Get started

| Platform | Installation |
| --- | --- |
| macOS · Apple silicon and Intel | [Get the universal DMG](https://rikka.tsukiyooo.com/download/Rikka.dmg) and drag Rikka into Applications |
| Windows x64 | [Get the MSI](https://rikka.tsukiyooo.com/download/Rikka.msi) or extract the entire portable ZIP from [GitHub Releases](https://github.com/tsukiyolab/rikka/releases/latest). ARM64 is untested |

### Installation and first-launch warnings

Download Rikka from the [official website](https://rikka.tsukiyooo.com/) or [GitHub Releases](https://github.com/tsukiyolab/rikka/releases/latest). Check the source and version before proceeding. You can compare the installer’s SHA-256 with the digest under Assets on the matching GitHub release.

**macOS** · Rikka is not yet notarized by Apple. Drag it into Applications and try opening it. If macOS cannot verify the developer, go to **System Settings → Privacy & Security**, find Rikka and select [Open Anyway](https://support.apple.com/en-us/102445).

If the download quarantine flag alone prevents launch, you can also remove that flag from Rikka in Terminal and reopen the app:

```sh
xattr -d com.apple.quarantine /Applications/Rikka.app
```

**Windows** · The installer and portable build are unsigned. If [SmartScreen](https://learn.microsoft.com/windows/apps/package-and-deploy/publish-first-app) shows “Windows protected your PC”, select **More info**, check the filename and source, then choose **Run anyway**. If Windows Firewall prompts you, allow access only on trusted private networks.

> If your system reports a damaged file or detects malware, stop the installation and download a fresh copy from an official source.

### Pair and switch computers

1. **Open Rikka.** Connect the computers to the same trusted local network. Different releases can connect if their protocols are compatible. Allow local network access and, on macOS, Accessibility.
2. **Pair once.** Choose **Devices → Pair**. Confirm on both computers only if all six digits match. Paired devices reconnect automatically. If discovery fails, try **Connect by IP**.
3. **Cross an edge.** Arrange the computers in **Workspace**. Move through the blue seam, click a text field, type a few words and move back.

To try prereleases, choose **General → Update channel → Beta** on each computer. [Installation and troubleshooting guide](https://rikka.tsukiyooo.com/guide/)

## Compatibility and feedback

Monitor switching and window restoration depend on your OS, hardware, docks and cables. [Check compatibility](https://rikka.tsukiyooo.com/compatibility/) · [Share your monitor results](https://github.com/tsukiyolab/rikka/issues/new?template=monitor.yml)

If something doesn’t work on your setup, please [open an issue](https://github.com/tsukiyolab/rikka/issues/new?template=bug_report.yml) with the OS and Rikka versions on both computers and steps to reproduce the problem. For display issues, include the monitor model and how it’s connected. We also welcome [pull requests](CONTRIBUTING.md) with fixes, tests or documentation improvements.

## Roadmap

- [ ] Linux desktop support (Wayland & X11)
- [ ] Graduate continuous cross-screen file drag-and-drop from experimental to stable
- [ ] Tune 2000–8000 Hz ultra-high polling rate delivery across Wi-Fi and wired LANs
- [x] Pair by IP on directly reachable networks where mDNS is restricted
- [ ] Expanded workspace automation triggers and multi-device topology presets

## Documentation & community

- **Users:** [Quick start & troubleshooting](docs/start.md) · [Detailed feature guide](apps/desktop/README.md) · [Privacy & permissions](docs/privacy.md) · [Changelog](CHANGELOG.md)
- **Security:** [Report a vulnerability](SECURITY.md)
- **Contributors:** [Contributing guide](CONTRIBUTING.md) · [Build & architecture](DEVELOPMENT.md) · [Release guide](apps/desktop/release/README.md)

Built in Rust with [NSH](https://nsh.dev/). Licensed under [GPL-3.0-only](LICENSE).
