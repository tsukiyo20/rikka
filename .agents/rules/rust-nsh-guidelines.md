---
description: Rikka Rust, FFI, and Native Shell (NSH) coding and review rules
---

# Rikka Rust & NSH Rules

Follow [`docs/coding-guidelines.md`](../../docs/coding-guidelines.md) and load the
matching project skill under `.agents/skills/` (`rikka-ui-ux`, `rikka-ffi-safety`,
`rikka-release`) when working on UI/UX, native FFI, or releases:

1. **Unsafe & FFI Safety (CI-Enforced)**
   - Root `Cargo.toml` enforces `clippy::undocumented_unsafe_blocks = "deny"` and `clippy::missing_safety_doc = "deny"`. Every `unsafe` block needs a verified `// SAFETY:` comment and every `unsafe fn` needs `# Safety` docs.
   - Wrap macOS Objective-C bridge entry points in `objc2::exception::catch(...)` so `NSException` converts to `Err(...)` instead of aborting the process.
   - Any non-main thread (`std::thread` or `tokio`) calling macOS ObjC / CoreGraphics / AppKit / CoreAudio APIs MUST wrap each iteration or call in `objc2::rc::autoreleasepool(|_| { ... })`.
   - Keep all OS handles (`CFRelease`, `IOObjectRelease`, `CloseHandle`, `LocalFree`, `GlobalFree`, `HHOOK`, timers) balanced across every branch using RAII guards. Guard null pointers before `slice::from_raw_parts`, and reserve the trailing `0u16` NUL terminator in fixed-size Win32 UTF-16 buffers.
   - Never `#[derive(Debug)]` on types holding private keys or secrets; redact secrets in manual `Debug`. Never print or commit signing keys.
   - Pair new native FFI code with real runtime smoke tests (not mock-only paths).

2. **NSH Reactive UI, Zero-Duplication & 5-Locale Copy**
   - **Zero duplicate entry points:** Never place controls with the same meaning on multiple pages. Keep each setting in one authoritative home (see `.agents/skills/rikka-ui-ux/SKILL.md`).
   - **Plain-language copy:** Do not expose hardware or protocol jargon (`DDC`, `VCP 0x..`, `KVM`, `mDNS`, `UAC`, `IPv4`, `JSON`, `protocol mismatch`) in user-facing UI. Sync all 5 locale files under `apps/desktop/src/i18n/` (`zh_hans`, `zh_hant`, `en`, `ja`, `ko`) on every string change.
   - Components run once; never read `.get()` accidentally in setup when a reactive binding is intended.
   - Never subscribe to full live `Snapshot` with `state.get()` inside `effect`, `dynamic`, or `desktop::set_tray`; project via `computed(move || state.with(Snapshot::without_live_telemetry))` or a minimal `PartialEq` key.
   - Never perform blocking disk, network, or hardware I/O on the NSH engine thread; use `blocking(...)` or worker threads.
   - Reuse shared UI primitives in `apps/desktop/src/ui/` and tokens in `apps/desktop/src/theme.rs`; do not use OS `AlertDialogRequest`.

3. **Lifecycle, Releases & Verification**
   - Every programmatic quit/restart path (tray, `on_quit_request`, MSI/in-app updates) must finish `stop_network()` before exiting so `session.lock` is cleared.
   - Use `cargo xtask` (`tools/xtask`) for all version bumps, packaging, signing, and release publishing; never edit version manifests by hand.
   - Split modules by responsibility and rate of change (narrow visibility `pub(super)`/`pub(crate)`, large test suites in sibling `tests.rs`) and respect crate layering (`rikka-core` -> `rikka-input` / `rikka-audio` / `rikka-session` -> `apps/desktop`).
   - Before opening a PR, run `cargo fmt --all --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings`, relevant `cargo test`, and `cargo clippy --locked -p nsh-app-rikka -p rikka-session -p rikka-input --target x86_64-pc-windows-gnu -- -D warnings` when cross-platform code is touched.

4. **PR Scope, Protocol Compatibility & Multi-Device Design**
   - **One PR, One Purpose:** Every feature, bug fix, refactor, or doc update goes in its own focused PR; never combine multiple unrelated changes into one PR.
   - **N-Device UX:** Always design UI/UX and interactions for 2+ (3 or more) connected devices, never assuming only a single peer exists.

5. **Wire & Control Channel Compatibility (Iron Law — Mixed-Version Safety)**
   - **Never send an unnegotiated QUIC uni-stream `TAG` (`0x80..=0xFF`):** Before sending any new binary-tagged control/feature stream (e.g. `wallpaper::TAG`, `screen::TAG`, `media::TAG`), the peer MUST advertise support via an opt-in `#[serde(default)]` boolean in `Layout` (`crates/rikka-session/src/layout.rs`), and the sender MUST check `peer.<capability> == true`. Older builds that do not recognize a new tag will fail `Layout` JSON parsing and close the QUIC connection in an infinite disconnect/reconnect loop.
   - **Strict additive `Layout` evolution:** All new fields added to `Layout` MUST carry `#[serde(default)]`. Never rename serialized keys, change existing field types, or add required fields without a major protocol bump.
   - **Forward-safe stream dispatch:** In `layout::listen`, `Layout` JSON always begins with `{`. Any unknown high-bit tag (`first[0] >= 0x80`) or malformed optional feature payload MUST be drained, logged, and ignored (`continue`)—NEVER call `conn.close(...)` on an unknown optional stream.
   - **Unique TAG registry & mixed-version test:** Check the reserved TAG table in `crates/rikka-session/src/layout.rs` (`0xf1..=0xfb`) before allocating a new byte, and always keep mixed-version compatibility (new peer ↔ older peer without the capability bit) tested.
   - **Incompatible major protocol version:** Never silently drop peers with an incompatible major protocol version—surface clear update direction and disable retry loops on version mismatch.
