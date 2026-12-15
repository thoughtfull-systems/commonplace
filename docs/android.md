# Commonplace for Android

The Compose client uses the shared Rust library through UniFFI. It opens an empty library in the app's private storage and keeps it independent from both the original Android app and the production build. The debug ID is `systems.thoughtfull.commonplace.next.dev`.

## Build

From the repository root, run

```sh
devenv --profile android shell -- android/build.sh
```

The Android profile supplies Gradle, JDK 17, SDK 36, NDK 28.2.13676358, cargo-ndk and the two Android Rust targets. The first build resolves Gradle and Cargo dependencies. The script generates Kotlin bindings from the Rust library, builds the native code for arm64-v8a and x86_64, assembles the debug APK, runs JVM tests and checks Android lint. The APK is at `android/app/build/outputs/apk/debug/app-debug.apk`. Android 8 or newer is required.

## Capture and edit

- Open **Commonplace Dev** and tap **Capture**. You can also share plain text from another app, long-press the launcher icon for **Quick capture**, or add its tile from the Quick Settings editor.
- **Save memo** writes to the device's default space even if you were browsing another space. This works offline. The first line supplies the title.
- **Inbox** shows one capture at a time. **Skip** moves on for this pass. **Keep memo** removes the Inbox flag and keeps the memo available under **All memos**.
- Open **All memos** to search, edit Markdown or send an item back to Inbox. Edits autosave. If a peer changed the body while you were typing, use **Save a copy** to keep your draft as another capture.
- **Copy link** copies the stable note URI. Android can open these links, subject to support from the app displaying the link.

## Pair with a Linux peer

1. Start Commonplace on Linux and connect both devices to the same local network. On Linux, run `commonplace invite --qr` to invite the phone to the default space. For another space, supply its ID after `invite`.
2. On Android open **Spaces & sync**, choose **Scan QR code**, and review the invite before tapping **Join**. You can also paste an invite. Keep it private. It grants access to the space once and expires in ten minutes.
3. Check **Capture default** on the phone. Use **Make default** for the joined space if needed. You can also create a space on Android and use **Invite** to pair another device.
4. Capture a memo offline and reconnect. Open the app or tap **Sync now**. Look for the note with `commonplace inbox`, then edit it with `commonplace edit ID 'Updated text'`. Check the updated note on the phone.

Data changes trigger sync while the process is running. WorkManager periodically requests catch-up when a network is available. Android can delay background work. Opening the app requests another pass. **Unpair** stops exchanges with the selected peer for that space and keeps the existing local data.

## Verify without a phone

The regular JVM tests load the host Rust library through the generated Kotlin API. To also exercise offline capture, a restart of an isolated Linux service, Inbox delivery and the CLI edit round trip, build the Linux binary first. Then run

```sh
COMMONPLACE_TEST_CLI="$PWD/target/debug/commonplace" \
  devenv --profile android shell -- android/build.sh testDebugUnitTest --rerun
```

This optional test uses temporary libraries and local sockets. It requires permission to bind network sockets. For the native Android loader and persistence test, select an isolated emulator before running `devenv --profile android shell -- android/build.sh connectedDebugAndroidTest`.

### If pairing times out

Update both devices and quit and reopen the Linux app before creating a fresh invitation. Closing just the main window leaves the previous executable running. Keep both apps open. When the direct connection stalls, Commonplace asks the inviter to connect back using local discovery. This requires Wi-Fi that allows multicast discovery and traffic between clients. A guest network can block both.

If discovery is unavailable, invite from the device that accepts incoming UDP. For a Linux peer with a fixed port, see [the service guide](nix.md). Invitations share the space on the inviting device. Two independently created spaces named Personal have different IDs.
