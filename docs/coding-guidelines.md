# Rust & NSH Coding Guidelines

This document captures Rikka’s engineering standards for Rust, platform FFI, Native Shell (NSH) UI development, and release automation. Every rule below exists to prevent real classes of bugs we have encountered in production.

## Official NSH References

- [Native Shell (NSH) Documentation](https://nsh.dev)
- [NSH Goals & Design Principles](https://nsh.dev/docs/goals)
- [NSH Model-Readable Reference (`llms.txt`)](https://nsh.dev/llms.txt)
- [NSH Source Repository](https://github.com/longbridge/nsh)

---

## 1. Rust & Workspace Standards

- **Toolchain & Edition:** Use stable Rust with **Edition 2024** (MSRV **1.97**, matching `nsh-core 0.11.x`). Tooling is pinned in [`rust-toolchain.toml`](../rust-toolchain.toml).
- **Workspace Lints:** Every workspace crate inherits `[workspace.lints]` from the root [`Cargo.toml`](../Cargo.toml):
  - `unsafe_op_in_unsafe_fn = "warn"`
  - `clippy::undocumented_unsafe_blocks = "deny"`
  - `clippy::missing_safety_doc = "deny"`
  - `clippy::dbg_macro = "warn"`, `clippy::todo = "warn"`, `clippy::unimplemented = "warn"`
  - CI enforces `cargo clippy --locked --workspace --all-targets --features release-updates -- -D warnings` and `cargo fmt --all --check`.
- **Module Boundaries & Cohesion:**
  - Keep platform-independent policy and state machines in `crates/rikka-core` and `crates/rikka-session`.
  - Isolate OS capture, injection, audio, monitor I/O, and drag providers in platform-gated modules (`mac` / `windows`).
  - Split modules by responsibility and rate of change rather than arbitrary line counts; keep individual functions focused and low-complexity, prefer narrow visibility (`pub(super)` / `pub(crate)`), and move large `#[cfg(test)]` suites into sibling `tests.rs` modules.
- **Release Tooling:** Use [`tools/xtask`](../tools/xtask) via `cargo xtask` (`bump`, `package-updates`, `msi-ui`, `verify-notes`, `prepare`, `publish`, `channels`) instead of editing version manifests or release metadata by hand.
- **Secrets & Privacy:**
  - Never derive `Debug` on structs holding private keys or secret material (e.g., `Vault`); implement a manual `Debug` that redacts secrets.
  - Never log device names, IP addresses, pairing codes, file paths, keystrokes, clipboard contents, or signing keys.

---

## 2. Unsafe, Platform FFI & Memory Hygiene

- **Document every `unsafe` block and `unsafe fn`:** Enforced by Clippy (`deny`). Every `unsafe` block must carry an explicit `// SAFETY:` comment proving the exact invariants that make it sound, and every `unsafe fn` must include a `# Safety` doc section.
- **macOS Objective-C exception isolation:** An uncaught `NSException` crossing a Rust FFI boundary aborts the entire process. Wrap macOS native bridge entry points (`rikka-audio`, `dock`, `power`, `windows/mac`, `native_drag`, `lazy_mac`) in `objc2::exception::catch(...)` and convert exceptions into ordinary `Err(...)` values.
- **macOS `autoreleasepool` on non-main threads:** Any `std::thread` or `tokio` worker thread calling macOS Objective-C / CoreGraphics / AppKit / CoreAudio APIs (`CGEvent*`, `NSEvent`, `NSPasteboard`, `NSWorkspace`, `CATapDescription`, etc.) **must** wrap each iteration or call in `objc2::rc::autoreleasepool(|_| { ... })`. Without a pool, temporary `CFData` buffers accumulate unboundedly in the thread’s root pool.
- **Balanced OS handles & RAII:** Pair every `CFRelease`, `IOObjectRelease`, `CloseHandle`, `LocalFree`, `GlobalFree`, `UnhookWindowsHookEx`, `KillTimer`, and WASAPI volume guard across all exit paths (prefer RAII drop guards).
- **Pointer & UTF-16 hygiene:** Guard against null pointers before `std::slice::from_raw_parts` (even when length is `0`), check alignment before reinterpreting byte slices as `f32`, reserve the final slot for `0u16` in fixed-size Win32 UTF-16 buffers, and escape trailing backslashes before closing quotes when using `raw_arg`.
- **Crash-loop protection:** High-risk native subsystems (such as zero-driver audio capture) use a startup sentinel guard so a native crash degrades gracefully on next launch instead of locking the app in a restart loop.
- **Clean shutdown on every exit path:** Every programmatic exit (`tray` Quit, `on_quit_request`, MSI/in-app updater restart) must await `stop_network()` so `session.lock` is truncated cleanly before termination.

---

## 3. Native Shell (NSH) UI & UX Guidelines

Following [NSH’s core architecture](https://nsh.dev/docs/goals):

- **Zero duplicate entry points:** Every setting or action must have one authoritative home in the desktop UI. Never repeat the same control across multiple pages (system tray may mirror frequent quick actions with consistent wording).
- **Plain-language copy across 5 locales:** Avoid exposing hardware or protocol jargon (`DDC`, `VCP 0x..`, `KVM`, `mDNS`, `UAC`, `IPv4`, `JSON`, `protocol mismatch`) in visible UI text. Update all 5 locale files in [`apps/desktop/src/i18n/`](../apps/desktop/src/i18n) whenever user-facing copy changes.
- **Components run once:** NSH uses fine-grained reactivity with no Virtual DOM diffing. A component body executes once to construct the element tree; only reactive bindings (`signal`, `computed`, `effect`, `dynamic`, and property closures) re-run when their dependencies change.
- **Never subscribe to the whole `Snapshot` in hot UI paths:**
  - Avoid `state.get()` inside `effect`, `dynamic`, or `set_tray` when only a few fields are needed.
  - Use `computed(move || state.with(Snapshot::without_live_telemetry))` or project a minimal `PartialEq` key so 2-second RTT ticks never tear down buttons, sliders, or open popup menus.
  - Rebuilding `desktop::set_tray(...)` on unrelated snapshot updates dismisses open tray menus and invalidates menu callbacks on macOS and Windows.
- **Respect Reactive Owners & Cleanup:**
  - Signals, effects, and global shortcuts created under an owner (`effect`, `when`, `each`) are disposed with that owner. Use `try_get()` if a handle may outlive its owner, and register teardown via `cleanup(...)`.
  - Async modal futures (such as `ui::confirm_dialog`) must clean up global UI slots in `Drop` if cancelled.
- **Never block the NSH engine thread:** All disk I/O, network requests, monitor probes, and blocking waits must run inside `nsh_core::element::blocking(...)` or dedicated worker threads.
- **Unified App UI:** Use the shared controls in [`apps/desktop/src/ui/`](../apps/desktop/src/ui) (`modal`, `confirm_dialog`, `text_input`, `icon_button`, `setting_row`, `volume_slider`) and tokens in [`apps/desktop/src/theme.rs`](../apps/desktop/src/theme.rs). Do not introduce raw OS `AlertDialogRequest` dialogs.

---

## 4. Testing & Cross-Platform Verification

- **No mock-only native FFI tests:** Any new or modified macOS Objective-C / CoreAudio or Windows Win32 / WASAPI code must include real runtime smoke tests in addition to unit tests.
- **Test production file/lock helpers directly:** Do not bypass `File::options()` with `tempfile::tempfile()` alone when testing lock or persistence paths; test the actual opener (e.g., `store::open_lock`).
- **Headless UI tests:** Use `nsh-testing` for deterministic headless UI verification of state transitions, dialogs, and empty/error states.
- **Dual-platform check before PR:** When touching `rikka-input`, `rikka-audio`, `rikka-session`, or `apps/desktop`, verify both native macOS tests and Windows cross-compilation (`x86_64-pc-windows-gnu`) with `-D warnings`.
