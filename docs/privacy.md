# Privacy and permissions

Pair only computers you trust to act on your desktop. Rikka works over a local network without a Rikka account. Closing the main window leaves sharing active.

## Before pairing

On enabled network interfaces, Rikka advertises its computer name, public identity and temporary certificate through multicast DNS. Other devices on the network can discover it. Use a trusted private LAN. A device name alone does not establish trust. Compare the six digits in person and approve on both computers.

Paired computers communicate directly over encrypted QUIC. Peer traffic does not pass through a Rikka cloud service. Update-enabled builds separately contact GitHub for the selected channel at startup and on manual checks. Downloading an update also contacts GitHub’s delivery infrastructure. Those servers receive normal request information such as your IP address and requested resource.

## When data leaves your computer

| Feature | What happens |
| --- | --- |
| Mouse and keyboard | New pairings allow control in both directions by default. The computer with input focus can receive pointer movements, clicks and keystrokes. Check the target before typing passwords. On macOS, Accessibility also enables interaction with windows. |
| Workspace | Paired devices exchange display information and their relative placement. Each pair synchronizes its own arrangement. Rikka does not stream the desktop image. Switching physical monitor inputs needs compatible hardware and permission from both computers for the session. |
| Shared clipboard | Off until both sides enable it for each other. New text, HTML, RTF and images can transfer automatically, including sensitive items without exclusion markers. Imported contents can replace the local clipboard. Rikka keeps no clipboard history. Other apps may keep copies. |
| File transfer | Paired computers auto-receive verified files into Downloads by default (SHA-256 checked, non-overwriting, never auto-executed). Enable **Confirm before receiving** per device in **File transfer** to require manual acceptance before writing to disk. |
| Direct copy and drop | Off by default. Both computers select each other. Copying files can send their contents **before you paste**. Edge drops can save automatically to the configured destination. File clipboard staging is temporary. Paste before quitting. |
| Continuous drag | With this experimental mode enabled on both ends, crossing the edge sends file details and may send contents **before you release**. Cancelling cannot recall data already sent. |

## What stays local

Rikka stores settings, trusted identities, permissions and layout data in a local SQLite database. Windows protects the identity secret with DPAPI. On macOS a separate local key file protects the identity secret. It sits alongside the database. Protect both files and your account backups. Anyone with access to both files may be able to use the identity.

Window memory stores geometry and identifiers locally, including a hash of the app identifier or executable path. Foreground app rules store an app name and identifier hash and check the active app while enabled. These features do not need window titles or document contents. A settings export excludes identities, pairings, permissions, rules, display assignments and file paths.

The session log retains up to 128 events in memory. **Export Log** writes a text file you select. It includes app version, platform, architecture, uptime, channel, status changes, counts and connection metrics. It omits device names, network addresses, paths, keystrokes and clipboard contents. Rikka does not automatically upload this report. Review it before sharing. Update recovery stores version and stage information locally.

## Stop sharing or remove access

- **Pause Mouse and Keyboard** stops input. Clipboard and file exchange can continue. Disable those permissions separately.
- **Pause All Sharing** disconnects peers, cancels transfers and pauses automation. Discovery stays on. Quit from the tray to stop the app.
- **Devices → ••• → Unpair** revokes local trust. The other computer may retain a disconnected entry. Remove it there too if needed. Unpairing cannot erase files or clipboard data already delivered.
- Revoke Accessibility in macOS settings when you no longer want Rikka to control the computer. Delete exported reports, backups and received files separately when no longer needed.

[Setup guide](start.md) · [Feature details and limits](../apps/desktop/README.md)
