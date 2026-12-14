# Orvyn Pointer

This experimental command shares the mouse attached to a Mac with one Windows desktop. Each computer should have one active display. The Mac remains the controller throughout. The NSH preview is separate.

## Start a session

Use a trusted private network. Allow the launching terminal in macOS System Settings → Privacy & Security → Accessibility, then quit and reopen it. The Mac listens on TCP and UDP port 49752 on all IPv4 interfaces for one peer. Keep this port off the public internet. Run both sides as normal users.

1. On macOS, run `cargo run --locked --release -p orvyn-pointer -- --hz 500`. Add `--left` if the Windows display sits to the left. The default is right.
2. On Windows, run `cargo run --locked --release -p orvyn-pointer -- 192.168.3.3` with the Mac's current Wi-Fi IPv4 address. Start within three minutes of the Mac listener opening. Build beforehand with `cargo build --release --locked -p orvyn-pointer` if needed.
3. Check the peer addresses. Enter the six digits displayed by **the other computer** on each computer within 90 seconds. Each screen has its own code. Press Enter with a blank line to cancel. A mismatch ends the session. Restart both programs to retry.
4. Push the Mac cursor through the shared edge. Move back through the same edge to return. Release any pressed buttons before crossing. Left, right, middle, vertical scroll and dragging within Windows are supported. Keep the Windows mouse idle during use.
5. Press Esc on either computer to end the session, or Ctrl+C in the terminal. Esc also reaches the local app. The Mac restores its cursor and Windows attempts to release held buttons on normal shutdown or detected link loss. A forced process kill can bypass cleanup.

## What to test

Try several crossings at different heights, single and double clicks in a blank document, slow selection, fast circles, scrolling, and return. In a disposable window, test Esc during a drag and a short Wi-Fi interruption. Check for stuck buttons or a hidden pointer. Avoid elevated or secure desktops. If Windows blocks input, stop sharing.

The rate is a startup limit for movement datagrams, adjustable from 125 to 8000 Hz, default 500. Actual throughput depends on the device, macOS event coalescing, scheduling and the link. The sender replaces intermediate positions between deadlines and sleeps while idle. Try 250, 500 and 1000 first. Each Mac delta unit maps to one Windows pixel. Keyboard sharing, cross-computer drag and drop, and physical display input switching are outside this build.

## Transport

TCP delivers only a temporary public certificate. The two role-specific pairing codes come from the QUIC TLS exporter. Compare them out of band on your own screens every time. There is no persistent trust or background service. Movement uses absolute snapshots in QUIC datagrams. An ordered stream carries focus changes, button transitions, scrolling and a final position after 18 ms of inactivity. The receiver ignores stale focus epochs and defers future movement across button transitions. The QUIC idle timeout is configured for 1.5 seconds with 250 ms keepalives.
