# Commonplace

A private, local-first notebook for one person across multiple devices. The first working milestone is **quick capture**. Everything you capture becomes a Markdown memo in the Inbox of this device’s default space. You can edit, search, keep, and requeue it offline.

The [reboot plan](REBOOT.md) covers the later work, including tasks, projects, journals, spaced review, files, and cross-space moves. This build starts with an empty library and leaves the earlier apps alone.

## Try it on Linux

From the repository root, enter `devenv shell` or `nix develop`. Build and open the development app with

```sh
cargo build --locked -p commonplace
./target/debug/commonplace
```

Press **Ctrl+N** to capture and **Ctrl+Enter** to save. Bind `commonplace capture` to a desktop shortcut for capture from any window. The first line supplies the title. **Keep memo** clears the Inbox flag and keeps the note searchable in **All memos**. **Skip** leaves it in Inbox. **Ctrl+F** searches, **Ctrl+Shift+C** copies a note link, and **F5** requests sync.

The CLI starts the local instance if necessary. Closing the main window leaves it running. Use **Ctrl+Q** or `commonplace stop` to quit. The examples use the Cargo binary. The Nix development package installs it as `commonplace-dev`.

```sh
app=./target/debug/commonplace
memo=$(printf '# Reading list\nRead the two new essays.' | "$app" capture -)
"$app" inbox
"$app" show "$memo"
"$app" edit "$memo" 'Reading list updated'
"$app" process "$memo"
"$app" search read
"$app" --json get "$memo"
```

Note IDs and `commonplace:note/<id>` links work interchangeably. For a guarded edit, pass `--expected HASH` after the ID using the `version` returned by `--json get`. See [the local API](docs/api.md) for the shared command format.

## Pair a phone and try an offline edit

1. Install the [Android development build](docs/android.md). Connect both devices to the same local network. Keep the inviting app running.
2. On Linux, open **Spaces and devices** or run `./target/debug/commonplace invite --qr`. On Android, open **Spaces & sync**, scan the code, and join. Keep the invitation private. It grants access to one space, works once, and expires in ten minutes.
3. Check the capture default on each device. On a fresh install, joining replaces the unused starter space. If you already captured something, your local space stays separate even if both spaces are named Personal. Choose the joined space as the default for future captures. The current browsing filter never changes the capture destination.
4. Disconnect the phone and save a memo through the launcher shortcut, Quick Settings tile, share sheet, or app. Reconnect and open Commonplace. Use **Sync now** to request a pass.
5. Run `./target/debug/commonplace inbox` on Linux. Copy the new ID and run `./target/debug/commonplace edit ID 'Edited on Linux'`. Check the same memo on Android.

Each pair exchanges only the spaces you paired. To sync through a machine that stays online, pair each device with that machine for the same space. Run `commonplace serve` for a foreground service. See [Nix builds, NixOS setup, and backups](docs/nix.md).

## Storage and sync

- One writer owns each library. GTK and Android use the Rust core directly. Linux CLI calls reach it through a private Unix socket. Set `COMMONPLACE_HOME` to a separate, private directory for an isolated Linux instance.
- Each space has a Loro document. Changes are saved locally before sync. Full snapshots retain revisions. An in-memory SQLite FTS5 index is rebuilt on open and on remote changes. Browsing revisions is future work.
- Markdown and Inbox state sync independently. Simultaneous offline edits to the same body resolve to one complete version using Loro’s logical ordering. Device wall clocks do not decide ties.
- Sync uses encrypted direct connections through iroh, saved addresses, and local network discovery. There is no public relay. Active peers sync after writes and retry every 15 seconds. Android may defer background work. The current limits are 4 MiB per memo and 128 MiB per sync update.
- The library contains plaintext notes and the private device key. Protect the library and its backups. A peer copies later edits too, so keep independent snapshots for recovery. See [storage and recovery](docs/storage.md) for the backup procedure.

## Verify

```sh
cargo test --locked --workspace
commonplace-test-display cargo test --locked -p commonplace desktop::tests::capture_edit_process -- --ignored
cargo build --locked -p commonplace
python3 tests/roundtrip.py
```

The last test starts isolated Linux peers with real local sockets. It covers a first-run invite, pairing, offline capture and restarts, CLI edits, search, propagation through an intermediary, and backup restoration. Pass a headless binary as its first argument to exercise that build. The [Android test instructions](docs/android.md) cover the Kotlin-to-Rust round trip and device test.
