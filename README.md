<p align="center">
  <img src="docs/logo.svg" width="128" alt="WifiPaster logo">
</p>

<h1 align="center">WifiPaster</h1>

<p align="center">Copy on one device, paste on another, and send files, over your own Wi-Fi.<br>No cloud, no account, no webpage.</p>

## What it does
- **Text clipboard:** copy on a computer, paste on your other devices.
- **Files:** send from computer or phone. Phones ask you to Accept or Decline.
- **Private:** only paired devices can connect, and traffic is encrypted.

| Device | Status |
|---|---|
| Linux computer | Works. Tested on Ubuntu with GNOME. |
| Android 9 or newer | Built. Tested mostly on an emulator. |
| Windows, macOS | Code written, never built or run. |
| iPhone | Not built. |

## Install on a computer
You need [Rust](https://rustup.rs) and a C compiler. On Linux, background start uses systemd.

    git clone https://github.com/VidhuPrakash/wifi-paster.git
    cd wifi-paster
    cargo install --path apps/cli
    wifipaster start

`start` also makes it run at every login. `wifipaster stop` ends that.

## Install on a phone
1. Get the APK from [Releases](https://github.com/VidhuPrakash/wifi-paster/releases), or [build it](#build-from-source).
2. Open it on the phone. Allow "Install unknown apps" if asked. If Play Protect warns, choose "More details", then "Install anyway".
3. Open WifiPaster and tap the power button. Allow the permissions it asks for.

## Pair your devices
Both devices must be on the same Wi-Fi.

**Phone and computer**
1. On the computer run `wifipaster pair`. It shows a QR code, valid for 5 minutes.
2. On the phone tap **Pair**, then **Scan QR**.
3. If scanning fails, type the code and the address shown on the computer.

**Two computers**
1. On the first run `wifipaster pair`.
2. On the second, within 5 minutes, run `wifipaster pair CODE`.
3. If it is not found, add `--ip ADDRESS` (the first computer prints it).

## Use it

### Clipboard
- **From a computer:** just copy. It is sent by itself.
- **From a phone:** Android only lets the open app read the clipboard. Copy, then open WifiPaster (copies from the last 2 minutes go by themselves), or tap **Send my clipboard**, or use **Share**. Shared text is sent when you tap **Send**.

### Files
- **From a computer:** run `wifipaster send`. A file window opens. On Linux it needs `zenity` or `kdialog`.
- To send a folder, or skip the window: `wifipaster send PATH...`
- With two or more paired devices add `--to NAME`.
- **From a phone:** tap a device circle, or use **Share** and then tap a device.

Phones save received files in `Downloads/WifiPaster`. Computers save them in `~/Downloads` and accept files from paired devices without asking.

## Commands

| Command | What it does |
|---|---|
| `wifipaster start` | Run in the background, also after reboot |
| `wifipaster stop` | Stop it |
| `wifipaster status` | Is it running? |
| `wifipaster pair` | Show a one-time code for another device |
| `wifipaster pair CODE [--ip ADDR]` | Join using that code |
| `wifipaster devices` | List paired devices |
| `wifipaster remove NAME` | Forget a device (also run it on the other one) |
| `wifipaster send [PATH...] [--to NAME]` | Send files or folders |

## Troubleshooting
- **Devices cannot reach each other:** allow TCP 47823 and UDP 5353 in the firewall. With `ufw`, replace the range with your network:

      sudo ufw allow from 192.168.1.0/24 to any port 47823 proto tcp
      sudo ufw allow from 192.168.1.0/24 to any port 5353 proto udp

- **Still nothing:** some guest and office Wi-Fi blocks devices from seeing each other.
- **Computer logs (Linux):** `journalctl --user -u wifipaster`
- **Uninstall:** `wifipaster stop`, then `cargo uninstall wifipaster`.

## Limits
- Text copied while a computer is off is not delivered later.
- A phone fetches the latest copy when it wakes, if it was made in the last 10 minutes.
- Android hides what you copy while the app is closed. So a computer copy made shortly before can replace a newer phone copy that was not sent yet.
- Speed between two real devices has not been measured.

## Build from source
Layout (Turborepo monorepo):

    apps/cli              computer program
    apps/mobile           Android app (React Native)
    crates/core           sync, pairing, encryption, file transfer
    crates/mobile-bridge  connects the app to the core

Tests and checks need Rust, Node 22.11 or newer, and npm:

    npm install
    npm test
    npm run lint

The Android app also needs a Linux x86_64 machine, JDK 17, the Android SDK with NDK 27.1.12297006, and:

    rustup target add aarch64-linux-android x86_64-linux-android
    export ANDROID_HOME=$HOME/Android/Sdk
    npm run apk

Output: `apps/mobile/android/app/build/outputs/apk/release/app-release.apk`. Without your own key it is signed with the debug key: fine for testing, not for publishing.

## Publish a release
1. Make your signing key once. It asks you for a password. Back up the file and password: without them you cannot update the app.

       keytool -genkeypair -v -keystore ~/wifipaster-release.keystore -alias wifipaster -keyalg RSA -keysize 2048 -validity 10000

2. Add to `~/.gradle/gradle.properties` (outside the repo):

       WIFIPASTER_STORE_FILE=/home/YOU/wifipaster-release.keystore
       WIFIPASTER_STORE_PASSWORD=your password
       WIFIPASTER_KEY_ALIAS=wifipaster
       WIFIPASTER_KEY_PASSWORD=your password

3. Raise `versionCode` and `versionName` in `apps/mobile/android/app/build.gradle`, then `npm run apk`.
4. Publish it on GitHub:

       gh release create v1.0 apps/mobile/android/app/build/outputs/apk/release/app-release.apk --title v1.0 --notes "First release"

A phone with the debug-signed app must uninstall it first, then pair again.

For Google Play, upload an app bundle instead (`./gradlew bundleRelease` in `apps/mobile/android`). You need a Play developer account. Store icon: `apps/mobile/assets/icon-512.png`.
