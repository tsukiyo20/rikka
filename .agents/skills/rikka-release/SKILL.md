---
name: rikka-release
description: >-
  End-to-end Rikka release, version bumping, local macOS/Windows packaging,
  signing, sequential GitHub Release upload, and Cloudflare R2 channel
  verification using `cargo xtask`. Use when bumping versions, cutting a beta or
  stable release, troubleshooting release assets, or verifying update feeds.
---

# Rikka Release & Update Channel SOP

Use the workspace Rust CLI (`cargo xtask`) for all release operations. Never edit
version numbers manually across `Cargo.toml`, `Info.plist`, and `nsh.json`—always
use `cargo xtask bump` so every manifest stays atomic.

## 1. Security Guardrails

- **Never** print, echo, log, or commit signing keys or update secrets
  (e.g. `RIKKA_UPDATE_KEY`, `RIKKA_SIGNING_KEY`, `private.pem`, `*.secret`).
- Verify `git status` is clean before tagging or publishing.

## 2. Version Bump (Atomic)

```bash
# Stable release (bumps Cargo.toml, Info.plist, nsh.json, CHANGELOG.md)
cargo xtask bump --version X.Y.Z

# Beta pre-release
cargo xtask bump --version X.Y.Z-beta.N

# Validate consistency across manifests (same check CI runs)
cargo xtask bump --check
```

Commit the bump on a dedicated release PR and merge to `main` before tagging.

## 3. Pre-Release Smoke Test

Before uploading any build that touches native FFI (audio, input hooks, DDC/CI,
windowing, drag-and-drop):

1. Run `cargo fmt --all --check`.
2. Run `cargo test --workspace`.
3. Run dual-platform Clippy:
   ```bash
   cargo clippy --locked --workspace --all-targets -- -D warnings
   cargo clippy --locked -p nsh-app-rikka -p rikka-session -p rikka-input --target x86_64-pc-windows-gnu -- -D warnings
   ```
4. Launch the freshly packaged `.app` locally and click through newly added or
   changed native toggles at least once before publishing.

## 4. Local Build, Package & Sign

Always set `RIKKA_MIRROR_URL=https://dl-rikka.tsukiyooo.com` for official
`tsukiyolab/rikka` releases (`cargo xtask` enforces this and refuses to package
or sign without it unless `RIKKA_ALLOW_NO_MIRROR=1` is explicitly set).

1. Export release environment variables and build macOS universal + Windows x64:
   ```bash
   export RIKKA_UPDATE_REPO=tsukiyolab/rikka
   export RIKKA_MIRROR_URL=https://dl-rikka.tsukiyooo.com
   export RIKKA_UPDATE_PUBLIC_KEY="$(cat "$HOME/rikka-update.pub")"
   export RIKKA_BUILD="$PWD/target/release-packages/X.Y.Z"
   ./apps/desktop/package-mac.sh "$RIKKA_BUILD"
   ```
2. Sign the update manifest and stage all 11 release assets:
   ```bash
   cargo xtask prepare "$RIKKA_BUILD" "$HOME/rikka-update.secret" /path/to/notes.md
   ```
3. Verify all 5 localized release notes and confirm every URL in
   `latest.json` points to `https://dl-rikka.tsukiyooo.com/`:
   ```bash
   cargo xtask verify-notes "$RIKKA_BUILD/vX.Y.Z" --require-all
   ```

## 5. Sequential Upload & Channel Verification

- Use `cargo xtask publish` (which creates a draft release and uploads assets
  **sequentially** via `gh release upload --clobber` to avoid GitHub HTTP 408
  timeouts).
- Verify SHA-256 digests of uploaded assets match local build outputs before
  publishing the draft.
- Confirm the `Refresh update channels` workflow succeeds and verify both R2
  channel endpoints (`stable/latest.json` and `beta/latest.json`) point to the
  expected versions without cross-contaminating Stable with Beta builds.
