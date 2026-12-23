# Contributing to Rikka

Thank you for your interest in contributing to Rikka. Whether you are reporting a bug, improving documentation, adding a translation, or submitting code, your help is welcome.

## Ways to Contribute

- **Report bugs & edge cases:** Check [Troubleshooting](docs/start.md#troubleshooting) first, then open an issue using the Bug Report template. For security issues, follow [SECURITY.md](SECURITY.md) instead of opening a public issue.
- **Suggest improvements:** Open a Feature Request issue describing the workflow problem you are trying to solve before starting large changes.
- **Improve translations:** Rikka ships with 5 built-in UI locales in [`apps/desktop/src/i18n/`](apps/desktop/src/i18n). Community translations of the top-level README (for example `README.ja.md` or `README.ko.md`) are also welcome.
- **Submit code & tests:** Fix bugs, improve platform backends (macOS / Windows), or help with items on the [Roadmap](README.md#roadmap).

## Development Setup

See [DEVELOPMENT.md](DEVELOPMENT.md) for prerequisites, architecture overview, and the code map, and review the [Rust & NSH coding guidelines](docs/coding-guidelines.md) before writing code.

Before opening a pull request, run the workspace checks from the repository root:

```sh
cargo test --locked --workspace
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo fmt --all --check
```

If you touch installer packaging scripts in `apps/desktop/release/`, also run:

```sh
python3 -m unittest discover -s apps/desktop/release -p 'test_*.py' -v
```

## Pull Request Guidelines

- Keep pull requests focused on a single concern and explain *why* the change is needed.
- Follow the existing module boundaries: keep platform-specific capture/injection code separate from shared policy in `crates/rikka-core` and `crates/rikka-session`.
- Split modules by responsibility, keep functions focused with narrow visibility (`pub(super)` / `pub(crate)`), move large test suites to sibling `tests.rs` files, and add unit or preview tests for new behavior.
- If you add or change user-facing strings, update all locale files in [`apps/desktop/src/i18n/`](apps/desktop/src/i18n).
- Never commit secrets, signing keys, personal logs, or private device data.

## License

By contributing to Rikka, you agree that your contributions will be licensed under the [GPL-3.0-only](LICENSE) license.
