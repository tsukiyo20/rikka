# Changelog

All notable changes to Rikka are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/). Pre-1.0 releases are published as beta builds on [GitHub Releases](https://github.com/tsukiyolab/rikka/releases).

## [Unreleased]

## [1.3.0-beta.7] - 2026-12-30

### Added
- **Per-Device LAN Audio Routing**: Upgraded Workspace's **Audio output** card to a synchronized per-device 1-hop routing map supporting multi-headphone desks (`C -> A` while `B` stays local, or `C -> A` and `D -> B` simultaneously) with built-in loop prevention and compact idle layout (`Play all here`, `Per device`, `Reset all`).

### Changed
- **Full-App Usability & Plain-Language Polish**: Removed leftover `DDC` jargon in shared monitor setup, tray menus, and automation rules; added actionable **Open Settings** / **Pair Devices** buttons on error and empty states; removed the duplicate audio error banner from Sharing; moved **Command Line & Automation** into collapsed **Advanced & Diagnostics** on General; promoted device transfer cards above settings on Files; and fixed the Setup Step 1 heading across all 5 locales.

## [1.3.0-beta.6] - 2026-12-30

### Fixed
- Restored Cloudflare R2 mirror URLs (`https://dl-rikka.tsukiyooo.com`) in both embedded updater configs and signed release manifests (`latest.json`) so updates and localized release notes download directly from the mirror.
- Added a guard in `cargo xtask` requiring `RIKKA_MIRROR_URL` for official `tsukiyolab/rikka` releases and cleaned up the cloud `release.yml` workflow.

## [1.3.0-beta.5] - 2026-12-30

### Added
- **Desk-Wide Audio Output Hub**: Replaced per-peer send/receive audio toggles with a single synchronized Audio Output Hub (`Off | This device | Peer A | Peer B ...`) in Workspace, eliminating loopback conflicts and enabling one-click bidirectional switching from any computer.
- **Opt-In Local Rikka CLI (`rikka`)**: Added an opt-in local IPC server and `rikka` CLI (`apps/cli`, `crates/rikka-ipc`) for scripting workspace presets, display switching, screen locking, file sending, and pause/resume automation.
- **Pure-Rust `cargo xtask` Release Toolchain**: Migrated all release, version bump, update packaging, and sequential GitHub Release publishing scripts to `tools/xtask`.

### Changed
- **Zero-Duplication UI & Plain-Language 5-Locale Copy**: Removed duplicate controls across Workspace, Sharing, and Display Settings; unified input sharing naming and added one-click **Resume All Sharing** in the System Tray and Workspace bar when paused; promoted per-device cards to the top of Sharing with collapsible **Advanced input**; reordered Setup wizard so permissions come first; replaced the Workspace `...` icon with a labeled **Display settings** button; decluttered Devices (`ms · Hz` removed, **Connect by IP** collapsed); and replaced hardware/protocol jargon (`DDC`, `VCP`, `KVM`, `mDNS`, `UAC`, `IPv4`, `JSON`) across all 5 locales.

### Fixed
- Preserve the last display edge coordinate on fast pointer returns to another computer. On macOS, prioritize cursor handoff and retry failed visibility changes without waiting for the idle timer.
- Verbose input diagnostics now include cursor handoff timing and rolling latency percentiles.

## [1.2.9] - 2026-12-27

### Added
- **Verified Screen Locking & Per-Device Remote Lock Permissions**: Separated automatic lock broadcasts from per-peer remote lock permissions, negotiated connection-scoped lock requests over QUIC with OS-confirmed lock/unlock status, and surfaced per-device results (including denied, failed, unconfirmed, or legacy peers) in the tray menu and status banner.
- **Desktop Application Menu**: Added a localized native desktop application menu (Rikka / Edit / View with `Cmd+1..5` & `Cmd+,` shortcuts / Window).

### Changed
- **NSH UI Layer, Accessibility & Motion Polish**: Centralized all theme tokens, added visible keyboard focus rings (`.focus_visible`), replaced all UI text characters with unified SVG icons, honored system Reduce Motion in spring animations, split `src/ui/` into modular components, and upgraded all in-app modals to native `nsh_base::dialog()` with Escape dismissal and focus trapping.
- **Localized Session Notices & Setup Guides**: Localized desktop session notices across all 5 languages and refreshed bilingual setup and sharing guides.

## [1.2.8] - 2026-12-27

### Changed
- **Full `.log` Diagnostics Export**: Diagnostics export now saves as `Rikka-diagnostics.log` and includes the complete bounded rolling logs (`rikka.prev.log` + `rikka.log`) read on a background thread without 16 KB truncation.

### Fixed
- **Windows Smooth Dual-Window Cursor Hiding & Zero Edge Stutter**: Replaced single-window edge-to-center hider transitions with dual 64×64 edge + center hider windows (`edge_window` + `window`) and message-loop `GetCursorInfo` warp confirmation outside `WH_MOUSE_LL`, eliminating both center cursor flashes and DWM edge stutter on fast flicks.
- **Windows Elevated-Window Return Teleport**: Added a 50ms post-return guard in both the SYSTEM input worker and local mouse hook to swallow stale in-flight kernel `WM_MOUSEMOVE` packets still anchored at the center after `SetCursorPos(back)`, and deferred premature cursor reveal until SYSTEM `SetCursorPos(back)` completes.
- **Windows SYSTEM Input Service Reconnect Deadlock**: Called `CancelIoEx` on synchronous Named Pipe event handles before joining worker threads and disconnecting pipes so `RikkaInputService` reconnects cleanly after peer restarts or updates.
- **Dropped UI Button Clicks Under Live Telemetry**: Decoupled 2-second RTT/jitter telemetry updates from structural UI snapshots (`Snapshot::without_live_telemetry`) so native buttons on macOS and Windows (e.g. Check for Updates, More, Done) are never rebuilt mid-click.

## [1.2.6] - 2026-12-27

### Changed
- **NSH 0.11.1 Upgrade**: Upgraded all NSH UI framework crates from `0.11.0` to `0.11.1`, picking up upstream macOS/Windows stability, memory, and responsiveness fixes.

### Fixed
- **macOS Dock Reopen Black Host Window & Overlay Scrollbar Clicks**: Upgrading to NSH `0.11.1` keeps the unshown borderless host window hidden when reopening from the Dock (`#7582`), fixes minimized window restore (`#7709`), prevents duplicate Dock icons after auto-update restart (`#7920`), and fixes dropped first clicks beside macOS overlay scrollbars such as the Check for Updates button (`#8026`).
- **Windows Center Cursor Flash**: Registered a real 32×32 transparent blank `HCURSOR` directly on `RikkaCursorAnchor`'s `WNDCLASSW.hCursor` and paired `Hider::hide()`/`show()` with balanced `ShowCursor(FALSE/TRUE)` so Win32k switches the hardware cursor sprite to blank atomically on `SetCursorPos` without stealing foreground focus.

## [1.2.5] - 2026-12-27

### Added
- **Automatic Stale Temp Staging Cleanup**: Prune `Rikka-*` temporary staging directories older than 24 hours asynchronously on startup so continuous drag and clipboard staging never accumulates on disk.

### Fixed
- **Windows Center Cursor Flash (Single & Dual Process)**: Hide the Windows hardware cursor in place at the screen edge via `Hider::hide_and_warp` before calling `SetCursorPos(anchor)`, skip redundant cross-process SYSTEM warps when already centered, and re-flush `RikkaCursorAnchor` after SYSTEM warp completion.
- **Dual-Process Crossing Teleport & Elevated Window Snap-Back**: Guard the post-warp settle window (`50ms`, cleared on the first near-anchor move) against stale pre-warp edge coordinates (`>250px`) and tighten SYSTEM `writer_thread` coalescing to prevent mid-screen Mac teleports and immediate bounce-backs over elevated windows.
- **No Duplicate `Downloads/` Copy on Reverse Continuous Drag**: Stage `mode == DROP && dest == DropDestination::Continuous` payloads inside `temp_dir()/Rikka-*` so reverse Mac → Win continuous drag handoffs only write to the user's drop target.

## [1.2.4] - 2026-12-27

### Fixed
- **Reverse Continuous Cross-Screen File Drag Handoff (Mac ↔ Win)**: Track hardware `LeftMouseDown` / `LeftMouseUp` directly inside our low-level hooks (`PHYSICAL_LBUTTON_DOWN`) before `WH_MOUSE_LL` / `CGEventTap` suppression so Windows handoff drags (`SHDoDragDrop`) reliably detect held physical mouse buttons even after `WM_LBUTTONDOWN` was swallowed while remote.
- **Win → Mac Entry Center Cursor Flash**: Synchronously drain `WM_SETCURSOR` on `RikkaCursorAnchor` right after `SetCursorPos(anchor)` in `enter()`, `enter_forced()`, and `resume_anchor()` to eliminate the 1-frame center cursor flash on crossing into macOS.
- **3-Device Local Hook Watchdog False Positives**: Skip local `WH_MOUSE_LL` eviction checks whenever another peer is actively in remote mode.
- **Clean Downloads During Continuous Drag**: Stage `mode == DRAG` continuous cross-screen transfers in `std::env::temp_dir()` so `Downloads/` never accumulates `Rikka-xxxxxx/` staging folders.

## [1.2.3] - 2026-12-26

### Added
- **Open Source Link in General Settings**: Added a clean GitHub homepage entry (`tsukiyolab/rikka`) next to the version row in General settings across all 5 languages.

### Changed
- **Direct Unwrapped File Saving**: Removed extra `Rikka-xxxxxx/` wrapper folders when saving received files across File Drop Island, Downloads, Desktop, and custom folders (auto-renaming `name (2).ext` on collisions).
- **Slim Seamless Edge Drag Strip**: Narrowed edge file drag zones to `36px` flush against shared seams (adapting long-axis length for Top/Bottom layouts) and kept `Continuous` mode visually seamless without a large hover popup.

### Fixed
- **Full 4-Way Symmetric Cross-Screen File Drag**: Fixed reverse Peer → Host continuous drag handoff on both Windows (`AsyncLeftButton` hardware `GetAsyncKeyState` + `AttachThreadInput`) and macOS (hardware `CGEventSourceButtonState` + helper `NSWindow` handoff), and defaulted both `DRAG` and `DROP` to `Continuous` when enabled.
- **Windows Center Cursor Flash**: Removed premature `SetCursor(IDC_ARROW)` in `Hider::show()`, ordered SYSTEM `SetCursorPos(back)` before releasing interception, and extended the `epoch` fence to exit transitions.
- **Unmatched Mouse & Keyboard Release Safety**: Prevented Windows (`WH_MOUSE_LL`, `capture_service` `WH_KEYBOARD_LL`) and macOS (`CGEventTap`) from swallowing unmatched local button/key releases that can wedge Explorer drag-and-drop or stick modifier keys; fixed `Captured::drain_pressed()` for custom key remaps and cleared `self.held` on 3-device relay hops.
- **macOS Lazy File Clipboard Multi-File & Retry Recovery**: Only cancel shared `ClipPromise` when `NSPasteboard.changeCount` actually changes, fixing multi-file `Cmd+C → Cmd+V` and >2s timeout retries, and wrapped installation in `autoreleasepool`.
- **Trackpad Gestures Over Elevated Windows Apps**: Routed `send_vk()` in Windows gesture injection through `RikkaInputService` so pinch-zoom and swipe gestures work over elevated windows.
- **Global Switch Shortcut Return & Hook Eviction Watchdog**: Added `SwitchChord` matching during active remote capture so the switch shortcut pulls focus back cleanly, and added a 3-second Windows `WH_MOUSE_LL` silent-eviction auto-reinstall watchdog.

## [1.2.2] - 2026-12-26

### Added
- **Independent File Drop Island Save Location**: Added a dedicated `Island save location` setting (Downloads / Desktop / custom folder, defaulting to Downloads) completely isolated from cross-screen edge drag destinations.

### Changed
- **Refined File Drop Island Auto-Popup & Auto-Dismiss**: Receiver island auto-pops only on File Drop Island sends and non-continuous edge drops, auto-closing after 5 seconds if untouched (staying open when awaiting manual confirmation). Continuous cross-screen drags and copy-paste transfers stay silent unless a large transfer runs for more than 2 seconds, in which case the island shows live progress and closes automatically on completion.
- **Simplified System Tray & Windows Settings**: Trimmed low-frequency settings (`Default Crossing Edge`, `Polling Rate`, redundant pause entry, and `Paste as File`) from the system tray and removed the Windows Explorer right-click `Paste as File` toggle (automatically cleaning up legacy registry entries on startup).

### Fixed
- **Windows Elevated App Crossing & Deterministic Proxy Epoch Sync**: Authenticated `LocalSystem` input pipes from Medium-IL clients via `GetSecurityInfo(OWNER_SECURITY_INFORMATION)` + `WinLocalSystemSid`, eliminated intermittent cursor teleport-to-far-edge races on crossing via a deterministic `epoch` fence in the proxy IPC protocol, and coalesced back-to-back `MouseMove` bursts with wakeup deduplication for high-polling-rate mice (up to 8000 Hz).
- **Smooth Cross-Screen Dragging into macOS**: Fixed proxy-mode crossing deltas, expanded edge pre-arming to `180px`, and added a transparent helper `NSWindow` so continuous cross-screen drags onto macOS work reliably even when Rikka's main window is hidden in the menu bar.

## [1.2.1] - 2026-12-26

### Fixed
- **Cross-Screen Edge File Drop Reliability (Windows & macOS)**: Stopped recreating the edge file drop overlay on every 1px cursor move by keying its window lifecycle on stable `(peer, generation, has_zone, ready)` state and expanding the receiver strip height to at least `320px`.
- **Windows Transparent Overlay Hit-Testing**: Painted the hidden edge receiver surface with `rgba(0x0000_0001)` so Windows DWM delivers `DragEnter`/`Drop` events instead of passing through `alpha == 0` pixels to the desktop.
- **Windows Automatic De-Elevation on Startup**: If `Rikka.exe` is launched elevated (e.g., by an MSI upgrade or a legacy `RikkaElevatedAutostart` task), automatically removes the legacy elevated task and relaunches unelevated via `explorer.exe` so Windows Explorer drag-and-drop into the File Drop Island and edge overlay is never blocked by UIPI.
- **Drop & Privilege Diagnostics**: Included `elevated=true/false` in the diagnostics header and added `tracing::info!` logs for edge and island `DragEnter` / `Drop` events.

## [1.2.0] - 2026-12-26

### Added
- **Windows Dual-Process SYSTEM Input Proxy**: Moved Windows low-level mouse and keyboard capture (`WH_MOUSE_LL` / `WH_KEYBOARD_LL`) into the optional `RikkaInputService` SYSTEM worker over split local-only Named Pipes (`RikkaInputCaptureControl` & `RikkaInputCaptureEvents`, console-logon scoped, with a 600 ms heartbeat auto-release failsafe and transparent local-hook fallback). The desktop UI now stays permanently at standard (Medium) integrity so native Explorer drag-and-drop works identically to macOS while still crossing elevated windows (games, Task Manager), UAC prompts, and the Lock Screen seamlessly.
- **Native On-Demand Lazy File Clipboard**: Copying files or folders (`Cmd+C` / `Ctrl+C`) now sends only a 2-byte item count with zero file bytes read and zero File Drop Island popups. The receiving OS registers a native delayed-rendering clipboard entry (`SetClipboardData(CF_HDROP, NULL)` / `WM_RENDERFORMAT` on Windows; `NSPasteboardItemDataProvider` / `NSPasteboardTypeFileURL` on macOS) so right-click **Paste** and `Ctrl+V` / `Cmd+V` light up immediately and stream verified files only when actually pasted.
- **Mutual Edge-Drop Negotiation & Confirmation**: Cross-screen edge drops now negotiate `edge_drop` mutually and honor per-device **Confirm before receiving** on folder edge drops.
- **Updated First-Run Onboarding**: Added the **Cross-screen file drag & drop** toggle to Onboarding Step 1 and updated Windows guidance to point directly to the unified **System input service**.

### Changed
- **Simplified File Transfer UI**: Removed the redundant per-device auto-send toggle and retired Windows Administrator-mode dual UI / File Drop Island hints; clarified copy distinguishing **Cross-screen file drag & drop** from **File Drop Island** across all 5 languages.

### Fixed
- **Windows Diagnostics & Backup Export Extensions**: Automatically append `.txt` (diagnostics) and `.json` (settings backup) when omitted in Windows save dialogs so exports succeed without manual extension typing.
- **Comprehensive Error & Exception Logging**: Added structured `tracing::warn!` / `tracing::error!` logging across file transfers, lazy clipboard, vault persistence, QUIC handshakes/direct dial, display channels, input hooks, Windows power/service/proxy paths, native drag, updater, lock screen, and Wake-on-LAN.

## [1.1.1] - 2026-12-26

### Added
- **Reverse Continuous Cross-Screen File Drag & Drop**: Dragging a file on a remote computer (e.g., macOS) using a shared cursor from your main computer (e.g., Windows) now allows crossing back to the local desktop while holding the left mouse button once the edge target confirms an active file drag, and immediately attaches the received file to the cursor via native OLE `DoDragDrop` so it can be dropped directly into any local app window.

### Fixed
- **Windows Input Service & Admin Toggle Freeze**: Fixed a reactive lifecycle bug where clicking the **Lock Screen & UAC input service** or **Run as administrator** toggles caused the UI re-render to cancel the background UAC/SCM worker, leaving the switch permanently disabled. Added structured logging and inline Win32 error feedback when installation or removal fails.
- **Remote-Mouse File Drag Edge Detection**: Forwarded injected left-button drag coordinates on macOS and Windows so dragging a file to a shared screen edge while controlled by a remote mouse reliably triggers the cross-screen drop zone.
- **No False Edge Popups on Window Drags**: Kept the cross-screen edge receiver invisible until the OS confirms an actual file drag (`!uris.is_empty()`), eliminating false popups when dragging browser/app windows or selecting text near the screen edge.
- **File Drop Island Layout & Elevated Hint Overflow**: Expanded the File Drop Island height when Windows Administrator mode displays its UIPI hint, moved slot dismiss (`✕`) to the peer header row, and added truncation/`shrink_0` guards so status text and the Paste button never overlap or overflow the card.

## [1.1.0] - 2026-12-26

### Added
- **Windows Lock Screen & UAC Input Service**: Optional single-binary `LocalSystem` helper service (`RikkaInputService`) with a local-only SDDL-protected Named Pipe and dynamic `OpenInputDesktop` / `SetThreadDesktop` switching so remote mouse and keyboard input works on the Windows Lock Screen and UAC prompts. Toggleable in **General → Startup** and **Onboarding Step 1**, with automatic stop before MSI upgrades and restart on launch.
- **Sync Lock Screen & Lock All Devices**: Opt-in **Sync lock screen** toggle in Sharing settings (detects macOS `com.apple.screenIsLocked` and Windows `WTS_SESSION_LOCK`) plus a **Lock All Devices** action in the system tray.
- **Trackpad Multi-Touch Gesture Forwarding**: Forward macOS trackpad pinch-to-zoom, 3/4-finger swipes, and smart zoom to native remote actions (Windows `Ctrl+Wheel` zoom, Virtual Desktops, Task View, Show Desktop; macOS zoom, Spaces, Mission Control, App Exposé).
- **Default Multi-Peer Cross-Screen File Drag & Drop (Continuous)**: Cross-screen edge drag-and-drop and native continuous handoff (`NSFilePromiseProvider` / Windows OLE `DoDragDrop`) are now enabled by default for all connected paired peers without requiring single-peer direct-files mode.
- **Custom Key Remapping Panel**: Remap `Ctrl`, `Alt/Option`, `Meta/Cmd/Win`, `Shift`, `Caps Lock`, and `Esc` on the Sharing page with left/right handedness preservation and stuck-key-safe release tracking.
- **Paste as File & Windows Explorer Context Menu**: Convert clipboard images (`.png`), text (`.txt`), or HTML (`.html`) directly into files from the system tray (macOS & Windows) or via a zero-UAC per-user Windows Explorer right-click **"Paste as File (Rikka)"** menu item.
- **Customizable Switch-Computer Shortcut**: Configure a global hotkey on the Sharing page to cycle keyboard/mouse focus to the next connected computer.

### Fixed
- **File Drop Island Repeat-Drop & Paste UX**: Hovering a new file over a completed slot immediately switches to drop-ready highlight without requiring `✕` dismissal; added one-click Paste buttons and an Administrator-mode UIPI hint on Windows.
- **Windows Elevation Toggle Lifecycle**: Disabling **Run as administrator** while running elevated now offers **Restart as standard user** (via `explorer.exe`) so Medium-integrity drag-and-drop and non-elevated updates resume immediately.

## [1.0.9] - 2026-12-26

### Added
- **Manual IP / Hostname Connect & VPN Support**: Connect directly by IP/hostname (`host:24810`) when mDNS is blocked (VLANs, corporate Wi-Fi, Tailscale/CGNAT `100.64.0.0/10`), authenticated by Ed25519 over the TLS exporter + 6-digit SAS code.
- **Mouse Side Buttons & Horizontal Scroll**: Support `XButton1`/`XButton2` (Back/Forward) and horizontal scrolling (`HWHEEL`) across macOS and Windows with backward-compatible capability negotiation.
- **Bidirectional Mac ↔ Windows `Cmd ↔ Ctrl` Remapping**: Remap `Cmd` ↔ `Ctrl` cleanly in both directions with chord-locked release tracking.
- **Lock Cursor to This Screen**: Tray toggle to keep the cursor on the current machine without pausing clipboard sync, file transfers, or incoming control.
- **Auto-Accept Files from Paired Peers + Floating Island Pop-In**: Paired devices auto-receive verified files into Downloads by default with a per-device "Confirm before receiving" toggle, and incoming transfers smoothly open the floating File Drop Island instead of stealing focus with the main window.

### Fixed
- **macOS Remote Double-Click / Triple-Click**: Track click cadence and set `kCGMouseEventClickState` on injected macOS mouse events.
- **Mixed-DPI Display Seams**: Normalize perpendicular display spans across mixed-DPI monitors (e.g. 4K 200% Windows next to 4K 2x macOS) and scale dead-corner guards by DPI.
- **macOS Display Sleep Wake & Stale Handshake Recovery**: Fall back to online/cached display bounds when macOS displays are asleep so remote `ENTER` can wake the screen; drain abandoned QUIC handshake streams and immediately retry inputs on wake.
- **Windows UIPI Anchor Guard & Channel Backpressure**: Use live `GetCursorPos` to prevent cursor runaway over elevated windows; expand input channel to 512 and shed excess wheel/rest frames gracefully.
- **File Transfer & Clipboard Speed + DDC/CI Hardening**: Raise LAN file transfer pacing to 64 MiB/s (8192 folder entries) and clipboard sync to ~64 MiB/s with 100–150ms polling; normalize LG/Dell/BenQ VCP `0x60` high-byte flags and add Windows MCCS delay.
- **Desktop UX, Localized `Info.plist`, and CI R2 Sync**: Fix File Drop Island shortcut/hover resets, add island decline/cancel/dismiss controls, show "You are up to date." on macOS update checks, add Refresh & live DDC feedback to the shared monitor modal, localize macOS permission prompts across 5 languages, and wire Cloudflare R2 mirror sync into `release.yml`.

## [1.0.8] - 2026-12-26

### Fixed
- Honor `RIKKA_MIRROR_URL` in compiled updater configuration (`updates.rs`) so macOS and portable ZIP builds show the in-app "Check for Updates" button and fetch signed updates from the Cloudflare R2 mirror.

## [1.0.7] - 2026-12-25

### Added
- Raise rolling log cap to 10 MiB per file (`rikka.log` + `rikka.prev.log`) with structured `tracing` instrumentation across input, session, clipboard, WoL, and Windows elevated startup.
- Add Windows power-resume (`WM_POWERBROADCAST`) listener and Wake-on-LAN re-arming on wake.

### Fixed
- Prevent 80 Hz shared-monitor DDC ownership ping-pong storms when stale local probes meet a peer's newer plan.
- Harden Windows cursor anchor hiding across DPI and topmost windows.
- Keep Windows "Launch at login" toggle synchronized with elevated Task Scheduler mode.
- Auto-reenable macOS `CGEventTap` on timeout and drain held keys on Secure Input; sync live macOS CapsLock state; avoid blocking in `WH_MOUSE_LL` and tolerate transient Windows UAC `SendInput` blocks.
- Retry Windows clipboard lock contention, preserve HTML+image copies, and guard clipboard echo by payload hash.
- Relax QUIC idle timeout to survive brief Wi-Fi/power stalls.

## [1.0.6] - 2026-12-25

### Added
- Windows elevated Task Scheduler mode ("Run as administrator to control elevated apps") to bypass UIPI restrictions over elevated game launchers and system tools.
- Cloudflare R2 release mirror (`dl-rikka.tsukiyooo.com`) for faster in-app updates.

### Fixed
- Prevent accidental macOS `take_back` focus steals when typing in floating overlay windows (e.g. Skydive).

## [1.0.5] - 2026-12-25

### Added
- Multi-device (3+) peer introduction (`Introduce`) so N computers only need N-1 manual pairings.
- Cached LAN endpoint reconnects, Wake-on-LAN magic packets (with manual Wake button for offline paired peers), and macOS/Windows display wake on remote pointer entry.

### Fixed
- Fix shared-monitor EDID fingerprinting and automatic display-ID migration when macOS reassigns `CGDirectDisplayID` after input switching.
- Fix modal button overflow on narrow viewports.

## [1.0.4] - 2026-12-24

### Added
- File Drop Island floating overlay window with customizable global shortcut and multi-device drop slots.
- Upgrade NSH runtime to `0.11.0` for lower idle memory and CPU usage.

## [1.0.3] - 2026-12-24

### Added
- Automatic permission and LAN state re-checking without manual "Check again" buttons.
- Protocol version compatibility detection and clear upgrade prompts across mixed-version peers.

## [1.0.2] - 2026-12-24

### Fixed
- Use opaque surfaces (`theme::modal_bg` / `theme::banner_bg`) for in-app modals, floating file overlays, and status banners so underlying text never bleeds through in light or dark mode.
- Fix top clipping of the Workspace header (`当前布局`) when the shared-monitor quick bar is visible, and extend modal backdrops over the 38pt macOS title bar.
- Add headless layout-clipping (`!layout.clipped`) and modal opacity regression tests.

### Added
- Add end-to-end privacy-safe `tracing` instrumentation across DDC/CI switching (`switching.rs`, `monitors/mod.rs`, `monitors/mac.rs`, `monitors/windows.rs`) so switch stages, live probe values, and OS return codes are captured in `rikka.log` and exported diagnostics.

## [1.0.1] - 2026-12-24

### Added
- **Unified Shared Monitor & DDC/CI Setup Modal**: Replaces nested dropdown menus with a centered in-app setup modal (including clear `NoReply` explanations and manual port pickers) plus a one-click DDC switch quick bar on the main Workspace view.
- **Direct Tray DDC Switching**: Trigger one-click monitor input switching directly from the system tray without requiring workspace presets.
- **Structured `tracing` Rolling Logs & Panic Hook**: Bounded rolling log files (`logs/rikka.log` + `rikka.prev.log`, max 1 MiB total, zero idle I/O) with crash-safe panic capture automatically included in exported diagnostics (`Rikka-diagnostics.txt`).

### Changed
- **Authentic macOS Frosted SplitView UI**: Unobstructed native `Backdrop::Sidebar` vibrancy, spring-sliding borderless frosted sidebar pill, refined translucent grouped cards, and cleaner layouts across Devices, Sharing, Files, General, and Recovery views.
- **Smarter Out-of-the-Box Defaults & Streamlined Onboarding**: Enable screen corner protection (`corners`) and automatic clipboard sync for newly paired devices (`auto_clipboard`) by default, with a clear 2-step first-run onboarding guide to review all default features.
- Remove the legacy `apps/pointer` CLI prototype crate.

## [1.0.0] - 2026-12-24

First stable release of Rikka.

### Highlights
- **Cross-device mouse & keyboard sharing** between macOS (Apple silicon & Intel) and Windows x64 with smooth overshoot-preserving edge crossings, adaptive polling up to 1000 Hz (plus experimental 2000–8000 Hz modes), and resilient per-peer input recovery across display hotplug and wake events.
- **Encrypted direct LAN sync** over mDNS discovery, 6-digit dual-consent pairing, and direct QUIC links with OS-backed local identity protection — no accounts or cloud relays.
- **Clipboard, file & folder transfers** with per-device opt-in permissions, direct copy/drop, experimental continuous drag, and automatic 10-minute TTL cleanup for stale failed partial transfers.
- **Workspaces, window memory, automation & DDC/CI** monitor input switching on compatible hardware.
- **Native Rust + NSH desktop app** (~36 MB universal macOS bundle) with 5 built-in interface languages (English, 简体中文, 繁體中文, 日本語, 한국어), branded macOS DMG and Windows MSI installers, and signed Stable/Beta in-app updates.

### Added & Fixed Since Beta 8
- Keep paired QUIC sessions alive through display hotplug and layout changes, with per-peer automatic input recovery.
- Drain the Objective-C autorelease pool during remote macOS input injection (`mac/inject.rs`) to eliminate remaining `CFData` memory growth.
- Flush session shutdown cleanly before quitting for in-app MSI and portable updates so `session.lock` is cleared without triggering a false recovery prompt.
- Reduce open-window UI CPU usage with `computed` projections and `state.with(...)` across `lib.rs` and `edges.rs`.
- Add Rust & NSH coding guidelines (`docs/coding-guidelines.md`), workspace lints, and `rust-toolchain.toml`.

## [0.1.6-beta.8] - 2026-12-23

### Fixed
- Refresh LAN discovery and advertising after an update or rescan while preserving active connections.
- Show a localized settings shortcut when macOS denies Bonjour access.
- Improve cursor hiding on macOS and avoid false Windows recovery prompts after reboot.

### Changed
- Isolate Mac development and test installations from distribution builds.

## [0.1.6-beta.7] - 2026-12-22

### Added
- Sharing safeguards, exportable diagnostic logs, and interrupted-update recovery flow.
- Protected release branch workflow and expanded CI checks across macOS and Windows.
- Launch documentation suite: quick start & troubleshooting (`docs/start.md`), privacy & permissions (`docs/privacy.md`), development guide (`DEVELOPMENT.md`), Chinese README (`README.zh-CN.md`), security policy (`SECURITY.md`), contributing guide (`CONTRIBUTING.md`), and GitHub Issue/PR templates.
- 30-second product tour video and adaptive light/dark workspace previews.
- Quick action buttons in empty/paused/unavailable states across Workspace and File Transfer pages.

### Changed
- Unified clipboard and file direct-transfer status hints when sharing is paused, waiting for peer consent, or active.
- Refined tray status line when mouse and keyboard input is paused.

### Fixed
- Fixed tray menu reopen reliability on macOS and Windows by deduplicating tray rebuilds on unrelated snapshot updates, focusing/showing the main window on reopen, and enabling primary-click reopen on Windows.
- Fixed unbounded `CFData` memory growth on macOS by draining the Objective-C autorelease pool on each `CGEventTap` run-loop iteration.
- Reduced idle macOS CPU usage by relaxing wakeable input watchdog polling to 500 ms and macOS clipboard `changeCount` polling to 250 ms.

## [0.1.6-beta.6] - 2026-12-22

### Fixed
- Eliminated edge-crossing hesitation and missed fast flicks from Windows to macOS by widening edge entry checks, computing unclipped deltas on Windows, and preserving overshoot momentum across screens.
- Prevented false unclean-shutdown recovery prompts after OS reboot or shutdown by cleanly handling quit requests and tracking system boot IDs.
- Fixed Windows MSI welcome screen text encoding and inline font tag rendering.

## [0.1.6-beta.5] - 2026-12-21

### Changed
- Refined desktop UI to follow restrained Apple macOS HIG styling with adaptive hardware display tiles, unified in-app modals, and cleaner workspace controls.
- Customized Windows MSI 5-step branded installer flow (with app icon) and Retina macOS DMG installer layout.
- Optimized Windows MSI online update HTTP connect/read timeouts.
- Hid noisy DDC failure badges on non-shared displays.

## [0.1.6-beta.4] - 2026-12-21

### Added
- Physical-scale screen layout editing and in-app Accessibility permission request on macOS.
- Automated verification of the shipped Windows MSI updater worker across standard and spaced installation paths.
- Main-only GitHub Actions release pipeline with ephemeral macOS signing keychain support.

## [0.1.6-beta.3] - 2026-12-20

### Added
- Monitor identity and physical dimension reporting, plus guided macOS Accessibility repair.
- Non-local monitor input detection without requiring a live peer.
- Signed in-app upgrades for per-user Windows MSI installations and update progress UI.
- Optional pairing during initial setup and paired layout synchronization.

## [0.1.6-beta.2] - 2026-12-20

### Added
- First-launch guided setup, keyboard sharing, and seamless pointer motion across display seams.
- Universal macOS DMG packaging (Apple silicon + Intel), Intel update support, and Windows MSI builds.
