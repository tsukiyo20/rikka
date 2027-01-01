# Rikka Desktop

A native Rust and NSH app for macOS and Windows. This build discovers nearby devices, pairs them and keeps a trusted QUIC connection open. Trusted peers can share mouse input in either direction. Keyboard sharing follows pointer focus by default on new installations. Named workspaces support optional monitor input switching and local window placement. Use this build on both computers for display exchange.

## Development builds

Different app releases can connect when they use the same protocol version. Starting with 0.1.6 Beta 3, the bundle ID is `com.rikka.app`. Recheck Accessibility and launch at login after upgrading. Fresh installations use the new data directory. Existing installations continue using the database and identity key together under `dev.rikka.desktop` to retain pairings.

## First launch and recovery

First launch opens a dedicated setup window. Choose launch at login and review mouse and keyboard sharing, then check permissions. Choose **Pair later** to pair later in Devices. Computers upgrading from the earlier inline guide also see this flow once, with saved preferences preserved. You can skip it or reopen it from **General**. On macOS, choose **Open Settings** and allow Rikka in Accessibility. Returning to Rikka refreshes the permission automatically. **Check again** retries the input session. If Accessibility already lists an older ad hoc build as enabled, quit Rikka, remove that entry with **−**, add the current app with **+**, enable it and reopen Rikka. Windows may restrict input to elevated windows.

**Workspace** shows the manufacturer code, model, rotation and approximate panel size when available. The editable canvas draws measured panels to physical scale and shows their dimensions directly. Unmeasured panels retain their aspect ratio and show resolution instead. Dragged positions are converted back to system coordinates for pointer routing. Arrange screens attached to a single computer in the operating system's display settings. Rikka moves each computer as a group and keeps the relative screen positions supplied by the OS.

The workspace counts connected displays separately from those used for pointer routing. A failed DDC read alone leaves the input unconfirmed. If a single connected peer reports a valid source for the same unique monitor fingerprint while local DDC gets no reply, Rikka can temporarily exclude that duplicate from routing. This never removes the last visible local display. Choose **Confirm owner** to save the assignment, or use the display link menu to choose this computer. Saved remote assignments survive disconnection. If the local DDC reading identifies another input using configured ports, Rikka temporarily excludes that screen even without a connection to the peer, keeping at least one routed display. This does not change saved ownership or switch hardware inputs. Refresh the display list after changing inputs manually.

**General** shows discovery status, the nearby device count, connection quality and the input channel separately. Choose **Rescan** after changing networks. A running discovery service alone cannot confirm multicast reachability.

Use **General → Settings backup** to export a local .json file. Import validates the file before asking to replace theme, language, default edge and frequency, shortcut mapping, corner and fullscreen preferences and offline visibility. Pairings, keys, access grants, automation, display assignments and file paths stay on this computer.

If the last session ended unexpectedly, Rikka waits for **Resume** before starting network connections. Quit from the tray if you want to keep it paused. The recovery screen does not reset your data.

## Pair two computers

1. Open Rikka on both computers on the same private IPv4 LAN. Allow local network access on macOS and private network access on Windows if prompted.
2. Open Devices (设备). Select Pair (配对) beside the other computer on either screen.
3. Compare the six digits on both screens. Only if they match, click Codes Match (验证码一致) on both computers within 90 seconds. Choose Cancel (取消) if you do not recognize the request.
4. Check that both devices appear as Connected (已连接). Quit and reopen one app. It should reconnect without a prompt. General offers optional launch at login. Closing the window leaves sharing running. Use the tray to quit.
5. To revoke access, open the ••• menu, select Unpair (解除配对) and confirm (确认解除). This removes local trust and closes the connection. The remote computer may retain a disconnected record. To pair again, initiate from the computer that removed the pairing.

If a device does not appear, choose Rescan (重新搜索). Check that both apps are open, the network allows multicast DNS and direct UDP between devices, and that neither computer is on an isolated guest network. The app publishes its computer name, public identity and temporary certificate through mDNS on enabled interfaces. Use a trusted LAN.

## Pause sharing

Use **Pause Mouse and Keyboard** in the tray to stop input while keeping paired devices connected. Clipboard and file transfers can continue.

Use **Pause All Sharing** in the tray or Sharing settings to disconnect devices, cancel active transfers and suspend scene automation. Nearby discovery stays available. Pausing preserves pairings and per-device preferences across restarts. **Resume Sharing** allows automatic reconnection with the saved permissions. Check monitor permissions separately. Eligible linked displays can regain switching permissions automatically when devices reconnect.

## Use three or more computers

If the keyboard and mouse are attached to A, pair A directly with B and C. In Workspace on A, arrange the visible screens in a row with touching edges. Move from A through B to C and back. A sends input directly to the current destination over its own authenticated connection. B and C need a separate pairing only for direct sharing between them. On A, **Devices → Connect your computers to each other → Connect** can introduce B and C without another code check. Only introduce mutually trusted computers. Each directly paired computer saves the opposite edge and inverse offset, even without monitor wiring. For example, when B is to the right of A, B shows A on its left. Offline edits synchronize on reconnect. Each pair exchanges only its own placement. A third computer does not receive the positions of other peers through A.

Under Sharing, **Control this peer** and **Allow control of this Mac or PC** are independent per-device permissions. Both default to on for trusted peers and persist across restarts. Either end can prevent control in a given direction. Keyboard sharing still requires both ends to enable it. Clipboard and monitor permissions remain separate.

Only one source can control a desktop at a time. If two sources compete, the first one admitted keeps control. The other returns to its local desktop. Local mouse activity takes control back. Release held mouse buttons and forwarded keys before crossing, and leave relative game mode first. A gap or an unavailable screen blocks travel. If a link involved in the crossing fails, resume from the local screen after reconnection.

## Multiple network interfaces

Rikka automatically compares local IPv4 paths at pairing and reconnection. It races certificate-checked QUIC handshakes to up to eight advertised private or link-local addresses and up to eight additional same-subnet source bindings. The OS route stays available. Once the first handshake succeeds, the comparison waits at most another 35 ms. Recent path stability, packet loss, handshake time and RTT influence the choice. Only the winning connection enters the identity and pairing flow.

Sharing shows the selected local and remote IP addresses when available. The default source address is inferred from OS routing. The OS controls physical interface selection. An established session stays on its current connection. On link loss, wait for disconnection and automatic reconnection before resuming. Test with both Ethernet and Wi-Fi, disconnect the active network and verify the address changes without another pairing prompt.

## Relative game input (beta)

1. On both computers, enable **Keyboard follows mouse** and **Relative game input** for the paired device under Sharing. The game option defaults to off.
2. Cross to the other computer normally, focus a game, release the mouse buttons and press physical **Ctrl + Shift + G**. On a Mac use Control, not Command. The G key is reserved for this chord only while enabled on a remote focus. The modifiers themselves are forwarded.
3. Move continuously beyond a desktop width, turn in both directions, click and scroll. Relative mode keeps focus on that computer. Esc is still sent to the game.
4. Release the mouse buttons and press **Ctrl + Shift + G** again to restore the pre-game pointer position and ordinary edge crossing. Local takeover, loss of keyboard permission, pause or disconnect also ends relative control.

Relative movement bypasses Rikka's desktop scaling and speed controls. It uses OS mouse deltas and synthetic relative events via SendInput on Windows and CoreGraphics delta fields on macOS. OS acceleration can affect the result. Hardware-only input, exclusive games and applications that reject synthetic events may not work. Rikka does not install a mouse driver.

## Tune pointer motion

In **Sharing → Advanced input → Edge switching**, choose **Instant** (default), a dwell time, or **Double bump**. For Double bump, touch the edge, move back at least six logical units, and hit the same edge again within half a second. Holding against the edge does not count. This applies to ordinary departures from the local desktop. File drags, direct shortcuts and displayless relay do not require a second bump.

**Protect corners** is on by default and **Lock in full screen** is off. The first keeps up to 16 units at each screen corner local. The second blocks outward crossings while the foreground app is full-screen. It checks the focused window periodically using Accessibility on macOS and window bounds on Windows. Some borderless games or apps with custom windows may behave differently. Both settings leave return travel and explicitly configured forwarding from a computer with no visible screen available.

Adjust **Remote pointer speed** per paired computer from 50% to 200%. Re-enter that computer to apply a change. The sender accounts for Windows display scaling and macOS point coordinates, retaining fractional movement between samples. Physical display dimensions help align the entry point when available. Pointer speed does not override OS acceleration.

## File clipboard and edge drops

Enable **Share clipboard** on both devices with compatible versions. Upgrading clears the old per-device auto-send permission. Use the File Drop Island to send to older devices.

- **Copy and paste.** Copy files or folders in Finder or Explorer. Paste with Command+V or Ctrl+V on the other device. A compatible peer receives an item count first. File contents transfer when an app reads the file list, which may happen before a manual paste. Paste within 30 minutes, before copying something else or quitting. Treat cuts as copies.
- **Edge drop.** Enable pointer sharing and align visible screens in Workspace. Drag a local file toward the shared edge with the left mouse button held. Pause over the device label, then continue toward the edge. Check the receiving computer’s prompt before releasing. Moving away from the edge target before crossing or cancelling the source drag withdraws the offer. An edge drop leaves the clipboard alone.
- **Save edge drops to.** On the receiving computer, select **Downloads**, **Desktop**, **Choose folder…**, or **App** for that peer. This choice affects edge drops between compatible versions. Sends from a device card or the File Drop Island go to Downloads. The selection persists locally until you change it or forget the device. Use a writable location where incoming files cannot trigger automation. Downloads keeps each batch in a new folder. Desktop and a chosen folder receive a single file or directory directly, adding a number on name conflicts. Multi-selection stays together in a new folder. If a destination becomes unavailable, select another location and retry.
- **Drop into another app.** Choose **App**, cross the edge and release. After verification, drag the handle on the floating card into Finder, Explorer, the desktop or a compatible application. This takes a second drag. The initial release does not target the window under the pointer. Only copy is offered. The target decides which file types it accepts. The **File transfer** page also has a drag handle for received batches. Closing the card leaves the files in Downloads. Keep them while the application uses them.
- **Limits.** On-demand clipboard copies support up to 1,024 selected items and 256 MiB per batch. Use manual transfer for larger batches. Pausing input leaves clipboard sharing active. Disable clipboard sharing on either end to stop new clipboard transfers. If an app times out waiting for a slow transfer, try pasting again when the download finishes.

### Continuous drag (experimental)

With edge drops enabled, compatible devices default to **Continuous drag** unless you chose another destination. Check **File transfer** on both computers. Wait for the ready message. This changes when data leaves the source. Crossing the shared edge sends file details and may also send contents **before release**. Cancelling cannot recall data already sent. Hovering over the edge without crossing does not start this transfer.

1. Drag from Finder or Explorer. Pause over the device label, cross the edge and keep holding the left button.
2. Wait for the native file icon. A large file may appear before its contents have transferred.
3. Move over a target that accepts the file type and release once. The target receives a copy. To withdraw, cancel the original drag before releasing.

When both computers support on-demand delivery, a **single local file from 1 MiB through 256 MiB** appears as a file promise on macOS or a virtual file on Windows. Only its name and size travel with the drag. After release, a content request starts the transfer. The target may wait while Rikka receives and verifies the full file. Keep both computers online and leave the original unchanged. A change in size or modification time causes the transfer to fail. A target that never requests the contents times out after 90 seconds.

Smaller files, folders, multi-selection and older continuous-drag peers use the original transfer-before-release workflow. Some applications only accept existing paths. An early release, an unavailable native drag session or a reported rejection falls back to the file card and can still transfer the file after release. If only the receiver selects this mode, incoming edge drops use the card. The **App** option keeps the two-gesture workflow. A completed transfer confirms that the receiver has a local copy in Downloads. It does not confirm that the target imported it. Keep that copy while the app uses it. Only local file URLs are supported. Virtual and promised items may need to be saved first.

## Transfer files manually

Open **File transfer** on both paired computers running this build. Choose **Files** or **Folder**, drop local items on the destination card, or copy files in Finder or Explorer and select **Send copied files**. Verify the device name and identity prefix. Sending shares the relative names, sizes and SHA-256 digests with that peer for review. The offer expires after two minutes. File contents wait for **Accept** on the receiving computer. The sidebar and tray indicate an incoming request.

Each accepted batch goes into a fresh `Rikka-…` folder in Downloads. Existing files are preserved. After verification, select **Show in folder** or **Copy files** and paste into a destination in the file manager. Copying replaces the local clipboard. The regular clipboard sync switch is independent.

- One active batch per peer. Up to 512 entries including directories, 8 GiB total, 32 path components and a 512 KiB manifest. Use portable names and avoid duplicate names that differ only by case. A symbolic link, Windows reparse point or special file causes the entire batch to be rejected. Permissions, extended attributes and timestamps are not transferred.
- The sender snapshots the selection in temporary storage. The receiver buffers the batch in temporary storage and verifies each file while saving, so allow space for two copies on the receiver. Rikka checks free space on the temporary and destination volumes before receiving data and checks the destination again before unpacking. Other apps can still consume that space during a transfer. Only accept files from trusted sources. Rikka does not scan contents for malware or launch files.
- After an interruption, leave the receiver running and keep the incomplete card. Reconnect, send the same selection again in the same order and accept again. A matching manifest from that paired identity resumes at the last stored byte. Cancelling or dismissing on the receiver, unpairing or quitting discards its temporary copy.
- File streams use lower QUIC priority than input and a per-peer sending cap of 8 MiB/s. Check pointer latency during large transfers on your actual network.

## Share a clipboard

Under Sharing, find the other computer and enable **Share clipboard** on both ends. Check the name and identity prefix. This permission is independent of mouse and keyboard sharing and persists across restarts. **Pause Mouse and Keyboard** leaves clipboard sync running. **Pause All Sharing** stops it. Disable clipboard sharing on either end or unpair to stop it.

Once both ends show **Sync active**, copy new content in either direction. Existing contents are skipped on connect. Incoming copies can replace the system clipboard and other apps may retain them. Only authorize devices you trust with everything you copy, including files. Sensitive text and images without exclusion markers can sync automatically.

In addition to files and folders, Rikka supports Unicode text, HTML, RTF and images sent as PNG. Text takes priority when multiple representations include text and an image. Each text representation is limited to 2 MiB, the encoded text bundle to 6 MiB and a PNG transfer to 16 MiB. Images must fit within 8192 pixels per side and 16,777,216 pixels total. Unsupported or oversized copies may be skipped. Clipboard traffic uses a lower-priority QUIC stream with paced chunks. The app does not save clipboard history or log clipboard contents.

For a two-computer check, start with one side disabled. Copy a unique non-sensitive test string and verify it stays local. Enable the other side, wait for sync, then copy fresh multiline text with emoji, formatted text and a screenshot in both directions. Test rapid copies and disable sharing mid-transfer. Check that pointer control remains responsive and that reconnecting skips copies made while offline.

## Share a keyboard

Check **Keyboard follows mouse** under Sharing on both computers. It is enabled by default on new installations. It applies to paired computers with active mouse sharing that also opt in. Move across the seam, click a text field and test typing, Shift, Backspace and arrow keys. Return while holding Shift, then release it and verify normal typing. Repeat in reverse. Press Esc to dismiss a menu on the destination and verify that sharing continues. Update both computers before testing. Earlier receivers reject the Esc scan code.

The app sends physical key transitions over the ordered QUIC stream during remote focus. The destination determines keyboard layout and input language. Command maps to Windows, Option maps to Alt and Control maps to Ctrl. Esc follows keyboard focus.

On Windows, **Mac keyboard mapping** appears in Sharing while a paired Mac is connected. It defaults to off and is remembered locally. Enable it to send Ctrl as Command and Win as Control to Macs. Both left and right modifiers are supported. Alt still sends Option. For example, Ctrl+C copies and Win+C sends Control+C. A change takes effect after all held keys are released. Test in ordinary applications. Secure input fields and elevated windows may block sharing.

### Extended keyboard support

Update both computers and enable keyboard sharing on each. Extended keys are negotiated automatically. Unsupported keys stay local when an older receiver lacks the extension.

- Caps Lock toggles case. On a Mac receiver, Rikka tracks Caps Lock for the forwarded session. Hardware LEDs and the local lock state can differ.
- Volume up/down, mute, play/pause, next and previous track use the destination media controls. The active player and audio device determine the result. Media Stop works between Windows computers.
- On a Mac controlling Windows, Fn + Left/Right sends Home/End, Fn + Up/Down sends Page Up/Page Down and Fn + Backspace sends Delete. Macs can forward an exposed Fn modifier to another Mac. If the keyboard firmware consumes Fn, Rikka can forward only the key it produces.
- F13–F20, Insert/Help, Num Lock/Clear, Menu, keypad equals and selected ISO/JIS keys use the destination layout. Windows Print Screen, Scroll Lock and Pause send F13, F14 and F15 to a Mac. F21–F24 are Windows-only.
- Test each direction in an ordinary editor. Check Caps Lock twice, plain arrows, Fn navigation and releasing Fn before the arrow. Check media keys with a player open. Verify that leaving the destination while holding a modifier releases it.

## Link computers and displays

Use compatible builds that support display linking on all participating computers. In Workspace, open **Link display** or **Match found** for a local output. Select the corresponding output on the peer and the computer whose picture you can see. For a panel connected to several peers, repeat from the same computer for each additional cable. Assign one visible computer per physical display. A computer may own several screens or none. A unique matching EDID fingerprint suggests a connection. Confirm manually if the serial is missing, generic or duplicated. Check the names, numbers and resolutions before linking.

Each linked screen appears once on the canvas after synchronization. Drag the peer group until a blue seam touches the local display. The paired apps save the links, current owners and mirrored placement. **Reset Layout** resets positions and manual hiding. **Unlink** removes one association. If a cable moves or the monitor changes inputs outside Rikka, check the associations again. Use **Ports** on each linked display to record which physical input is wired to each computer. Check the monitor menu or cable labels before saving. A DDC reading identifies the currently selected input, even if it came from the other computer. Leave unknown ports unassigned. A port can belong to only one computer per display. The two apps mirror and save the port assignments. Reconnecting a display to a different peer output clears its wiring settings.

**Detected** marks a possible port when the reported inputs agree. Check the actual cable before saving. **Check input** means a reading conflicts with the saved port for the current owner. Refresh on the connected computers before correcting the assignment. Rikka never infers a USB connection from the display model.

If each computer has exactly two outputs linked to the same two panels and each owns one, you can exchange their roles without unlinking. Manually switch both monitor inputs, move the pointer back to local control, then choose **I swapped both inputs manually · Sync layout** under Ports on either computer while connected. This updates both assignments together, flips the shared edge and resets the manual offset. Adjust alignment on the canvas as needed. Older versions can discard wiring settings when changing layout.

The app reads DDC/CI input code 0x60 on startup, display changes and **Refresh inputs**. Each computer refreshes its own readings. A background worker uses IOKit on Apple Silicon and DXVA2 on Windows. “Offline here” describes routing based on saved ownership or a detected port mismatch. It does not measure monitor power. An unreadable input gives no evidence about which computer is visible. The apps exchange display geometry, names, OS-derived IDs, optional hashed panel identifiers and input readings over the paired connection. They never send raw EDID blocks.

Test fast movement across the seam, a local drag, a non-overlapping edge and Esc. The invisible-desktop guard runs during active two-computer sharing. Pausing or losing the session releases the hooks. The OS still manages its extended desktop and windows. A monitor with a built-in USB switch can move the physical mouse to a different computer. Local mouse activity at the receiver requests control back from the sender over the ordered stream. Local keyboard activity does the same when keyboard sharing is enabled on both ends. Rikka releases forwarded keys and buttons. The app leaves monitor inputs and USB routing under your control.

## Switch a physical input (beta)

1. Keep access to the monitor buttons. Enable DDC/CI and verify both computers can display a picture on their respective ports. Start with a screen that leaves another recovery path. A built-in KVM may also move your keyboard and mouse.
2. On both computers open **Workspace → Ports** for the same linked panel. Check the current owner and both cable assignments. Review **Allow both computers to switch inputs** on each side. Eligible links with both ports assigned can enable this automatically, including after a reconnect. This allows physical switching in either direction even when input sharing is paused. Turn it off to block switching for that panel.
3. Reopen **Ports** and select **Switch input to** with the intended computer and port. The current owner checks the live source before writing VCP 0x60. The destination polls for up to eight seconds. Only its confirmation allows the owner to save the new assignment. The reading confirms the selected port. Check the actual picture and USB devices separately.
4. If confirmation fails, the writer attempts to restore the previous port only if it still reads the requested target. A lost DDC link, application exit or unplug can prevent recovery. Use the physical menu, refresh both apps and reconcile the owner manually if needed. Avoid concurrent changes while a switch is pending.

Choose **Restore layout only** from the workspace name menu to leave physical inputs unchanged. Selecting a workspace that requires physical input changes opens a confirmation dialog.

## Named workspaces

Arrange the displays, open **Current layout** or the workspace name and choose **Save as new workspace…**. Enter a unique name. Save up to 64 local presets. Select a name to restore assignments, visibility and positions. The same menu offers **Rename** and **Delete workspace**. Presets leave port mappings and input permissions unchanged. The applied display assignments and linked placements synchronize to peers. Preset names stay on this computer. Use the same devices and cable links when restoring a layout. Unpairing a device removes presets that reference it.

### Remember local window positions (beta)

1. Save a workspace and arrange your open windows on its visible displays. On macOS, grant Rikka Accessibility access in System Settings if needed.
2. Open **Workspace → workspace name → Local window positions** or the matching tray menu. Choose a preset and select **Remember windows and restore with layout**. Window capture is opt-in for each preset. You can replace the saved positions later.
3. Move a window and choose **Restore windows now** to test placement without changing display assignments. Applying that preset also restores its windows. For physical input switching this runs on the initiating computer after the complete switch succeeds.
4. **Clear window positions** disables automatic restoration and removes the saved positions while keeping the preset. Deleting a preset removes its window records too.

Rikka stores a hash of the application identifier or executable path, a process/window identifier, the display ID and relative geometry in the local SQLite database. Window titles and contents are never requested. No window records are sent to another computer. Each computer manages its own presets.

Capture supports up to 256 resizable application windows. Restore targets open windows only. A relaunched app can match if there is a single unambiguous candidate. Minimized, full-screen, inaccessible and ambiguous windows may be skipped. Windows also skips maximized windows. Hidden or missing target displays are skipped. Positions scale with the current display bounds. The counter includes unchanged windows and accepted placement requests. The OS or an app may constrain the final size or position. If the desktop changes during restoration, wait for the displays to settle and choose **Restore windows now** again.

### Switch inputs and apply layout (beta)

Save each layout while its assignments match the picture on each monitor. For example, save a split setup, use the individual **Ports** controls to bring both screens to one computer, then save a second layout. Keep both apps connected. Configure forwarding first if your keyboard and mouse will stay on a computer with no visible screen.

1. Check the current assignments and enable switching on both ends for every panel that will change. Return pointer control to this computer.
2. Select a name from the workspace menu and review the input changes before confirming. The tray also offers **Switch inputs and apply layout**. A preset with no ownership changes needs only the ordinary layout command. Check both grants and the saved display links if an expected entry is disabled. A switch directly between two other owners of the same panel requires manual steps.
3. Watch the progress in Workspace or the tray. Rikka acquires local screens first. After each target confirms its port, the apps update that screen's assignment. The final placement applies after all steps succeed. Keep the apps running and avoid other layout edits.
4. On failure Rikka attempts to reverse confirmed changes in reverse order using the original connections and permissions. A disconnected computer or a monitor that stops responding can leave a partial result. If prompted, verify each input with the monitor controls and correct the assignments in Workspace. The app cannot roll back a power loss or crash automatically.

**Workspace name → Input switching shortcuts** assigns a local shortcut per preset. Choose Control + Option + Shift + 1–9 on macOS or Ctrl + Alt + Shift + 1–9 on Windows. Choose Off to clear it. All slots start unassigned. Bindings persist locally and register only when the preset can switch inputs. Check the tray for registration conflicts. A shortcut triggers the same physical changes as the tray command, including possible USB KVM handoff.

## Scene automation (beta)

Save a workspace, then open **Workspace → Scene automation → Add rule**. Select the target preset and one trigger. A trigger can belong to only one rule. Up to 64 local rules are supported.

- **App becomes active** opens a list of running applications. Bring the selected application to the foreground to trigger the preset. The rule stores a display name and a hash of the Mac bundle identifier or Windows executable path. Rikka checks foreground identity only while at least one foreground rule is enabled and automation is running. It does not read window titles or keep an activity history.
- **Device connects** fires for a new authenticated connection with the chosen paired computer.
- **Return to this display arrangement** records the current system display IDs, origins, sizes, scale factors and primary display. It reacts when that arrangement returns. This does not rewrite OS display settings.

Rules are local and off until created. A new rule applies a preset and restores its saved local windows when current panel assignments already match. If ownership must change, Rikka skips the preset unless **Allow automatic input switching** is enabled in the rule's **•••** menu and all affected panels have current grants from both computers. Eligible panels may allow switching again on reconnect. Review the rule and the panel settings separately. Changing a rule's target clears its input switching permission. Deleting a preset removes its rules.

Conditions are sampled about every 750 ms and must remain stable for at least 1.5 seconds. An active condition fires once. If multiple conditions become ready together, foreground apps take priority, followed by connections and then display arrangements. A manual layout operation suppresses automation for 10 seconds. Automatic runs have an eight-second cooldown. Remote focus, game input, window operations or a switch in progress also block new runs. Skipped triggers are discarded. Leave and re-enter the condition to try again.

Pause or resume automation from Workspace or the tray. Pausing prevents new runs and lets an in-progress switch finish. After a rule edit or resume, the first sample establishes a baseline. On a fresh launch, persisted rules can run when conditions become ready. Check the latest result in Workspace or the tray.

## Forward input when all local displays show other computers

By default, a computer with no visible output stops sharing. If a keyboard and mouse stay attached to that computer, first choose a trusted destination under **Forward when no screen is visible** in Workspace. Enable sharing on both ends. If needed, enable keyboard sharing separately on both. Assign every local output to its actual owner. The destination must own at least one of those outputs. Move the mouse to begin controlling that destination. Pause sharing from the tray or Sharing settings on the destination. To disable forwarding, choose **Off**. The destination preference is saved only on the computer providing input.

Each linked display must still be enumerated by the operating system. Manual hiding, an unplugged monitor or an empty display inventory cannot activate this mode by themselves. The relay sends input directly to one peer. It does not forward an injected event to a third computer. Losing the connection stops forwarding. Keep access to the monitor's controls for recovery.

## Implementation

The Rust session worker advertises and browses `_rikka._udp.local.`. Each side signs a TLS exporter binding with its persistent Ed25519 key. Direct pairing requires both confirmations. An explicit introduction by a shared trusted computer can replace the code check. Reconnection verifies both saved identities. The smaller public key initiates automatic connections to prevent duplicate sessions. A new identity after a reset requires fresh approval. SQLite holds trusted public keys, topology and preferences. Windows protects the local signing key with user-scoped DPAPI. On macOS, Rikka seals the signing key with AES-256-GCM. A separate random key lives in `~/Library/Application Support/com.rikka.app/rikka.identity-key` with mode 0600 inside a 0700 directory. The app makes no Keychain requests. A copy of the database alone cannot recover the signing key. Anyone who can read both files can decrypt it. Protect backups of both files. Trust records and preferences remain readable in SQLite.

Existing plaintext SQLite identities migrate on first open. Migration preserves the public key. Missing keys or failed authentication stop startup to prevent silently replacing an existing identity. Restore the matching key and database together.

If Rikka cannot save an unpairing, it still disconnects the device and removes trust for the current run. Rikka shows a persistent warning and retries automatically. Check free space and permissions, then select **Retry Save**. An outstanding revocation marker keeps sharing paused on the next launch. Review paired devices and access before resuming. If the disk cannot store even the marker, old permissions can return after a restart. Unpair on the other computer as well. Rikka refuses to load a newer database schema or malformed sharing options to avoid silently resetting permissions.

## Export diagnostics

In **General → Permissions & Link Diagnostics**, select **Export Log** and save a local `.log` file. Rikka keeps up to 128 state changes and update events in memory for this run. The report includes elapsed time, platform, build version, connection counts, sharing state, failures, and aggregate network and input measurements. Peer numbers apply only to the current export.

Starting with 1.2.8 the report also contains both rolling logs in full, including diagnostic warnings that may come from earlier sessions. Rikka does not upload the report. Check it for identifying information and remove private details before sharing. The live diagnostics panel can show names and addresses, so a screenshot of the panel has different privacy properties.

## Test the workspace

1. Only pair computers you trust with mouse input. Both sides must enable sharing. Allow Accessibility on the Mac. The app can reconnect after a restart.
2. Drag the remote group to an edge and release at the snap outline. Linked computers mirror their relative positions. Other computers maintain independent arrangements. Cross a blue segment, click, scroll and return. Test a partial overlap and check that the rest of the edge stays local. Each reachable peer needs a direct seam with a local display.
3. Test a second peer on another edge. Hiding a device suspends its input channel. Pause sharing from the tray on either computer to stop the shared channel. Resume on the computer that paused.
4. Check Devices for QUIC round-trip time, smoothed variation between RTT samples (Δ), and the configured sending cap. These are transport estimates. Measure actual delivery separately. Fixed 500 Hz is the default. Auto chooses 125, 250, 500 or 1000 Hz. It backs off on loss or elevated delay and recovers one step at a time after sustained clean traffic. Sharing displays estimated packet loss and the peak local pointer injection call time over the last two-second interval. Zero can indicate insufficient traffic. These readings do not measure end-to-end latency. Rates above 1000 Hz are experimental.
5. Check connection recovery after sleep and display hotplug. The ≈ mark denotes an estimated backing resolution on scaled displays.

The app runs without a JavaScript runtime. From the repository root:

```sh
cargo run --locked --release -p nsh-app-rikka
cargo test --locked -p nsh-app-rikka -p rikka-session
cargo test --locked -p rikka-session mdns -- --ignored
```

The last test starts two temporary identities and uses real multicast on a private network. It checks discovery, pairing, reconnection and revocation without reading or changing the system trust store.

To build the universal macOS DMG, Windows x64 portable ZIP and per-user MSI on Apple Silicon, install the Intel Mac and GNU Windows targets with `rustup target add x86_64-apple-darwin x86_64-pc-windows-gnu`, plus MinGW tools, wixl, msibuild and msiinfo. Choose a fresh absolute output directory.

```sh
apps/desktop/package-mac.sh "$PWD/target/packages"
```

Local builds use **Rikka (dev)** and `com.rikka.dev`. Set `RIKKA_MAC_PROFILE=test` to package **Rikka (test)** with `com.rikka.test`. These Mac builds have separate permission identities, data directories and pairing keys. They do not install production updates. Only [distribution builds](release/README.md) with an update feed use `com.rikka.app` for both Beta and Stable. The packaging script keeps the DMG and archives and removes the unpacked bundle when it exits.

The default app icon is a white pointer on a black tile. Set `RIKKA_ICON=light` when packaging to reverse the colors on both platforms.

By default a Mac with no configured signing identity produces an ad hoc test build. For a consistent local signing identity across rebuilds, run the following once with OpenSSL 3 or newer on your PATH.

```sh
apps/desktop/release/local-sign.sh --init
```

The packager automatically reuses the certificate and private key in `~/.config/rikka/mac-signing/`. Keep an encrypted offline backup of both files. The private key is unencrypted on disk with owner-only access. The script imports the identity into a temporary keychain for codesign and removes it after signing. It does not grant system trust. A missing or expired key in that directory stops packaging. Setting `RIKKA_DEVELOPER_ID` takes precedence for distribution builds.

A local signature does not provide notarization or Gatekeeper approval. Recheck Accessibility when changing the signing identity or bundle ID. The Windows test binary is unsigned.


### Idle capture checks

Local input events still wake the native hook directly. Incoming focus changes signal the Mac run loop or Windows message queue. The idle watchdog uses 100 ms, while active input, dragging and pending deadlines retain their fast checks. Disabling full-screen protection stops its periodic foreground probes.

On macOS, compare the two watchdog intervals without installing input hooks:

```sh
cargo test --locked -p rikka-input measure_idle_watchdog -- --ignored --nocapture
```

This counts timer expirations in an isolated run loop. For system power measurements, compare the same paired machines and network with identical display brightness, clipboard settings, and foreground apps.

### Local builds and rollback

Open the DMG and drag Rikka into Applications on Apple Silicon or Intel Macs. The MSI defaults to the current user's local Programs folder. Choose a writable installation folder, confirm the location, then select **Open Rikka** or use the Start menu shortcut. Quit Rikka before changing builds. Keep the previous ZIP for each platform. To roll back a compatible test build, quit both copies, extract the previous ZIP into a fresh folder and run that version on both computers. Uninstall the MSI first if switching to a portable build on Windows. Do not remove the application data folder. A settings export cannot reverse a database migration.

### GitHub updates

In an update-enabled Mac app, Windows MSI installation or complete Windows portable folder, open **General → Update channel**. Stable is the default. Beta includes both pre-releases and stable releases. Rikka remembers the choice on this computer, checks on startup, and offers **Check for Updates**. On a Beta build, select **Stable → Return to Stable**. Selecting the channel alone never installs an older version. If the latest stable release is older and supports returning, review the version numbers and confirm **Download and revert**. If Stable is newer, the normal upgrade flow applies. Finish file transfers first. Some Beta features or settings may be unavailable after returning.

Before installing an earlier version, Rikka saves a local database snapshot as `before-stable.db` beside `rikka.db`. It contains private device and pairing data. Keep it private. A subsequent return replaces the previous snapshot. This snapshot is for manual recovery. A return does not restore previous settings automatically.

Windows MSI installations support online updates starting with 0.1.6 Beta 3. Quit Beta 1 or Beta 2 and run a newer MSI once, selecting your existing installation folder. For later updates, finish active transfers and choose **Download and restart**. Rikka checks the signed manifest, downloads the MSI and verifies its size and SHA-256. A separate worker rechecks the package, waits for Rikka to exit, runs Windows Installer in the existing folder and reopens Rikka. Windows may occasionally require a restart.

After you confirm an update, Rikka records the current version, target version and stage locally. If the same version starts with an unfinished attempt, **Check Again** requests a fresh signed update on the selected channel. **Later** dismisses the reminder. The receipt never authorizes installation. A new version clears the old reminder.

An MSI download retries selected transient network failures up to twice. Each retry starts a fresh download. A verification failure stops the attempt. If the worker fails to acknowledge readiness within 60 seconds, Rikka stays open. If Windows Installer cancels or fails, the worker tries to reopen the existing installation. A requested reboot defers relaunch. If Rikka cannot reopen, use the official MSI to repair it. This mechanism does not downgrade an installed version or revert application data.

Keep the Windows portable app in its own folder. NSH replaces that folder's contents. The standalone EXE and unconfigured development builds have no update feed. See the [release guide](release/README.md) for signing and publishing.
