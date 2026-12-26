<div align="center">
  <img src="apps/desktop/Rikka.svg" width="76" height="76" alt="">
  <h1>Rikka</h1>
  <p><strong>One keyboard and mouse for all the Macs and Windows PCs on your desk.</strong></p>
  <p>Move the pointer across a screen edge and your keyboard follows.<br>
  Copy a file in Finder and paste it into File Explorer.</p>
  <p>
    <a href="https://rikka.tsukiyooo.com/">Website</a> ·
    <strong><a href="https://github.com/tsukiyolab/rikka/releases/latest">Download</a></strong> ·
    <a href="https://rikka.tsukiyooo.com/guide/?lang=en">User Guide</a> ·
    <a href="https://rikka.tsukiyooo.com/privacy/?lang=en">Privacy</a>
  </p>
  <p>English · <a href="README.zh-CN.md">简体中文</a></p>
</div>

[![Animation showing a file copied on macOS, the pointer crossing to Windows and the file appearing after paste](docs/media/crossing.webp)](https://rikka.tsukiyooo.com/?lang=en#demo)

<p align="center"><a href="https://rikka.tsukiyooo.com/?lang=en#demo">Try the interactive demo</a> · <a href="docs/media/rikka.mp4">MP4 · 7 sec</a></p>

Rikka is an open-source software KVM for your local network. Each computer runs its own apps. You can start from any paired computer, switch directions, or add a third machine by pairing it directly with the computer you control from.

## Set up your desk

1. **Install the same version on each computer.** Get the [universal DMG for Mac or the x64 MSI for Windows](https://rikka.tsukiyooo.com/?lang=en#top). Drag Rikka into Applications on macOS. A [portable Windows ZIP](https://github.com/tsukiyolab/rikka/releases/latest) is also available.
2. **Pair on a trusted network.** Allow local network access and, on macOS, Accessibility. Open **Devices → Pair**. Confirm on both screens only if all six digits match. Paired computers reconnect automatically.
3. **Arrange the screens.** In **Workspace**, drag the computers into the same positions as on your desk. Move through a blue edge, click a text field and type. Move back to return.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/media/workspace-dark.png">
    <img width="600" src="docs/media/workspace.png" alt="Rikka Workspace showing two sample computers. The blue line marks the shared edge.">
  </picture>
</p>

> [!IMPORTANT]
> New pairings allow input control and clipboard sharing by default. Review each computer in **Sharing**. You can limit control to one direction or turn off clipboard sharing for a device.
>
> The Mac build is not notarized and the Windows build is unsigned. Check the [installation guide](https://rikka.tsukiyooo.com/guide/?lang=en) if your system warns you. If discovery fails, try **Connect by IP** or see [troubleshooting](docs/start.md#troubleshooting).

## What you can share

- **Clipboard.** Copy text, formatted notes, images, files or folders. On compatible versions, Rikka waits until the receiving app requests the file before sending its contents.
- **Files.** Drop a folder onto a device card or use the File Drop Island to send it directly. Continuous dragging across a screen edge is experimental.
- **A monitor.** If two computers share a compatible DDC/CI monitor, map its inputs and authorize switching on both computers. Switching workspace layouts keeps the current input.
- **Workspace presets.** Save a layout and restore local window positions. Apply a preset when a laptop connects, a monitor changes or an app comes to the foreground.

## Under the hood

- **Direct connections.** Rikka discovers computers with mDNS and carries input, clipboard data and files over encrypted QUIC. No account or cloud relay is required.
- **Adjustable input rate.** The default is 500 Hz. Auto adjusts between 125 and 1000 Hz as network conditions change. Higher rates up to 8000 Hz are experimental.
- **Native desktop UI.** Built in Rust with [NSH](https://nsh.dev/), without a WebView. Available in English, Simplified and Traditional Chinese, Japanese and Korean.

[Feature reference](apps/desktop/README.md) · [Changelog](CHANGELOG.md) · [Report an issue](https://github.com/tsukiyolab/rikka/issues) · [Security](SECURITY.md)

[Contributing](CONTRIBUTING.md) · [Build and architecture](DEVELOPMENT.md) · [Release guide](apps/desktop/release/README.md) · [GPL-3.0-only](LICENSE)
