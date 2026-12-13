# Orvyn Desktop

The Native Shell (NSH) app previews three ways to assign two displays to a Mac and a Windows PC. The controls update an in-memory layout. They leave the physical displays unchanged.

From the repository root, run the app or its headless interaction test.

```sh
cargo run --locked -p nsh-app-orvyn
cargo test --locked -p nsh-app-orvyn --test preview
```

The test switches both displays to each host in turn, then restores the split layout. It uses Rust only and requires no JavaScript runtime.

See the [project README](../../README.md) for the workspace checks and network experiments.
