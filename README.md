<div align="center">
  <img src="apps/desktop/Rikka.svg" width="88" height="88" alt="Rikka logo">
  <h1>Rikka</h1>
  <p><strong>One keyboard and mouse for all your Macs and Windows PCs.</strong><br>
  Move the pointer across a screen edge and the keyboard follows. Sharing one monitor? Switch its input and your controls together with a shortcut.</p>

  <p>
    <a href="https://github.com/tsukiyolab/rikka/releases/latest"><img src="https://img.shields.io/github/v/release/tsukiyolab/rikka?style=flat&logo=github&logoColor=white&labelColor=24292f&color=0969da" alt="Latest release"></a>
    <a href="DEVELOPMENT.md"><img src="docs/media/badges/rust.svg" alt="Rust Edition 2024"></a>
    <a href="https://nsh.dev/"><img src="docs/media/badges/nsh.svg" alt="NSH Native UI"></a>
    <a href="#get-started"><img src="docs/media/badges/macos.svg" alt="macOS"></a>
    <a href="#get-started"><img src="docs/media/badges/windows.svg" alt="Windows"></a>
    <a href="LICENSE"><img src="docs/media/badges/license.svg" alt="GPL-3.0-only"></a>
  </p>

  <p>
    <strong>English</strong> · <a href="README.zh-CN.md">简体中文</a>
    <br>
    <strong><a href="https://rikka.tsukiyooo.com/download/Rikka.dmg">Download for Mac</a></strong> ·
    <strong><a href="https://rikka.tsukiyooo.com/download/Rikka.msi">Download for Windows</a></strong> ·
    <a href="https://rikka.tsukiyooo.com/">Website</a> ·
    <a href="https://rikka.tsukiyooo.com/guide/">Guide &amp; demos</a>
  </p>
</div>

## Around your desk

Rikka is free and open source. Your computers connect directly over your local network. Input, files, and audio travel over encrypted QUIC connections without an account or a cloud relay.

| Task | How it works |
| --- | --- |
| Control another computer | Cross a screen edge or use a shortcut. Remap keys, keep the pointer inside full-screen apps, or use relative mouse input for games. |
| Copy and drag across screens | Copy text, screenshots, or files on your Mac and paste on Windows, or vice versa. Drag files directly into a folder or chat window on another computer. |
| Gather files | Drop files from different windows onto the shelf in Rikka Island. Send them together to an online device and track the transfer there. |
| Share headphones | Stream system audio to the computer your headphones are plugged into without installing a virtual audio driver. Check the track and control playback from Rikka Island. |
| Switch workspaces | Save and restore display layouts and window positions. On monitors that support input switching over DDC/CI, switch the video source along with your keyboard and mouse. |
| Automate your setup | Enable the [CLI](apps/cli/README.md) in General settings to switch workspaces, pause sharing, or lock devices from Raycast, Stream Deck, or a shell script. |

## Get started

1. **Install** and open Rikka on each computer on the same trusted local network. On macOS, allow Local Network and Accessibility access when prompted.
2. **Pair** in **Devices**. Select another computer and verify the six-digit code on both screens. If discovery fails, use **Connect by IP**.
3. **Arrange displays** in **Workspace** to match your desk. Move the pointer across the blue seam and try typing on the other computer.

### Installation and first launch

Choose the stable release for everyday use. [GitHub Releases](https://github.com/tsukiyolab/rikka/releases/latest) also offers a portable Windows ZIP and SHA-256 checksums. Only proceed if you trust the download source.

**macOS (Apple silicon and Intel)** — Open the DMG and drag Rikka into Applications, or install with Homebrew.

```sh
brew tap tsukiyolab/rikka https://github.com/tsukiyolab/rikka
brew install --cask rikka
```

Rikka is not yet notarized by Apple. If macOS blocks the first launch, choose **System Settings → Privacy & Security → Open Anyway**, or remove the quarantine flag for Rikka alone.

```sh
xattr -d com.apple.quarantine /Applications/Rikka.app
```

**Windows** — Run the MSI installer. Builds are currently unsigned. If SmartScreen displays a warning, verify the source before choosing **More info → Run anyway**. Allow firewall access only on trusted private networks.

## Development and feedback

Rikka uses Rust and [NSH](https://nsh.dev/) for a native interface without a WebView. It supports English, Simplified Chinese, Traditional Chinese, Japanese, and Korean.

Monitor switching depends on your display, connection, and operating system. We welcome [monitor reports](https://github.com/tsukiyolab/rikka/issues/new?template=monitor.yml), [issues](https://github.com/tsukiyolab/rikka/issues/new/choose), and [pull requests](CONTRIBUTING.md).

[Troubleshooting](docs/start.md) · [Privacy and permissions](https://rikka.tsukiyooo.com/privacy/) · [Changelog](CHANGELOG.md) · [Build and architecture](DEVELOPMENT.md) · [Security policy](SECURITY.md)
