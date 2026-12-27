## Summary

<!-- Briefly describe what this pull request changes and why. -->

## Related Issue

<!-- Link any related issue, e.g. Fixes #123 -->

## Checklist

- [ ] `cargo test --locked --workspace` passes
- [ ] `cargo clippy --locked --workspace --all-targets -- -D warnings` passes
- [ ] For Windows changes, run the Windows Clippy check in [DEVELOPMENT.md](DEVELOPMENT.md) before submitting
- [ ] `cargo fmt --all --check` passes
- [ ] Updated all locale files in `apps/desktop/src/i18n/` (if user-facing copy changed)
- [ ] Updated documentation / `CHANGELOG.md` (if behavior or setup changed)
- [ ] Verified no secrets, signing keys, or personal data are included
