# Privacy and permissions

Pair only computers you trust to act on your desktop. Rikka works over a local network without a Rikka account. Closing the main window leaves sharing active.

## Before pairing

On enabled network interfaces, Rikka advertises its computer name, public identity and temporary certificate through multicast DNS. Other devices on the network can discover it. Use a trusted private LAN. A device name alone does not establish trust. For direct pairing, compare the six digits in person and approve on both computers.

A computer already paired and connected to two others can introduce them from Devices. They can then pair directly without another code check, with the usual new-pairing permissions. Only introduce computers that should trust each other. Review permissions on each computer.

Paired computers communicate directly over encrypted QUIC. Peer traffic does not pass through a Rikka cloud service. Update-enabled builds separately contact the configured release feed (Cloudflare R2 mirror at `dl-rikka.tsukiyooo.com` and/or GitHub) for the selected channel at startup and on manual checks, and download signed update packages from that mirror or GitHub Releases. Those servers receive normal HTTP request metadata such as your IP address and requested resource. All update manifests and packages are verified locally with the embedded Ed25519 public key before installation.

## When data leaves your computer

| Feature | What happens |
| --- | --- |
| Mouse and keyboard | New pairings allow control in both directions by default. The computer with input focus can receive pointer movements, clicks and keystrokes. Check the target before typing passwords. On macOS, Accessibility also enables interaction with windows. |
| Workspace | Paired devices exchange display information and their relative placement. Each pair synchronizes its own arrangement. Rikka does not stream the desktop image. Switching requires compatible hardware. Eligible linked displays with both ports mapped can allow input switching automatically, including on reconnect. Turn this off for each panel in Workspace. Rules need separate permission for automatic switching. |
| Sync lock screen | Off by default. When enabled, Rikka sends lock requests to connected computers and honors lock requests from them. |
| Wake-on-LAN | Rikka may cache a paired computer’s network hardware address. Choosing Wake broadcasts a packet containing that address on the LAN. Startup, waking and rescanning can also trigger broadcasts for offline peers. |
| Shared clipboard | On by default for new pairings. Change existing permissions per device in **Sharing**. New text, HTML, RTF and images sync automatically, including sensitive items without exclusion markers. Incoming copies can replace your clipboard. Other apps can retain copies. Rikka keeps no clipboard history. |
| Files on the clipboard | The same switch covers files and folders on compatible devices. Copying announces the item count. When an app requests the files, Rikka transfers and stages them temporarily without a separate acceptance prompt. A clipboard manager can request them before you paste. Only enable sharing with devices you trust. |
| Manual file transfers | Paired computers auto-receive verified files into Downloads by default (SHA-256 checked, non-overwriting, never auto-executed). Enable **Confirm before receiving** per device in **File transfer** to require manual acceptance before writing to disk. |
| Upgrading | Rikka removes the old per-device auto-send permission. Use manual file transfer with older versions. |
| Edge drops | Enable edge drops on both computers. Files released at the edge use the chosen drop destination and respect **Confirm before receiving**. Continuous drags skip that prompt and can send file data before you release the mouse. Cancelling cannot recall data already sent. |

## What stays local

Rikka stores settings, trusted identities, permissions and layout data in a local SQLite database. Windows protects the identity secret with DPAPI. On macOS a separate local key file protects the identity secret. It sits alongside the database. Protect both files and your account backups. Anyone with access to both files may be able to use the identity.

Window memory stores geometry and identifiers locally, including a hash of the app identifier or executable path. Foreground app rules store an app name and identifier hash and check the active app while enabled. These features do not need window titles or document contents. A settings export excludes identities, pairings, permissions, rules, display assignments and file paths.

The session log retains up to 128 structured events in memory, and local rolling log files (`rikka.log` + `rikka.prev.log`, capped at 10 MiB each) record diagnostic warnings and panic captures. **Export Log** writes a `.log` file you select containing app version, platform, architecture, uptime, channel, status changes, connection metrics, and the full bounded rolling log files (`rikka.prev.log` + `rikka.log`). It omits keystrokes, clipboard contents, pairing secrets, and transferred file contents. The logs can include events from earlier sessions. Rikka does not automatically upload this report. Review it before sharing. Update recovery stores version and stage information locally.

## Stop sharing or remove access

- **Pause Mouse and Keyboard** stops input. Clipboard and file exchange can continue. Disable those permissions separately.
- **Pause All Sharing** disconnects peers, cancels transfers and pauses automation. Discovery stays on. Quit from the tray to stop the app.
- **Devices → ••• → Unpair** revokes local trust. The other computer may retain a disconnected entry. Remove it there too if needed. Unpairing cannot erase files or clipboard data already delivered.
- Revoke Accessibility in macOS settings when you no longer want Rikka to control the computer. Delete exported reports, backups and received files separately when no longer needed.

[Setup guide](start.md) · [Feature details and limits](../apps/desktop/README.md)
