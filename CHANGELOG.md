# Changelog

All notable changes to Rikka are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/). Pre-1.0 releases are published as beta builds on [GitHub Releases](https://github.com/tsukiyo20/rikka/releases).

## [Unreleased]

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
