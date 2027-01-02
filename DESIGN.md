# Workspace interaction inventory

Reuse desktop theme tokens, NSH controls and existing sidebar. The shared snapshot owns connectivity, permissions and transfers. The window owns the selected peer, overlay, and transient drag feedback. Keyboard users can open the named device button, navigate controls with Tab and dismiss with Escape. Keep the existing layout editor for non-drag placement.

| Change | Response | Reduced motion |
| --- | --- | --- |
| Toolbar and device actions | Existing quiet hover, focus ring and pressed treatment | Keep contrast |
| Open and close device controls | Place beside target, native dismissal, no canvas movement | Instant |
| Arrange | Existing pointer-bound pan, snap preview, clear on cancel | Direct manipulation |
| File enter and leave | Highlight the eligible target, clear on leave or drop | Instant |
| Transfer and connection changes | Update text in place, no polling or looping animation | Same |
| Pause or lock | Native confirmation before broad actions | Same |
| Peer popover | System backdrop and rim while open, native dismissal | Instant dismissal |
| Device transfer | Quantized progress below the target when space allows, percentage in the file row when space is tight | Instant |
| Retry | Explicit resend of a failed manual offer, scoped to the original job | Instant |
| Peer actions | Fade in and out over 120 ms on the native popup surface | Instant when reduced motion is enabled |
| Monitor and audio controls | Stable rows, focus ring, hover tint and immediate command feedback | No layout animation |
| Sidebar | Static wash over the existing system backdrop | No animation |
