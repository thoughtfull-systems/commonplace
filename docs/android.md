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
- **Inbox** shows one queued note at a time. **Skip** leaves it queued for later. **Keep memo** or **Process** clears the flag. **Make task** and **Make project** also clear it and open the converted note.
- **New** creates a memo, task or project directly in the device’s default space, outside Inbox. In a project, **Add task** creates the task in the project’s space.
- **All** searches across kinds. Use the **All notes** menu to show just memos, tasks, projects or Trash. Markdown edits autosave. If a peer changed the body while you were typing, use **Save a copy in Inbox** to keep your draft.

## Work from a project

1. Open a task and use **Edit details** to select a project in its space. A task with no project stands alone. Open a project to check off tasks, add another step, or use **Move** next to a task to reorder it.
2. Set a schedule, deadline or list in **Edit details**. The phone’s local calendar determines today. The project and each task keep independent dates and lists.
3. Under **Waiting for**, choose **Something** for a reason such as “Delivery”, or **A task** for one prerequisite. Choose **None** to clear a wait. Completing the prerequisite lifts the block automatically.
4. **Execute** shows available projects and standalone tasks. A project task gets an individual row when its own schedule or deadline brings it into view. Check the box next to a row to complete it.
5. **Plan** shows the notes set aside with **Actions → Add to Plan** and active projects without a next action. Completing a project’s last task leaves the project open. Complete the project separately or give it another task.
6. **Review** groups open projects, waiting items, dates and deadlines, Someday, Maybe and work completed over the last seven days.

## Link and move notes

In the editor, select text and tap **Insert link** to use the selection as a Markdown link label. Without a selection, the target’s title becomes the label. Follow **Links** or **Backlinks** below the body, then use Android Back to return. **Copy link** puts the stable note URI on the clipboard.

**Actions** lets you convert a memo to a task or project, promote a task to a project, or return a note to Inbox. Conversions preserve the ID, body and referring links. **Move to space** preserves those links too. Moving a project takes all its tasks along. To move a task separately, first clear its project under **Edit details**. A device missing the destination space will show the link as unavailable.

**Make a copy** gives the new note a separate ID. Copying a project starts its copied tasks incomplete. Archived notes stay searchable in **All**. To restore a trashed note, select **All → All notes → Trash**. Archiving and trashing a project also affect its tasks.

## Pair with a Linux peer

1. Start Commonplace on Linux and connect both devices to the same local network. On Linux, run `commonplace invite --qr` to invite the phone to the default space. For another space, supply its ID after `invite`.
2. On Android open **Spaces & sync**, choose **Scan QR code**, and review the invite before tapping **Join**. You can also paste an invite. Keep it private. It grants access to the space once and expires in ten minutes.
3. Check **Capture default** on the phone. Use **Make default** for the joined space if needed. You can also create a space on Android and use **Invite** to pair another device.
4. Capture a memo offline and reconnect. Open the app or tap **Sync now**. Look for the note with `commonplace inbox`, then edit it with `commonplace edit ID 'Updated text'`. Check the updated note on the phone.

Data changes trigger sync while the process is running. WorkManager periodically requests catch-up when a network is available. Android can delay background work. Opening the app requests another pass. **Unpair** stops exchanges with the selected peer for that space and keeps the existing local data.

## Verify without a phone

The JVM tests load the host Rust library through the generated Kotlin API. They check conversion, Markdown links, offline moves across restart, project tasks and the focused views. To also exercise offline capture, a restart of an isolated Linux service, Inbox delivery, a CLI edit and a project move between two paired spaces, build the current Linux binary first. Then run

```sh
COMMONPLACE_TEST_CLI="$PWD/target/debug/commonplace" \
  devenv --profile android shell -- android/build.sh testDebugUnitTest --rerun
```

These optional tests use temporary libraries and require permission to bind local network sockets. For the native Android loader and persistence test, select an isolated emulator before running `devenv --profile android shell -- android/build.sh connectedDebugAndroidTest`.

### If pairing times out

Update both devices and quit and reopen the Linux app before creating a fresh invitation. Closing just the main window leaves the previous executable running. Keep both apps open. When the direct connection stalls, Commonplace asks the inviter to connect back using local discovery. This requires Wi-Fi that allows multicast discovery and traffic between clients. A guest network can block both.

If discovery is unavailable, invite from the device that accepts incoming UDP. For a Linux peer with a fixed port, see [the service guide](nix.md). Invitations share the space on the inviting device. Two independently created spaces named Personal have different IDs.
