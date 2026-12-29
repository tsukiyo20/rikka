# Rikka CLI

Control the running desktop app from a shell, a launcher or a hardware button. Build both from the same checkout. The CLI runs once per invocation and does not load NSH.

```sh
cargo install --locked --path apps/cli
cargo run --locked -p nsh-app-rikka
```

Enable **General → Command Line & Automation** in the desktop app. Access is off by default. The setting persists on this computer and is excluded from portable backups.

Run the commands below in another terminal. On macOS set `export RIKKA_PROFILE=dev` for an unbundled desktop build, or `test` for a test build. The default profile is `app` for the distribution bundle and Windows.

```sh
rikka status
rikka workspace list
rikka workspace switch "Focus"
rikka workspace switch "Studio" --inputs
rikka pause
rikka resume
rikka lock-all
```

- Save workspaces in the desktop app first. Names are exact and case-sensitive. The list includes the current selection and planned input changes as pairs of display and destination names. Availability depends on the current topology. Unlock the computer and return the pointer to it before switching.
- A switch that changes monitor inputs requires explicit `--inputs`. Review the list first. The desktop app calculates the plan again at invocation time. The flag allows the saved workspace to change inputs using existing permissions. It grants no new access.
- Pause disconnects peers and interrupts active transfers. Resume lifts the global pause without changing individual sharing preferences. Resolve any pending permission review in the app first.
- Lock-all requests a manual lock on this computer and eligible connected peers, independently of automatic lock synchronization. Check the desktop app for per-device results.

## Script contract

Successful calls write JSON to stdout. A mutation returns `{"queued":true}` when the desktop session accepts the command into its queue. Device actions and settings persistence are asynchronous. Check `rikka status` for the resulting state. An IPC timeout leaves the outcome unknown.

Exit codes are 0 for success, 1 for a rejected request or communication error (JSON on stderr), and 2 for invalid arguments. Help and version output are plain text.

For Raycast, Alfred or Shortcuts, use a Run Shell Script action with the full binary path. For example, bind a saved layout to a shortcut with this script.

```sh
#!/bin/sh
exec "$HOME/.cargo/bin/rikka" workspace switch "Focus"
```

A Stream Deck button can run the same script. Use separate pause and resume buttons so repeated presses have predictable results.

## Local access

Only while enabled, the desktop listens on an ephemeral IPv4 loopback port. Turning the switch off closes the listener and current connection, stops the worker and removes the credential. Commands already queued can still complete. Each activation creates a new credential in the profile's local application data directory (`control-v1`). Requests and replies use HMAC-SHA256 with fresh challenges. The transport authenticates messages and does not encrypt their contents. Any process with access to that credential can issue these commands. Keep the profile directory private. No inbound LAN port or cloud token is needed.
