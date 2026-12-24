---
description: Rikka Rust, FFI, and Native Shell (NSH) coding and review rules
---

# Rikka Rust & NSH Rules

Follow [`docs/coding-guidelines.md`](../../docs/coding-guidelines.md) and NSH official guidance (<https://nsh.dev/docs/goals>, <https://nsh.dev/llms.txt>) on every change:

1. **Unsafe & FFI Safety**
   - Every `unsafe` block must include a concise `// SAFETY:` comment.
   - Any non-main thread (`std::thread` or `tokio`) calling macOS ObjC / CoreGraphics / AppKit APIs (`CGEvent*`, `NSEvent`, `NSPasteboard`, `NSWorkspace`) MUST wrap each iteration or call in `objc2::rc::autoreleasepool(|_| { ... })`.
   - Keep all OS handles (`CFRelease`, `IOObjectRelease`, `CloseHandle`, `GlobalFree`, `HHOOK`, timers) balanced across every branch using RAII guards where possible.
   - Reserve the trailing `0u16` NUL terminator in fixed-size Win32 UTF-16 buffers (`[0u16; N]`).
   - Never `#[derive(Debug)]` on types holding private keys or secrets; redact secrets in manual `Debug`.

2. **NSH Reactive UI & Performance**
   - Components run once; never read `.get()` accidentally in setup when a reactive binding is intended.
   - Never subscribe to full `Snapshot` with `state.get()` inside `effect`, `dynamic`, or `desktop::set_tray`; use `computed(move || state.with(|s| ...))` or `state.with(...)` to avoid cloning `Snapshot` and rebuilding unrelated subtrees or dismissing tray menus.
   - Never perform blocking disk, network, or hardware I/O on the NSH engine thread; use `blocking(...)` or worker threads.
   - Reuse shared UI primitives in `apps/desktop/src/ui.rs` and tokens in `apps/desktop/src/theme.rs`; do not use OS `AlertDialogRequest`.
   - Sync all 5 locale files under `apps/desktop/src/i18n/` for any user-facing string change.

3. **Lifecycle & Verification**
   - Every programmatic quit/restart path (tray, `on_quit_request`, MSI/in-app updates) must finish `stop_network()` before exiting so `session.lock` is cleared.
   - Split modules by responsibility and rate of change (keeping functions focused, visibility narrow via `pub(super)`/`pub(crate)`, and large test suites in sibling `tests.rs` files) and respect crate layering (`rikka-core` -> `rikka-input` / `rikka-session` -> `apps/desktop`).
   - Before concluding code changes, run `cargo fmt --all --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings`, relevant `cargo test`, and `cargo check --locked -p nsh-app-rikka -p rikka-session -p rikka-input --target x86_64-pc-windows-gnu` when cross-platform code is touched.

4. **PR Scope, Protocol Compatibility & Multi-Device Design**
   - **One PR, One Purpose:** Every feature, bug fix, refactor, or doc update goes in its own focused PR; never combine multiple unrelated changes into one PR.
   - **Protocol Compatibility:** Keep minor releases backward-compatible via optional `#[serde(default)]` capability fields in `Layout`. Never silently drop peers with an incompatible major protocol version—surface clear update direction and disable retry loops on protocol mismatch.
   - **N-Device UX:** Always design UI/UX and interactions for 2+ (3 or more) connected devices, never assuming only a single peer exists.
