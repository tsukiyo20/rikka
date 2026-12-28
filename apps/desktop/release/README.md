# Publish a Rikka update

## Localized release notes

Write five reviewed UTF-8 files together. For a local build, pass the English file to both scripts. In Actions, use the corresponding inputs. For multiline Markdown, use the GitHub CLI with file inputs such as `-F notes=@notes.md`. Translations are supplied by the release author. No translation service runs in CI or on the device.

| File | Workflow input | Use |
| --- | --- | --- |
| notes.md | notes | GitHub Release body and signed English fallback |
| notes.zh-Hans.md | notes_zh_hans | Simplified Chinese |
| notes.zh-Hant.md | notes_zh_hant | Traditional Chinese |
| notes.ja.md | notes_ja | Japanese |
| notes.ko.md | notes_ko | Korean |

Use headings, paragraphs, lists, emphasis, inline code and HTTPS links. Omit HTML, images, tables and fenced code. Each file must fit in 64 KiB. Verification builds may omit translations. The publisher checks the full set. The four translation files are public release assets mirrored at `/<tag>/notes.<locale>.md`. Their URLs and SHA-256 digests live in the signed `localizedNotes` map. English stays inline for older clients and failed translation downloads. A client requests at most one translation per check using the resolved app language. Only clients already running the new updater can display localized Markdown.

## GitHub Actions

Run the version command below before opening a release PR. Open a pull request against `main`. Merge it after the required macOS, Windows and quality checks pass. Keep `main` at the merged commit until publishing finishes. Select **Actions → Build and release Rikka → Run workflow** on main. Leave **Publish** unchecked for a build and signature test. To release, enable **Publish** and provide all five Markdown inputs. The version determines the channel. A beta suffix creates a prerelease. The workflow checks eleven draft uploads against their local SHA-256 digests, publishes the release, then refreshes the feeds explicitly. Check that the channels job finishes. If only that job fails, rerun **Refresh update channels**. Inspect an incomplete draft before retrying. The workflow never overwrites an existing tag or draft.

The GitHub environment `release` allows deployments from the main branch only. It holds `RIKKA_MAC_PRIVATE_KEY` and `RIKKA_MAC_CERTIFICATE` in PEM format and `RIKKA_UPDATE_SECRET` for the NSH feed. Keep offline backups and review changes to main before signing, especially workflows and packaging scripts. The checked-in update public key must match the secret.

To exercise a published Beta update on a clean Windows runner, run **Verify Windows MSI upgrade** with the target version (without v) and the SHA-256 of Rikka.exe from the corresponding ZIP. Both jobs install Beta 3, fetch the public Beta feed and simulate app exit after the worker verifies the update. The default path uses the shipped worker. The path with spaces uses the worker from the selected commit compiled with the Beta 3 version, because the shipped Beta 3 and Beta 4 workers quote paths with spaces incorrectly. Both jobs check the replacement executable and relaunch. Test the in-app UI separately.

## Version and build number

Run `python3 apps/desktop/release/bump.py --version X.Y.Z` from the repository root. For a Beta, use `X.Y.Z-beta.N` instead. Use Python 3.11 or newer. All workspace members inherit the version and publishing policy from the root Cargo.toml. The command updates that manifest, local Cargo.lock entries, nsh.json and Info.plist together. Keep protocol and schema versions independent. The release after 1.2.10-beta.1 (Build 46) uses Build 10047. Each subsequent release advances by one across both channels. Repeating the same version keeps its build.

## Local packaging

The macOS app, Windows x64 portable folder and MSI installation share one signed NSH feed. The signed manifest covers the version, release notes, pinned archive URLs, sizes and SHA-256 hashes. Manifest signing is independent of Apple Developer ID and Authenticode. Keep the Ed25519 secret outside Git and back it up offline. Use the same key for every release.

## Prepare locally

Use the macOS [packaging prerequisites](../README.md#local-builds-and-rollback), NSH CLI and GitHub CLI. Run from the repository root. For the upstream release, reuse the key matching `rikka-update.pub`. For a new distribution, create a key once with `(umask 077 && nsh keygen "$HOME/rikka-update")`. Keep secrets out of release assets, logs and unprotected workflows.

Use the same bump command as for GitHub Actions. MSI ProductVersion uses major.minor.build for both beta and stable releases. Keep the build increasing, including when promoting a beta. Commit and push the matching source before publishing.

```sh
export RIKKA_UPDATE_REPO=tsukiyolab/rikka
export RIKKA_UPDATE_PUBLIC_KEY="$(cat "$HOME/rikka-update.pub")"
export RIKKA_BUILD="$PWD/target/release-packages/$(date +%s)"
apps/desktop/package-mac.sh "$RIKKA_BUILD"
python3 apps/desktop/release/prepare.py "$RIKKA_BUILD" "$HOME/rikka-update.secret" /path/to/notes.md
cargo test --locked -p nsh-app-rikka --features release-updates --test update_release -- --ignored
python3 -m unittest discover -s apps/desktop/release
```

The preparation command checks the three embedded update configurations and the MSI worker and writes seven base assets plus one file per translation under the version tag directory. It does not upload files. Verify both apps on real machines before publishing. Use an absolute HTTPS manifest URL in RIKKA_UPDATE_URL instead of RIKKA_UPDATE_REPO for a custom single feed.

The universal DMG is for manual installation. The signed manifest covers both Mac archives, the portable Windows ZIP and the MSI. The standalone Rust signing tool uses the NSH signing library because the CLI archive parser accepts only ZIP and tar.gz. Keep the Windows assets distinct. The portable updater reads `windows-x86_64` and the installed app reads `windows-x86_64-msi`. Beta 1 and Beta 2 retain their original manifests.

Before releasing an MSI update, test on a Windows account with a custom install location containing spaces. Check the Beta and Stable channels, cancel an update, then accept one. Confirm that Rikka reopens from the same path and that Windows lists a single installed product with the new numeric build. Check that paired devices and startup preferences survive. Test uninstall and a failed upgrade on a disposable test installation.

## Publish

Use the same verified draft publisher as Actions from the exact source commit. The English source must match the prepared manifest.

```sh
export GITHUB_REPOSITORY="$RIKKA_UPDATE_REPO"
export GITHUB_SHA="$(git rev-parse HEAD)"
python3 apps/desktop/release/publish.py "$RIKKA_BUILD" /path/to/notes.md
```

| Tag | GitHub pre-release | Eligible channels |
| --- | --- | --- |
| v0.2.0-beta.1 | Yes | Beta |
| v0.2.0 | No | Stable and Beta |

The **Refresh update channels** workflow scans all GitHub Releases, ignores drafts, incomplete assets and mismatched tags, and picks the highest eligible version per channel. A final release outranks its own betas. Publish a new final build to promote a beta. The workflow copies the signed manifest and signature unchanged into the dedicated `rikka-updates` branch. The channel refresh job needs no signing key. Clients check the signature before accepting the archive hashes.

Channels without eligible releases serve the signed empty manifest in `empty/`. It offers no downloads. If you fork the project, sign this manifest with your own update key. Allow for GitHub's raw content cache. If uploads finish late or another workflow publishes with GITHUB_TOKEN, run **Refresh update channels** manually. Verify the workflow and both channel URLs in the packaged nsh-updater.json. To recover from a bad release, publish a compatible fixed build under a higher version.

## Returning from Beta to Stable

Only Stable packages built with the guarded MSI tables may publish the signed
`returnToStable` capability. Protocol 1 accepts schema 2 and a minimum target
of 1.2.10. Before shipping a schema change, review both compatibility gates.
Keep the build number increasing across channels. Do not republish old packages.

The updater requires a running Beta, a manual Stable request and confirmation.
The MSI worker rechecks the signed release, platform, hash and size before
passing `RIKKA_RETURN_STABLE=1`. This public MSI property prevents accidental
downgrades in the normal wizard. It is not a credential or an OS access control.

Once a compatible Stable and a later Beta are live, supply the optional
`stable_exe_sha256` to **Verify Windows MSI upgrade**. Both installation paths
then exercise the freshly installed Beta worker, return to the signed Stable
package and check the relaunched executable at its original path.
