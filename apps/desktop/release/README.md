# Publish a Rikka update

The macOS app (Apple Silicon and Intel) and Windows x64 portable folder use NSH's native updater. The signed manifest covers the version, release notes, pinned archive URLs, sizes and SHA-256 hashes. Manifest signing is independent of Apple Developer ID and Authenticode. Keep the Ed25519 secret outside Git and back it up offline. Use the same key for every release.

## Prepare locally

Use the macOS [packaging prerequisites](../README.md#local-builds-and-rollback), NSH CLI and GitHub CLI. Run from the repository root. For the upstream release, reuse the key matching `rikka-update.pub`. For a new distribution, create a key once with `(umask 077 && nsh keygen "$HOME/rikka-update")`. Never include the secret in release assets or CI.

Set the exact version in the desktop Cargo.toml and nsh.json, refresh Cargo.lock and increment the build in nsh.json and Info.plist. Use the numeric part in Info.plist. MSI ProductVersion uses major.minor.build for both beta and stable releases. Keep the build increasing, including when promoting a beta. Commit and push the matching source before publishing.

```sh
export RIKKA_UPDATE_REPO=tsukiyo20/rikka
export RIKKA_UPDATE_PUBLIC_KEY="$(cat "$HOME/rikka-update.pub")"
export RIKKA_BUILD="$PWD/target/release-packages/$(date +%s)"
apps/desktop/package-mac.sh "$RIKKA_BUILD"
python3 apps/desktop/release/prepare.py "$RIKKA_BUILD" "$HOME/rikka-update.secret" /path/to/notes.md
cargo test --locked -p nsh-app-rikka --features release-updates --test update_release -- --ignored
python3 -m unittest discover -s apps/desktop/release
```

The preparation command checks the three embedded update configurations and writes seven assets under the version tag directory. It does not upload files. Verify both apps on real machines before publishing. Use an absolute HTTPS manifest URL in RIKKA_UPDATE_URL instead of RIKKA_UPDATE_REPO for a custom single feed.

The universal DMG and x64 MSI are for manual installation. The two architecture-specific Mac archives and portable Windows ZIP are for NSH. Only these three update archives are covered by the signed manifest. The MSI remains managed by Windows Installer.

## Publish

Create a GitHub Release from the exact source commit. Attach all seven files before publishing. Use a fresh immutable tag for each release. For example, with a clean checkout at the tested version:

```sh
tag="v$(python3 -c 'import json; print(json.load(open("apps/desktop/nsh.json"))["version"])')"
case "$tag" in
  *-beta.*) set -- --prerelease ;;
  *) set -- ;;
esac
gh release create "$tag" "$RIKKA_BUILD/$tag/"* --repo "$RIKKA_UPDATE_REPO" \
  --target "$(git rev-parse HEAD)" --notes-file /path/to/notes.md "$@"
```

| Tag | GitHub pre-release | Eligible channels |
| --- | --- | --- |
| v0.2.0-beta.1 | Yes | Beta |
| v0.2.0 | No | Stable and Beta |

The **Refresh update channels** workflow scans all GitHub Releases, ignores drafts, incomplete assets and mismatched tags, and picks the highest eligible version per channel. A final release outranks its own betas. Publish a new final build to promote a beta. The workflow copies the signed manifest and signature unchanged into the dedicated `rikka-updates` branch. No signing key is needed on GitHub. Clients check the signature before accepting the archive hashes.

Channels without eligible releases serve the signed empty manifest in `empty/`. It offers no downloads. If you fork the project, sign this manifest with your own update key. Allow for GitHub's raw content cache. If uploads finish late or another workflow publishes with GITHUB_TOKEN, run **Refresh update channels** manually. Verify the workflow and both channel URLs in the packaged nsh-updater.json. To recover from a bad release, publish a compatible fixed build under a higher version.
