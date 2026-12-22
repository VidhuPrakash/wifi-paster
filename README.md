# wifipaster

Copy on one computer, paste on another, and send files, over your own Wi-Fi. No cloud, no webpage.

## Install
    cargo install --path cli

Run this on each computer. Then, on each:

    wifipaster start

## Pair two computers (once)
On the first:

    wifipaster pair

On the second, within 5 minutes:

    wifipaster pair CODE

If it is not found, add `--ip ADDRESS` (the first computer prints it).

## Use
- Copy and paste as usual. Text up to 1 MB syncs by itself.
- `wifipaster send photo.jpg folder --to NAME` sends to the other computer's Downloads.
- `wifipaster devices`, `remove NAME`, `status`, `stop`.

`start` also makes it run at every login. `stop` ends that.

## Good to know
- Only paired devices can connect. Traffic is encrypted. Paired computers accept your files without asking.
- Removing a device applies to this computer. Run `remove` on the other one too.
- If devices cannot reach each other, allow TCP 47823 and UDP 5353 in the firewall. Some guest and office Wi-Fi blocks devices from seeing each other.
- Text copied while the other computer is off is not delivered later.

## Status
- Linux: tested on one machine (two copies side by side).
- Windows, macOS: written, never built or run.
- Android, iPhone: not built yet.
- Speed between two real computers: not measured yet.
