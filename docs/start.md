# Your first crossing

Put a Mac and a PC side by side. Start with one visible display on each and a text editor open on the second computer. You can use two Macs or two Windows PCs too.

## Install and pair

1. Download Rikka for each computer from the [Rikka website](https://rikka.tsukiyooo.com/#download) or [GitHub Releases](https://github.com/tsukiyolab/rikka/releases/latest).
   - **macOS** — Drag Rikka from the DMG into Applications and start it there. This build is not notarized.
   - **Windows x64** — Run the MSI or extract the entire portable ZIP into its own folder. The Windows build is unsigned.
   - Review the [first-launch instructions](../README.md#installation-and-first-launch-warnings) if the publisher cannot be verified. Stop if the file is reported as damaged or malicious.
2. Open both apps on a private LAN. Different releases work together when their protocols are compatible. If Devices reports a protocol mismatch, update the indicated computer. Allow local network access on the Mac and private network access on Windows if prompted. Choose whether to launch at login. **Pair later** lets you pair later.
3. On the Mac, allow the installed copy of Rikka in **System Settings → Privacy & Security → Accessibility**. Rikka detects the grant automatically. [Review what pairing allows](privacy.md) before continuing.
4. Select **Devices → Pair** next to the other computer (or use **Connect by IP** if mDNS is blocked on your network). Check all six digits on both screens. If they match and you expected the request, select **Codes Match** on both within 90 seconds. Otherwise cancel.

You should see **Connected**. A paired computer can control yours by default. For one-way control, open **Sharing** on the computer with your physical mouse and disable **Allow control of this Mac or PC** for the other computer.

For a third computer, pair it with the computer that has your physical keyboard and mouse. To let the two others pair directly without another code check, use **Connect** under **Devices → Connect your computers to each other**. Only do this if both can safely share input and clipboard data.

## Move, type and return

In **Workspace**, drag the second computer to the side where it sits on your desk. Touching screens have a blue edge. Move your physical mouse through the middle of that edge. Click in the editor, type a few words and move back through the opposite edge. You can start from either machine if both allow control.

Arrange monitors attached to the same computer in its system display settings. Rikka moves each computer as a group. Use the workspace name menu to **Save as new workspace…** and switch between saved arrangements. [Display inputs, window placement and automation](../apps/desktop/README.md) have additional hardware and permission requirements.

## Try sharing

- **Clipboard** — New pairings share text, images and files by default. Check **Sharing** on both devices. Copy a small file in Finder or Explorer, then paste into a folder on the other computer. With compatible versions, file contents transfer when an app requests them. [How clipboard sharing works](privacy.md#when-data-leaves-your-computer).
- **A folder** — In **File transfer**, choose **Folder** on the destination’s card. If prompted, select **Accept** on the receiving computer. Use **Show in folder** when verification finishes.
- **A break** — Closing the window leaves Rikka running. Use **Pause Mouse and Keyboard** in the tray to stop input alone. **Pause All Sharing** disconnects devices and cancels active transfers. **Resume Sharing** keeps your pairings. Quit from the tray to stop discovery too.

## Daily controls

- **Sharing** lets you customize keys, forward supported gestures and lock the pointer to a full-screen app. Set a switch shortcut if you prefer to change computers without using screen edges.
- Enable **Sync lock screen** on the computers you want to lock together. Test the interaction before relying on it.
- **Devices → Wake** appears for an offline trusted computer with a cached network hardware address. Wake-on-LAN also depends on the computer, firmware, power state and network.
- For a shared physical monitor, [check compatibility](https://rikka.tsukiyooo.com/compatibility/) before configuring its inputs.

## Troubleshooting

| Symptom | First things to check |
| --- | --- |
| Local network blocked on Mac | Allow Rikka in **System Settings → Privacy & Security → Local Network**. Rikka checks again automatically. If the switch is already on after an upgrade, toggle it off and on, then rescan. |
| No nearby computer | Choose **Devices → Rescan** to restart both discovery and advertising without disconnecting an active session. Both apps need a private IPv4 network with multicast DNS and direct UDP. Check guest isolation, VPN routing and per-app firewall rules. |
| Connected but stuck at the edge | Check pause status and per-device permissions on both sides. Align the screens without a gap. Avoid protected corners and leave full-screen or relative game mode. |
| macOS already lists Rikka as allowed | Quit Rikka. Remove the stale Accessibility entry, add the copy in Applications, enable it and reopen it. |
| Pointer moves but typing fails | Enable **Keyboard follows mouse** on both sides. Click a normal text field. Windows can block elevated windows. |
| Unsteady over Wi-Fi | Start with 500 Hz in **Sharing**. Try a lower rate and compare the same movement. Network round-trip time alone does not measure pointer latency. |
| Shared monitor shows another computer | Check the monitor’s actual input. Refresh displays after a manual switch. A missing DDC reply alone cannot identify which computer is visible. |
| Rikka opens paused after a crash | Check the desk and choose **Resume** to restart connections. Quit from the tray if you want to stay paused. |

## Updates

Finish transfers and update both computers. Choose **General → Update channel → Beta** for pre-releases, then **Check for Updates → Download and restart**. Stable is the default. Switching back waits for a newer stable build. It does not downgrade. Windows MSI builds before 0.1.6 Beta 3 need a manual MSI upgrade once. If an update was interrupted, reopen Rikka and choose **Check Again** when offered. See [installation and recovery details](../apps/desktop/README.md#github-updates).

## Report a problem

Reproduce the issue, then choose **General → Diagnostic log → Export Log** before quitting. Review the text before sharing it. In a [public issue](https://github.com/tsukiyolab/rikka/issues/new), include both app and OS versions, installation type, network type, direction of travel, steps and expected versus actual behavior. Use labels such as A and B. Omit pairing codes, addresses, real device names, filenames, screenshots with personal data and private keys. Never post a database or identity file.
