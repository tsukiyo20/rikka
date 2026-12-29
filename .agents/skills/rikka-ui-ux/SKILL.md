---
name: rikka-ui-ux
description: >-
  Rikka desktop UI/UX architecture, zero-duplication control placement,
  plain-language 5-locale copywriting, and NSH reactive UI standards. Use
  whenever designing, modifying, or reviewing any screen, setting, tray menu,
  modal, or user-facing text in `apps/desktop`.
---

# Rikka Desktop UI/UX & Copy Standards

Before designing or changing any screen, layout, component, or copy in
`apps/desktop`, **read the global `nsh-design-guides` skill** in addition to
following the Rikka-specific rules below.

## 1. Zero Duplicate Entry Points (Hard Rule)

Every user-facing setting or action must have **one authoritative home** in the
desktop UI. Never duplicate a control with the same meaning across multiple
pages (the OS system tray may mirror high-frequency quick actions, using
identical wording):

| Domain | Single Authoritative Home |
| --- | --- |
| Input sharing on/off (`SetShareEnabled`) | **Workspace** bottom bar (+ System Tray) |
| Emergency pause/resume all (`SetAllPaused`) | **Sharing** top card (+ recovery action in Workspace bar & Tray when paused) |
| Shared monitor switching & auto-follow (`SetKvmAutoRelay`) | **Workspace** shared monitor card |
| Desk Audio Output Hub, mode & per-peer volume (`SetAudioSink`, `SetAudioMode`) | **Workspace** Audio Output card |
| Per-peer permissions (input, lock, clipboard, game, speed, allow audio send) | **Sharing** per-device cards (top of page) |
| Power-user input tuning (default edge, send rate, key remaps) | **Sharing** → collapsed **Advanced input** |
| Link RTT / jitter / loss & verbose debug logs | **General** → collapsed **Permissions & Link Diagnostics** |
| Manual IP connection | **Devices** → collapsed **Connect by IP** |

If a setting only applies to an optional feature (e.g. shared monitor shortcut
when no shared monitor is linked), hide it until relevant.

## 2. Plain-Language Copy & 5-Locale Sync

- **Ban hardware and protocol jargon** from visible UI copy: never expose `DDC`,
  `DDC/CI`, `VCP 0x..`, `KVM`, `mDNS`, `UAC`, `IPv4`, `JSON`, `Relative input`,
  `handshake / capture / injection failed`, or `Protocol mismatch`. Use natural
  user language (e.g. `Port 0x1B` / `接口 0x1B`, `Version mismatch` / `版本不匹配`,
  `Local network discovery` / `局域网自动发现`).
- **Update all 5 locale files** together whenever any visible string changes:
  - `apps/desktop/src/i18n/zh_hans.rs`
  - `apps/desktop/src/i18n/zh_hant.rs`
  - `apps/desktop/src/i18n/en.rs`
  - `apps/desktop/src/i18n/ja.rs`
  - `apps/desktop/src/i18n/ko.rs`
- Write natural idiom in each language; do not copy English strings into non-EN
  locales (enforced by `i18n::tests::newer_copy_is_translated_not_copied_from_english`).
- Design every view and selector for **N >= 2 (3+)** connected devices, never
  assuming a single peer.

## 3. NSH Reactive Performance & Testing

- Never subscribe to full live `Snapshot` in pages or tray menus; project via
  `computed(move || state.with(Snapshot::without_live_telemetry))` or a minimal
  `PartialEq` key so 2-second RTT ticks never tear down buttons, sliders, or
  open popup menus.
- Reuse shared controls in `apps/desktop/src/ui/` (`setting_row`, `group`,
  `action`, `segmented`, `segmented_named`, `volume_slider`, `modal`,
  `confirm_dialog`) and tokens in `apps/desktop/src/theme.rs`. Never use raw OS
  `AlertDialogRequest` or hard-coded colors.
- Add or update headless `nsh-testing` tests for every UI interaction change and
  run `cargo test -p nsh-app-rikka` before opening a PR.
