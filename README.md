# Rikka

Rikka is a desktop coordination prototype for paired computers and shared displays. You can save named layouts using device identities, screen connections and positions. The current native input backends support macOS and Windows. The [native desktop app](apps/desktop/README.md) discovers nearby devices, pairs them and reconnects over QUIC.

**Share a mouse and keyboard in either direction** from the desktop app. Start at 500 Hz, arrange the screens and cross a blue seam. Pause just input from the tray or choose **Pause All Sharing** to disconnect devices while preserving pairings. The [one-way CLI experiment](apps/pointer/README.md) remains available for testing.

**Share a clipboard** by enabling it for the paired computer on both ends. New text, HTML, RTF and images sync automatically. [Review permissions and limits](apps/desktop/README.md#share-a-clipboard) before enabling it.

**Testing two computers?** Start with [Rikka Link](tools/rikka-link/README.md). For a two-way comparison across eight rates, use the [automatic frequency sweep](tools/rikka-link/README.md#automatic-frequency-sweep). The layout preview leaves physical display inputs unchanged.

## Install

Download a build from [GitHub Releases](https://github.com/tsukiyo20/rikka/releases). On Apple Silicon or Intel Macs, open the universal DMG and drag Rikka into Applications. On Windows x64, use the MSI for a per-user installation. Starting with 0.1.6 Beta 3, the installer and the portable ZIP each support in-app updates. Earlier MSI installations need one manual upgrade.

## Run the desktop app

Use stable Rust with support for the 2024 edition. Run these commands from the repository root. The first build downloads the dependencies.

```sh
cargo run --locked -p nsh-app-rikka
```

Open the app on two supported computers on the same private network. Pair from either side, compare the code and confirm on both. The app saves trust locally. Use matching builds on both computers. Enable Accessibility for Rikka on the Mac to share the pointer.

## Updates

Update-enabled builds check [GitHub Releases](https://github.com/tsukiyo20/rikka/releases) on startup. Choose Stable or Beta in General. See the [release guide](apps/desktop/release/README.md) for supported packages and verification.

## Explore input delivery

- [Rikka Lab](tools/rikka-lab/README.md) compares three delivery strategies on identical simulated traces. [View sample CSV output](tools/rikka-lab/seed42.csv).
- [Rikka Link](tools/rikka-link/README.md) sends synthetic motion, clicks, and key transitions over QUIC in both directions. It does not capture or inject system input.

```sh
cargo run --release --locked -p rikka-lab -- 42
cargo run --release --locked -p rikka-link -- loopback
```

The [pointer state machine](crates/rikka-core/src/pointer.rs) keeps one pending cumulative position per receiver. Button transitions carry their own coordinates so later movement cannot overtake a click. A reliable final snapshot covers a lost last sample. This preserves net displacement and button positions, but cannot reconstruct a missing drawing path.

Each focus change starts a new epoch. The caller must release keys held by the previous session. The keyboard state machine assumes reliable, ordered transitions.

## Continuous integration

Pull requests and pushes to main run [CI](.github/workflows/ci.yml) with read-only repository access and no release signing keys. The jobs run native tests on macOS and Windows, check the Intel Mac target, and verify formatting, release scripts, installer tables and dependency advisories. Unmaintained dependencies produce warnings. Signing and publication remain separate.

## Verify the workspace

```sh
cargo test --locked --workspace
cargo test --locked -p rikka-link -- --ignored
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo fmt --all --check
```

The second command runs the local QUIC benchmark test. See the desktop README for the optional multicast test. To test only the platform-independent core, run `cargo test --locked -p rikka-core`. The [desktop tests](apps/desktop/README.md) use the Native Shell (NSH) headless Rust runner.

## Code map

| Component | Responsibility |
| --- | --- |
| [Desktop](apps/desktop/src) | NSH views, native drag providers, monitor I/O and tray actions |
| [Session actor](crates/rikka-session/src/actor.rs) | Discovery, command delivery, reconnect scheduling and shutdown |
| [Session state](crates/rikka-session/src/lib.rs) | Owns live connections and dispatches worker events. [Commands](crates/rikka-session/src/commands.rs) apply user actions, [sharing](crates/rikka-session/src/sharing.rs) reconciles permissions and [snapshots](crates/rikka-session/src/snapshot.rs) project state for the UI. |
| [Pairing](crates/rikka-session/src/pairing.rs) | Connection lifecycle and trust changes. [Storage](crates/rikka-session/src/store.rs) persists settings and delegates key protection to [identity](crates/rikka-session/src/store/identity.rs). |
| [Workspace](apps/desktop/src/pages/workspace.rs) | Composes device controls, panel wiring, presets and the [topology canvas](apps/desktop/src/pages/workspace/canvas.rs) |
| [Clipboard](crates/rikka-session/src/clipboard.rs) | Native clipboard access and revision tracking, with separate [message handling](crates/rikka-session/src/clipboard/protocol.rs) and [payload conversion](crates/rikka-session/src/clipboard/codec.rs) |
| [Transfers](crates/rikka-session/src/files) | File grants, manifests, staging, drag commitments and deferred delivery |
| [Input](crates/rikka-input/src) | Capture, transport and a shared [receive loop](crates/rikka-input/src/inject.rs) with native keyboard and mouse backends |
| [Core](crates/rikka-core/src) | Platform-independent input ordering and display geometry |

Group code by responsibility. Keep hand-written source files under 1,500 lines and split them earlier when responsibilities change independently. Keep platform-specific capture and injection separate, share input policy across platforms, and put new translations in the matching [locale file](apps/desktop/src/i18n). Session integration tests share a [loopback fixture](crates/rikka-session/src/tests.rs) and are grouped [by feature](crates/rikka-session/src/tests).

To check the Windows desktop code from a Mac with the GNU Windows target and MinGW installed, run the first command below. The second command requires cargo-deny and reports dependency advisories separately from build results.

```sh
cargo clippy --locked -p nsh-app-rikka -p rikka-session -p rikka-input --target x86_64-pc-windows-gnu --all-targets -- -D warnings
cargo deny --locked check advisories
```

## License

Rikka is licensed under the [GNU General Public License, version 3 only](LICENSE) (GPL-3.0-only).
