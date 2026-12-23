# wifipaster

Copy on one device, paste on another, and send files, over your own Wi-Fi. No cloud, no webpage.

## Layout (Turborepo monorepo)
    apps/cli              computer program (Linux, Windows, macOS)
    apps/mobile           Android app (React Native)
    crates/core           sync, pairing, encryption, file transfer
    crates/mobile-bridge  connects the app to the core

    npm install
    npm test        # all tests
    npm run lint    # all checks
    export ANDROID_HOME=$HOME/Android/Sdk
    npm run apk     # Android app, needs the Android SDK and NDK

The app is written to `apps/mobile/android/app/build/outputs/apk/release/app-release.apk`.
It is signed with the debug key: fine for your own phone, not for an app store.

Building for Android also needs:

    rustup target add aarch64-linux-android x86_64-linux-android

## Computers
    cargo install --path apps/cli
    wifipaster start

`start` also makes it run at every login. `wifipaster stop` ends that.

Pair two computers once. On the first:

    wifipaster pair

On the second, within 5 minutes:

    wifipaster pair CODE

If it is not found, add `--ip ADDRESS` (the first computer prints it).

Send files from a computer:

    wifipaster send

A file window opens; pick one or more files. To skip the window, or to send a folder, name it: `wifipaster send PATH...`. With two or more paired devices add `--to NAME`. On Linux the window needs `zenity` or `kdialog`.

Other commands: `devices`, `remove NAME`, `status`.

## Phone (Android 9 or newer)
1. Install the APK, open it, switch it on.
2. On a computer run `wifipaster pair`. On the phone tap "Pair a device", then "Scan QR".

- Text copied on a computer lands on the phone's clipboard by itself.
- Android only lets the open app read the clipboard. To send from the phone: copy, then open the app (copies from the last 2 minutes go by themselves), or tap "Send my clipboard", or use Share.
- Text shared from another app is sent when you tap Send.
- Files: tap a device circle, or use Share and then tap a device. Incoming files ask you to Accept or Decline, and are saved in Downloads/WifiPaster.

## Good to know
- Only paired devices can connect. Traffic is encrypted. Paired computers accept your files without asking.
- Removing a device applies to this device. Run remove on the other one too.
- If devices cannot reach each other, allow TCP 47823 and UDP 5353 in the firewall. Some guest and office Wi-Fi blocks devices from seeing each other.
- Text copied while a computer is off is not delivered later. A phone fetches the latest copy when it wakes, if it was made in the last 10 minutes.
- Android hides what you copy while the app is closed. So a computer copy made shortly before can replace a newer phone copy that was not sent yet.

## Not tested or not built
- iPhone: not built. It needs a Mac.
- Windows, macOS: never built or run.
- Speed between two real devices: not measured.

## Release the APK
1. Make your signing key once. It asks you for a password. Back up the file and password: without them you cannot update the app.

       keytool -genkeypair -v -keystore ~/wifipaster-release.keystore -alias wifipaster -keyalg RSA -keysize 2048 -validity 10000

2. Add to `~/.gradle/gradle.properties` (outside the repo):

       WIFIPASTER_STORE_FILE=/home/YOU/wifipaster-release.keystore
       WIFIPASTER_STORE_PASSWORD=your password
       WIFIPASTER_KEY_ALIAS=wifipaster
       WIFIPASTER_KEY_PASSWORD=your password

3. Raise `versionCode` and `versionName` in `apps/mobile/android/app/build.gradle`, then `npm run apk`.
4. Share `apps/mobile/android/app/build/outputs/apk/release/app-release.apk`.

A phone with the debug-signed app must uninstall it first, then pair again.

For Google Play, upload an app bundle instead (`./gradlew bundleRelease` in `apps/mobile/android`). You need a Play developer account. Store icon: `apps/mobile/assets/icon-512.png`.
