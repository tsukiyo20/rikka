---
name: rikka-ffi-safety
description: >-
  Native FFI, `unsafe` auditing, macOS Objective-C exception isolation,
  autorelease pools, Win32 handle RAII, crash-loop guards, and real runtime
  smoke testing for Rikka. Use when writing, debugging, or reviewing `unsafe`,
  `rikka-audio`, `rikka-input`, `monitors`, `native_drag`, `dock`, or `power`.
---

# Rikka Native FFI & Safety Review SOP

Rikka enforces `clippy::undocumented_unsafe_blocks = "deny"` and
`clippy::missing_safety_doc = "deny"` at the workspace level (`Cargo.toml`).

## 1. Mandatory `unsafe` Audit Rules

- Every `unsafe { ... }` block and `unsafe impl` must have a concise, factual
  `// SAFETY:` comment proving the exact preconditions (pointer validity,
  alignment, lifetime, thread affinity, FFI signature match).
- Every `pub unsafe fn` or `unsafe fn` must carry a `# Safety` doc section.
- Never copy boilerplate `// SAFETY:` text without verifying the actual OS API
  signature and argument types (e.g., Objective-C `BOOL` vs `i8`, pointer
  nullability, slice length vs alignment).

## 2. macOS Objective-C & CoreAudio / CoreGraphics Hygiene

- **Exception isolation:** Objective-C `NSException` crossing a Rust FFI
  boundary aborts the entire process. Wrap macOS native bridge entry points
  (`rikka-audio`, `dock`, `power`, `windows/mac`, `native_drag`, `lazy_mac`) in
  `objc2::exception::catch(AssertUnwindSafe(|| ...))` and convert exceptions
  into normal `Err(...)` values surfaced cleanly in UI.
- **Autorelease pools:** Any non-main thread (`std::thread` or `tokio` worker)
  calling ObjC / CoreGraphics / AppKit / CoreAudio APIs **must** wrap each call
  or loop iteration in `objc2::rc::autoreleasepool(|_| { ... })`.
- **Alignment & leaks:** Never cast unaligned `*const u8` buffers to `&[f32]`
  without checking alignment (copy via `chunks_exact(4)` + `f32::from_ne_bytes`
  if unaligned). Release all `CF*` / `IOObject*` / `AudioObject*` handles on
  every exit path via RAII drop guards.

## 3. Windows Win32 / WASAPI / DPAPI Hygiene

- **Null-slice guard:** Never call `std::slice::from_raw_parts(ptr, len)` if
  `ptr` can be null even when `len == 0` (e.g., DPAPI `DATA_BLOB`); guard
  `ptr.is_null() || len == 0` first.
- **UTF-16 NUL termination:** Reserve the final slot for `0u16` in fixed-size
  Win32 UTF-16 buffers (`[u16; N]`).
- **RAII handles:** Balance every `CloseHandle`, `LocalFree`, `GlobalFree`,
  `UnhookWindowsHookEx`, `KillTimer`, and COM/WASAPI endpoint volume guard
  (`LocalVolumeGuard`) across normal and panic/error exits.

## 4. Runtime Safety Nets & Real Smoke Tests

- **Crash-loop guard:** High-risk native subsystems (such as audio capture)
  must write a startup sentinel before initialization and clear it after a
  stable window (e.g. 5 seconds) so a native crash disables the subsystem on
  next launch instead of trapping the app in a restart loop.
- **No mock-only FFI tests:** Whenever adding or modifying macOS ObjC/CoreAudio
  or Windows Win32/WASAPI code, include real runtime smoke tests (e.g., real
  `CATapDescription` construction, real `objc2::exception::catch` recovery, or
  live device enumeration) rather than relying solely on `simulated = true`.
- **Dual-platform check:** Always verify both native macOS and Windows
  cross-compilation (`--target x86_64-pc-windows-gnu`) with `-D warnings`.
