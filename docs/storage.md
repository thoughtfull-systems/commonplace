# Libraries, sync, and recovery

A device can work completely offline. It needs a connection to pair a space or exchange changes. Linux and Android use the same library format.

## What to keep

| Path in a library | Contents |
| --- | --- |
| `device.key` | The device’s private key. Keep it secret and unique to one active device. |
| `device.json` | Local space names and IDs, capture default, peer keys, addresses, and recent sync times. |
| `<space ID>/full.loro` | Full snapshot of a space, including historical operations. A new space can consist entirely of update files. |
| `<space ID>/*.delta` | Incremental Loro changes, replayed in numeric order at startup. |
| `<space ID>/blobs/<hash>` | Immutable attachment bytes, addressed by BLAKE3 hash in their space. |
| `filters.json` | Device-local saved review filters. |
| `pdf-positions.json` | Legacy local PDF reading positions, if present. They are read until a new position is saved in the note. |
| `library.lock`, `instance.sock` | Runtime coordination. The socket is Linux-only. |
| `opened/` | Derived, read-only viewing copies of attachments. They can be regenerated and do not need to be backed up. |

Each successful change is written to a temporary file, flushed, renamed, and flushed through its containing directory. At 64 segments, the core writes a full snapshot before removing old segments. Replaying a segment already in the snapshot is safe. The search index lives in memory. Reopening a library rebuilds it from the documents.

Each memo has a stable lowercase Base32 UUIDv7 ID. The body is a single field. If two devices independently edit the same body offline, Loro resolves it using logical time and a deterministic tie-break. Both devices converge on the same text. A change to Inbox state survives an independent edit to the body. History is retained through snapshotting and peer transfer. There is no revision browser yet.

## Which changes travel

An invitation carries the device’s public key, direct addresses, space ID, and a random one-use secret. The issuing process keeps the secret in memory for ten minutes. A successful invitation authorizes the joining device’s key for one space. Treat both the QR image and text as private.

Paired devices connect through iroh using the `commonplace/memo-sync/1` protocol. Each supplies its version vector for that space. Both send the operations the other lacks. The receiving side checks a candidate update on a fork, persists new operations and incorporates them before acknowledging the exchange. A retry can replay the same operations safely. An incoming change also wakes sync with other peers.

A headless peer can carry updates between two devices that come online at different times. Pair each device with it in the same space. Peer lists stay local. Unpairing removes access through the selected connection. Copies already on the other device remain there. To retire a device, unpair it on every directly paired peer.

### Attachments

Import streams a file into its space's blob directory and durably publishes the bytes using its content hash before creating the file note. The note appears directly in the library and has its own Markdown body, filename, MIME type, byte size, and content hash. Files with identical content share the same bytes within a space. Copying a file note gives the copy a new note ID and shares its attachment. Moving a file note keeps the note ID and copies the verified bytes into the destination space before recording the source removal. If a file is uncached, moving it first downloads the attachment from a reachable peer. Retry an unsuccessful move when a peer with the attachment is reachable.

PDF highlights are independent notes with a source note ID, attachment hash, page number, original quotation, and normalized page rectangles. These fields sync with the highlight's Markdown and review history through ordinary note synchronization. A highlight retains its anchor and quote when its body is edited or it is moved or copied. Trashing a PDF leaves its highlights available for reading and searching. Trashing a highlight hides its mark from the reader. Neither operation changes the original PDF bytes. A device can receive and review highlight text before it downloads the PDF attachment.

The reader saves its page and vertical offset and its notes-pane preference as independent settings on the source note. These settings sync with the note and keep their own attachment hash. They do not change the Markdown or its modified timestamp. A copy of a PDF note starts with fresh reader settings.

Attachment exchange uses a separate authenticated `commonplace/blob-sync/1` protocol. Metadata sync remains independent of file transfers and works with versions of the app that implement memo sync only. Full replication automatically retrieves missing referenced blobs from paired devices. On-demand replication keeps metadata and editable Markdown offline, downloads a file when opened, and retains downloaded files locally. Imported bytes and previously downloaded files are retained in this release. There is no automatic eviction or permanent attachment deletion. Partial transfers are written to temporary files and become visible only when size and hash checks succeed. Interrupted downloads can be retried.

The policy belongs to each device and space. Linux and headless peers default to full replication. Android defaults to on-demand. `commonplace status` and Spaces show locally available versus referenced attachment counts, locally available attachments awaiting confirmation by a full peer, and each peer's last attachment inventory exchange. Counts represent unique referenced blobs, so copies of the same file note share a binary copy.

## Chat on this device

The current conversation, its title, note excerpts, web citation titles and URLs, instruction snapshot, model and allowed space IDs live in `chat.json`. The OpenAI API key lives in `openai.key`. Both files are plain text with mode 0600 at the library root. A full directory backup includes both. Pairing a device transfers neither file. Saving a chat as a memo puts the questions, answers and source links in the selected space, where they follow ordinary sync and backup rules.

## Back up and restore a Linux peer

1. Use `commonplace status` to check the last exchange with each device. Sync any outstanding changes from those devices before taking a backup if possible.
2. For a standalone instance run `commonplace stop` and wait for `instance.sock` to disappear. For a managed service stop `commonplace.service` and confirm it is inactive. Avoid commands that would restart the instance during the copy.
3. Copy the whole library to private backup storage, including the key, configuration, snapshots, update segments and each space's `blobs/` directory. For an always-on machine, use full attachment replication and check that its available count matches the referenced total before taking a backup. An atomic filesystem snapshot also works. Exclude `instance.sock` and the derived `opened/` directory. Keep earlier backups because future edits propagate to every peer.
4. To recover the same device, leave the original instance stopped. Restore into a new directory owned by the service user with mode 0700. Set `COMMONPLACE_HOME` to the restored directory and run `commonplace serve`. From another terminal with the same setting, check `commonplace spaces`, `commonplace inbox` and a known memo using `commonplace show ID`. Stop the test instance before putting that identity back in service.
5. To inspect an older version without receiving newer edits, keep the restored instance offline. Export the desired Markdown, stop the restored instance, then apply the text as a new edit on the active device. For a new device that only needs the latest state, start with an empty library and pair it.

The [integration test](../tests/roundtrip.py) exercises the stopped-service backup and restore using temporary directories. The [storage tests](../core/src/storage.rs) also read an older body and Inbox flag on a second replica after compaction and restart.

## Pairing through a host firewall

The joiner first connects to an address in the invitation. If the connection stalls, it publishes a temporary mDNS request keyed by the invitation secret and bound to its endpoint ID, address and nonce. The inviter checks this against unexpired local invitations before connecting back. The joining device checks the authenticated endpoint ID against the original invitation. The usual encrypted exchange still validates and consumes the ticket exactly once. No public relay or firewall change is required when local discovery works and the joiner accepts the return connection.

Run the multicast regression with `cargo test --locked -p commonplace-core pair_when_inviter -- --ignored`. The test discards incoming connections at the inviter and checks that a memo reaches the joining device.

## Moving between spaces

A move writes a device-local `pending-move.json` file containing an operation ID, both space IDs and the complete list of note IDs. The destination receives the current fields in a single update. The source then records removals in a separate update. Only after both commits does the device clear the marker. Keep this file with the rest of a backup if present.

Startup and subsequent writes resume a pending move. A destination note marked with the same operation ID is already copied, so a retry preserves changes made there. A peer might temporarily see both versions when the destination syncs first. The version with the greater move count takes precedence. Earlier revision history remains in the original space. A device that has only the source space stops resolving the link once it receives the removal.

Archiving and sending a project to Trash mark the tasks affected by that action. Restoring or unarchiving the project leaves individually trashed or archived tasks alone. These operations preserve completion, dates and GTD lists.


## Recurrence, journals and review

Each recurring task ID derives from the series ID and cycle number. Two offline devices that generate the same successor can merge its fields when they reconnect. The recurrence date supplies the basis for offsets. It has no effect on Execute by itself. On the next pass after an interrupted completion, the scheduler fills in a missing successor. A project move includes its series and every occurrence.

A journal stores the ordered list of questions and its prompt schedules. Entries snapshot those definitions, so old labels and answers survive edits to the journal. A prompt ID derives from the journal, schedule and local date. Answering stores the entry and marks the prompt handled in the same update. Snoozes and skips also sync. Notification preferences stay local.

Review memory, the next review date, suspension and individual ratings travel with each note. Copying gives the new note a fresh review history. Session order and skipped reviews are temporary. Saved filters live in the library directory on this device and are included in a full directory backup.
