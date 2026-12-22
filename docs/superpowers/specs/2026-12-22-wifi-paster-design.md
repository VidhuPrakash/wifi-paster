# wifi-paster: design

## Intent
Copy on one device, paste on another, and send files, between devices on the same Wi-Fi. Very fast. No webpage.

## Scope
- Linux, Windows, macOS: background service, controlled from the terminal (start, stop, status, pair, send). Stays on across reboot until stopped.
- Android and iOS: mobile app (later milestone). Phone systems limit background work, so phones are not fully automatic.
- Text sync (1 MB cap) and file or folder transfer (no size cap).
- Not included: cloud, accounts, clipboard history.

## Security
- Only devices you paired can connect. Traffic is encrypted and authenticated.
- A one-time pairing code (expires in 5 minutes) introduces devices. Each device's own key is then pinned, so one can be removed alone.
- PCs accept files automatically from paired devices. Files land in Downloads, never overwrite, never escape that folder.
- Clips marked secret by password managers are skipped where the OS exposes the mark.

## Speed
Direct device to device over the local network. Target (proposed): large files at 90% or more of `iperf3` on the same link.

## Risk
GNOME on Wayland may block background clipboard access. Plan Task 1 tests this before any Linux clipboard work.

## Testing
Linux is tested on this machine. Windows, macOS and iOS are untested until run there.
