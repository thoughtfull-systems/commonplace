# Commonplace for Android

The Compose client uses the shared Rust library through UniFFI. It opens an empty library in the app's private storage and keeps it independent from both the original Android app and the production build. The debug ID is `systems.thoughtfull.commonplace.next.dev`.

## Build

From the repository root, run

```sh
devenv --profile android shell -- android/build.sh
```

The Android profile supplies Gradle, JDK 17, SDK 36, NDK 28.2.13676358, cargo-ndk and the two Android Rust targets. The first build resolves Gradle and Cargo dependencies. The script generates Kotlin bindings from the Rust library, builds the native code for arm64-v8a and x86_64, assembles the debug APK, runs JVM tests and checks Android lint. The APK is at `android/app/build/outputs/apk/debug/app-debug.apk`. Android 8 or newer is required.

## Production install

From the repository root, enter the Android environment with `devenv --profile android shell`. If you already have a release key, reuse it. Otherwise create one once, outside the repository.

```sh
(umask 077
 mkdir -p "$HOME/.local/share/commonplace-next/signing"
 keytool -genkeypair -storetype PKCS12 \
   -keystore "$HOME/.local/share/commonplace-next/signing/release.p12" \
   -alias commonplace -keyalg RSA -keysize 4096 -validity 36500)
```

Back up the keystore and its password. Keep using the same key for updates so Android can retain your production app data. For a different keystore or alias, set `COMMONPLACE_ANDROID_KEYSTORE` or `COMMONPLACE_ANDROID_KEY_ALIAS`. The signer prompts for the password.

Connect your phone with USB debugging enabled and authorize the computer on the phone. From the repository root, run

```sh
devenv --profile android shell -- commonplace-android-install
```

Inside the Android shell you can run `commonplace-android-install` directly. The command builds the release APK, signs it, verifies its signature and alignment, and runs `adb install -r`. Set `ANDROID_SERIAL` if more than one device is connected. Pass `--build-only` to sign and verify the APK without connecting a phone. The signed APK is at `android/app/build/outputs/apk/release/commonplace.apk` and can also be sideloaded from the phone.

Production uses `systems.thoughtfull.commonplace.next` and can run alongside Commonplace Dev. It starts with its own library. Pair the production app with a device holding your spaces to sync them over.

## Capture and edit

- Open **Commonplace Dev** and tap **Capture**. You can also share plain text from another app, long-press the launcher icon for **Quick capture**, or add its tile from the Quick Settings editor.
- **Save memo** writes to the device's default space even if you were browsing another space. This works offline. The first line supplies the title.
- Tap **Inbox** in the bottom tab bar for a full-screen pass through the queue, one note at a time. Edit the Markdown and choose Memo, Task or Project. Set the work fields before tapping **Process**, **Skip**, **Archive**, or **Trash** to advance. **Exit** saves changes to the current item, leaves it queued, and returns to your workspace.
- **Memos → New memo** and **Tasks → New work** create notes outside Inbox in the capture default. In a project, tap **Add a task**, type a title and press Next or Enter. The field stays ready for another task in the same project.
- The live editor autosaves Markdown. Edit the title on the first line. The editor hides Markdown punctuation until the caret touches it. Tap checklist boxes to toggle them. The keyboard row includes indentation, item movement, formatting, undo and redo. Tables, math, and Mermaid diagrams appear inline. Enter continues Markdown lists, including inside a list table. **More → Trash** opens trashed notes.

If a save fails, tap **Retry** or **Recover**. **Keep editing** returns to your draft. **Save copy** makes a separate memo in Inbox and reloads the stored version. **Discard edits** reloads the stored version directly. In a project, recovery applies to the named task or project. You can resolve each draft separately.

## Web articles, YouTube videos and PDFs

Pair the space where the [Firefox clipper](../firefox/README.md) saves articles. Open **Memos**, then tap an article to read it with inline images. Tap the text to edit it. Tap an image to open its note, then use **Actions → Make standalone image** to list it separately. With **On demand**, opening the note requests missing pictures from a connected peer and caches them for offline reading. Use **Full copy** to sync all the pictures ahead of time.

YouTube clips appear as articles. Search for words from the transcript and open the note. Tap a timestamp to open the video at the matching point in YouTube or your browser. The transcript itself is available offline after sync.

Web PDFs appear as file notes in **Memos**. Tap one to read and highlight it. The note pane links back to the source in Firefox or your default browser. With **On demand**, open the PDF while a paired device with the file is reachable to keep an offline copy.

## Files and images

Use **Memos → Import** to pick a file, or share one file to Commonplace from another app and tap **Save file**. Both add a copy directly alongside your memos in the device’s default space. The filename supplies the initial title unless you include a note with the share. Edit the Markdown independently of the file or explicitly queue the note in Inbox. To give a PDF a reading deadline, create a task and link to the PDF note.

Open a file note to see its attachment. On wider screens the Markdown note appears beside the attachment and can be hidden. On a phone, use **Show notes** and **Show file** to switch between them. Available images and PDFs have a built-in viewer. **Open externally** for PDFs and **Open** for other files pass a read-only copy to an installed viewer. **Share** sends a copy of the file without the Markdown. To revisit files in spaced review, set the kind filter to **File**.

### Reading and highlighting PDFs

PDFs open with notes hidden until you choose **Show notes**. On a wide screen this opens the editable note beside the PDF. On a phone, tap **Show file** to return to the same passage. Commonplace remembers this setting separately for each PDF.

Scroll continuously between pages, tap the arrows to move one page, or tap the page number to jump. Pinch or use the zoom buttons to change magnification. Tap the percentage to fit the page width. Your reading position syncs with the note when you leave the reader, pause the app, or stop scrolling for 30 seconds.

On Android 15 or later and updated Android 12–14 devices with PDF text selection, double-tap a word or press and hold, then drag over text on one page. Tap **Highlight** to save the selection directly as a Markdown note. On scans and devices without PDF text selection, hold and drag to draw a region. **Add quote** lets you enter text for that region.

Tap a mark or choose a passage from **Highlights**, then use **Open note** to edit it or **Copy link** to copy a wikilink to that exact passage. A highlight note's **Show in PDF** link returns to its mark. Highlights appear in **Memos** and have their own spaced review schedule.

Under **More → Spaces & sync**, choose a file policy for each space on this phone. **On demand** is the Android default. Notes sync first and you can edit their Markdown offline. Use **Download** in the attachment pane while a peer holding the file is connected to make it available offline. Opening or sharing a missing file or moving it to another space can also require a connection. **Full copy** downloads files automatically. Switching back to on demand keeps existing copies.

The space shows the number of distinct files available offline. A confirmed backup requires a paired device set to **Full copy** that has reported having those files. Keep both apps open for large transfers. Android can delay background sync.

## Work from a project

1. Tap a task title in the project to edit it in place. Tap it again to close. Double-tap to rename it. The task’s **⋮** menu also lets you rename, reorder or open it separately. **Show completed** brings back checked tasks.
2. Use the controls under the title to complete work, set a schedule, deadline or list, or change a task’s project. Dates in parentheses come from the project. Swipe the controls sideways to reach **Move…** on an inline task. Choose **Search projects** or **Clear**, then tap **Move** to confirm. Tap **Add task notes…** or **Add project notes…** to start writing under the controls. Open **⋮ → Details** or press Ctrl+D for more options. On an external keyboard, Escape closes the inline task.
3. Tap the status under the title, such as **Active**. Type a reason under **Waiting for…** and tap **Set**, or use **Search tasks** to select a prerequisite and tap **Wait for task**. Completing the prerequisite lifts the block automatically. Choosing **Active**, **Someday** or **Maybe** clears the wait.
4. **Tasks → Do** shows available projects and standalone tasks. A project task gets an individual row when its own schedule or deadline brings it into view. Check the box next to a row to complete it.
5. **Plan** shows the notes set aside with **Actions → Add to Plan** and active projects without a next action. Completing a project’s last task leaves the project open. Complete the project separately or give it another task.
6. **Tasks → Views → GTD review** groups open projects, waiting items, dates and deadlines, Someday, Maybe and work completed over the last seven days.

## Link and move notes

Type `[[` or tap **Link** in the keyboard row to search beside the caret. Select text first to give the link a label. Enter chooses the first match or creates a note in the same space if there are no matches. Use the arrows to select another result or the create row. Escape cancels and returns to the editor. An unlabeled link shows its target’s current title. Tap a link to follow it and use Android Back to return. Long-press to edit the source. **Actions → Copy note link** puts the stable note URI on the clipboard.

**Actions** lets you convert a memo to a task or project, promote a task to a project, or return a note to Inbox. Conversions preserve the ID, body and referring links. **Move to space** preserves those links too. Moving a project takes all its tasks along. To move a task separately, first clear its project in the **Project** menu. A device missing the destination space will show the link as unavailable.

**Make a copy** gives the new note a separate ID. Copying a project starts its copied tasks incomplete. Archived notes stay searchable in **All**. To restore a trashed note, select **More → Trash**. Archiving and trashing a project also affect its tasks.

## Recurring work

Choose **Tasks → New work → Recurring task** or use **Add task** in a project and change the kind to **Recurring task**. Write the template, choose the first cycle and repeat interval, then check the preview. **Keep** preserves each missed task, **Jump** resumes on the next matching date, and **Interval** counts from completion or skip.

The first task exists immediately. Leave both offsets blank for an undated task. To wait until the cycle date, set **Scheduled** to `0`. Negative numbers bring dates forward. A payment scheduled two days before the deadline uses `-2` for **Scheduled** and `0` for **Due**.

Tap the checkbox to complete or skip an occurrence with an optional comment. Use **⋮ → Details** on one occurrence to reschedule it. Follow its **Series** link to see previous tasks, edit the recurrence or change the template for future tasks. The series and its occurrences move together.

## Journals

Open **Journals → New journal**. Add reflection questions for Markdown headings and typed questions for numbers, scales, choices, yes/no, minutes, times or short text. Tap a question to edit it and use **Up** to reorder it. Add a daily prompt with one time, or set both **At** and **Until** to choose a random time within a window.

- Open a journal and tap **New entry** to write at any time. Tap the date to backdate it. Unanswered questions may be left blank. An entry goes straight into its journal’s space.
- **Journals** shows pending prompts. Answer, snooze for 15 minutes or skip. **Notify on this device** enables Android notifications for this device only. WorkManager checks roughly every 15 minutes even offline, and Android can delay checks to save power. The app also checks while open.
- The **Journals** tab opens in **Entries**, where you can filter the timeline by journal and date. Select a journal to see its chart above the entries. Numeric measurements use daily means. For choices and yes/no, select an answer to see daily counts.
- **Questions & prompts** edits the journal for future entries. Older entries preserve their question labels and choices. Use **Edit answers and date** on an entry to change its values.

## Spaced review

Choose **More → Spaced review**. Filter by text, kind, space, project or the notes linked from a particular note. Give the filter a name and tap **Save filter** to reuse it on this device. Scheduled, due and recurring tasks are excluded by default. The queue starts with the oldest due group and mixes new notes into today’s group.

Edit Markdown while reviewing. In **Writing**, choose **Fruitful** to revisit sooner or **Unfruitful** for later. In **Learning**, choose **Easy** for later or **Hard** for sooner. Both update the same schedule. **Skip** leaves the schedule alone for this session. **Stop** saves your current edit and ends the session without a rating. On an individual note, use **Actions → Review history** or suspend and resume review.

## Pair with a Linux peer

1. Start Commonplace on Linux and connect both devices to the same local network. On Linux, run `commonplace invite --qr` to invite the phone to the default space. For another space, supply its ID after `invite`.
2. On Android open **More → Spaces & sync**, choose **Scan QR code**, and review the invite before tapping **Join**. You can also paste an invite. Keep it private. It grants access to the space once and expires in ten minutes.
3. Check **Capture default** on the phone. Use **Make default** for the joined space if needed. You can also create a space on Android and use **Invite** to pair another device.
4. Capture a memo offline and reconnect. Open the app or tap **Sync now**. Look for the note with `commonplace inbox`, then edit it with `commonplace edit ID 'Updated text'`. Check the updated note on the phone.

Data changes trigger sync while the process is running. WorkManager periodically requests catch-up when a network is available. Android can delay background work. Opening the app requests another pass. **Unpair** stops exchanges with the selected peer for that space and keeps the existing local data.

In **Spaces & sync**, use **Rename** beside a space to change its name across devices that sync it. Use **Rename** beside a paired device to give it a local name across all your spaces on this phone. Clear the name to show the device ID again.

## Verify without a phone

The JVM tests load the host Rust library through the generated Kotlin API. They check conversion, Markdown links, offline moves across restart, project tasks, focused views, recurrence, journal prompts and answers, saved filters and review schedules. To also exercise Firefox clip sync, inline preview generation, on-demand image downloads, offline capture, a restart of an isolated Linux service, Inbox delivery, a CLI edit, a project move between two paired spaces, journal and review sync, and the next recurring task after completion on Linux, build the current Linux binary first. Then run

```sh
COMMONPLACE_TEST_CLI="$PWD/target/debug/commonplace" \
  devenv --profile android shell -- android/build.sh testDebugUnitTest --rerun
```

These optional tests use temporary libraries and require permission to bind local network sockets. For the native Android loader, persistence and editor interaction tests, select an isolated emulator before running `devenv --profile android shell -- android/build.sh connectedDebugAndroidTest`.

### If pairing times out

Update both devices and quit and reopen the Linux app before creating a fresh invitation. Closing just the main window leaves the previous executable running. Keep both apps open. When the direct connection stalls, Commonplace asks the inviter to connect back using local discovery. This requires Wi-Fi that allows multicast discovery and traffic between clients. A guest network can block both.

If discovery is unavailable, invite from the device that accepts incoming UDP. For a Linux peer with a fixed port, see [the service guide](nix.md). Invitations share the space on the inviting device. Two independently created spaces named Personal have different IDs.
