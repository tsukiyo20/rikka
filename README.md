# Orvyn

Orvyn (pronounced **OR-vin**) is a desktop coordination prototype for paired computers and shared displays. You can save named layouts using device identities, screen connections and positions. The current native input backends support macOS and Windows. The [native desktop app](apps/desktop/README.md) discovers nearby devices, pairs them and reconnects over QUIC.

**Share a mouse in either direction** from the desktop app. Start at 500 Hz, arrange the screens and cross a blue seam. Pause sharing from the tray or Sharing settings. The [one-way CLI experiment](apps/pointer/README.md) remains available for testing.

**Share a clipboard** by enabling it for the paired computer on both ends. New text, HTML, RTF and images sync automatically. [Review permissions and limits](apps/desktop/README.md#share-a-clipboard) before enabling it.

**Testing two computers?** Start with [Orvyn Link](tools/orvyn-link/README.md). For a two-way comparison across eight rates, use the [automatic frequency sweep](tools/orvyn-link/README.md#automatic-frequency-sweep). The layout preview leaves physical display inputs unchanged.

## Run the desktop app

Use stable Rust with support for the 2024 edition. Run these commands from the repository root. The first build downloads the dependencies.

```sh
cargo run --locked -p nsh-app-orvyn
```

Open the app on two supported computers on the same private network. Pair from either side, compare the code and confirm on both. The app saves trust locally. Use matching builds on both computers. Enable Accessibility for Orvyn on the Mac to share the pointer.

## Explore input delivery

- [Orvyn Lab](tools/orvyn-lab/README.md) compares three delivery strategies on identical simulated traces. [View sample CSV output](tools/orvyn-lab/seed42.csv).
- [Orvyn Link](tools/orvyn-link/README.md) sends synthetic motion, clicks, and key transitions over QUIC in both directions. It does not capture or inject system input.

```sh
cargo run --release --locked -p orvyn-lab -- 42
cargo run --release --locked -p orvyn-link -- loopback
```

The [pointer state machine](crates/orvyn-core/src/pointer.rs) keeps one pending cumulative position per receiver. Button transitions carry their own coordinates so later movement cannot overtake a click. A reliable final snapshot covers a lost last sample. This preserves net displacement and button positions, but cannot reconstruct a missing drawing path.

Each focus change starts a new epoch. The caller must release keys held by the previous session. The keyboard state machine assumes reliable, ordered transitions.

## Verify the workspace

```sh
cargo test --locked --workspace
cargo test --locked -p orvyn-link -- --ignored
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo fmt --all --check
```

The second command runs the local QUIC benchmark test. See the desktop README for the optional multicast test. To test only the platform-independent core, run `cargo test --locked -p orvyn-core`. The [desktop tests](apps/desktop/README.md) use the Native Shell (NSH) headless Rust runner.
