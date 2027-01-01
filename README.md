# Commonplace

A private, local-first notebook for one person across multiple devices. Quick capture always saves a Markdown memo to Inbox in this device’s default space. Keep the memo, turn it into a task or project, or leave it for the next pass. Notes, links, and work lists are available offline.

The [reboot plan](REBOOT.md) covers the design and the remaining work, including recall cards. This build starts with an empty library and leaves the earlier apps alone.

## Try it on Linux

From the repository root, enter `devenv shell` or `nix develop`. Build and open the development app with

```sh
cargo build --locked -p commonplace
./target/debug/commonplace
```

Press **Ctrl+N** to capture and **Ctrl+Enter** to save. Bind `commonplace capture` to a desktop shortcut for capture from any window. The first line supplies the title. **Ctrl+F** searches, **Ctrl+Shift+C** copies a note link, and **F5** requests sync.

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

## Inbox review and workspaces

Select **Start Inbox review** on Linux (**Ctrl+I**) or **Inbox** in the Android tab bar. A dedicated screen shows one queued note at a time, oldest first. Edit the full Markdown note and choose **Memo**, **Task**, or **Project**. For tasks and projects, set status, scheduled and due dates, completion, and waiting information. Tasks can also be assigned to a parent project. All fields remain editable until you choose **Process** (**Ctrl+Enter**), **Skip**, **Archive**, or **Trash**. Process saves the selected type and fields and removes the item from Inbox. Skip and Exit save edits while leaving the item queued, so you can reconsider its type during the next review. Captures made during a review appear in the next pass.

The **Memos**, **Tasks**, and **Journals** tabs each take up the full window. Open a note to read or edit it and use **Back** to return to the list.

- **Memos** is for writing, search and links. The live editor reveals Markdown syntax as you move through formatted text. On Android, **Preview** also renders tables, formulas and Mermaid diagrams.

While editing, type `[[` to find or create a note. With text selected, type `[[` to keep those words as the label. Unlabeled links show the current title. On Linux, click to follow a link, Ctrl+click to edit it, or press Ctrl+O at the caret. Alt+Left returns to the same passage.

Enter continues a list, Tab and Shift+Tab change indentation, and Alt+Up or Alt+Down moves an item with its children. In the main editor Ctrl+Enter moves an item down and Ctrl+Shift+Enter moves it up. In a quote, Enter leaves one level and Shift+Enter continues it. Click a task box to check it without moving the caret. Select text and type a delimiter to wrap it, or type `>` to quote selected lines. Undo and redo include the selection.

Copy and cut put the exact Markdown selection on the plain-text clipboard. Commonplace also carries formatting from the edges of the selection and the original bytes of locally available images. Pasting a screenshot inserts an image that you can undo in one step.

Spelling runs offline with a US English dictionary. Right-click an underlined word on Linux. On Android, place the caret in the word and tap its name in the editing toolbar. Choose a correction, ignore the word in this note, or add it to the space dictionary. Choose **Edit space dictionary…** from the main menu on Linux or **Actions** on Android to edit the dictionary as a note. Keep the title on the first line and put one word on each following line.

- **Tasks** opens in **Do** for available work. Open **Plan** to clarify projects without a next action or notes you’ve queued for planning. Use **All tasks** for browsing and **Series** for recurrence templates.
- **Journals** opens the combined entry timeline. Narrow it by journal or date, open the journal list to see definitions, or add a journal or entry. Both clients can chart measurements or counts for a selected journal.

## Clip articles, YouTube videos and PDFs from Firefox

Click the [Firefox Web Clipper](firefox/README.md) on Linux to save the current article and its images directly to **Memos**. Open the clip on Linux or a paired Android device to read it, follow the source link or edit the Markdown. Select an inline image to open its file note. Choose **Make standalone image** to keep it separately when you trash the article.

On a YouTube watch page or Short, click the clipper to save the video details and a searchable transcript in **Memos**. In the live editor on Linux or **Preview** on Android, select a timestamp to open the video at that point. If captions are unavailable, the **!** badge and the saved note tell you the transcript is missing.

For a web PDF, open the document in Firefox and click the same button. If the badge shows **?**, click again and allow downloads from that site. The clipper saves the PDF and its source link as one file note in the default space, outside Inbox. Open it in **Memos** on Linux or Android to read and highlight it. Web PDFs can be up to 32 MiB. For a downloaded PDF, open it in Firefox and click the clipper. The Linux host copies the file directly, keeps the filename and leaves the local path out of the synced note.

## Import and open files

Use **Import** in the Memos workspace to add a local file on Linux or Android. Each file appears directly among Memos in the device's default space with an editable Markdown note. Link to it from other notes, include it in spaced review, or explicitly queue it in Inbox. Open it from its note, using a reachable paired peer if its attachment is unavailable locally. Files are kept separately from synced note metadata. Choose full or on-demand replication in the space settings.

File notes open with a dedicated attachment pane and a toggleable Markdown pane. Images and PDF pages can be viewed beside their notes on Linux and wider Android screens. On a phone, switch between the attachment and its note. Use **Download** for an attachment that is missing locally, or **Open externally** to open a PDF in another viewer.

## Read and highlight PDFs

Open a PDF note from Memos. Scroll continuously through the pages, navigate with the page controls, zoom, or show and hide its Markdown pane. The reader remembers your page, position, and notes-pane preference for this PDF and synchronizes them with your other devices. The notes pane starts hidden on a new PDF.

- On Linux, drag across text to select a passage, double-click to select a word, or triple-click to select a paragraph. Save the selection as a highlight and copy a link to the marked passage.
- On Android, double-tap a word or press and hold, then drag over a passage and save it as a highlight. Android 15 and later, along with updated Android 12–14 devices supporting PDF text selection, can extract the quotation. Area selection works on devices or pages without selectable text. Tap a saved highlight to revisit it or copy its link.

Each highlight is its own Markdown note in the PDF's space, with a link to the marked passage. Highlights appear in Memos and can be searched, edited, moved, and included in spaced review. They sync as notes without changing the PDF bytes. You can follow a highlight's **Show in PDF** link whenever the source PDF is available.

## Ask about your notes and the web

Open **Chat** from the main menu or the note toolbar on Linux (Ctrl+Shift+J). On Android use **More → Chat** or **Actions → Chat** in a note.

1. In **Settings**, enter an OpenAI API key and choose **Test API key**. Leave the field blank to **Test saved key**. The check requests the model list without sending any notes or chat history. Choose a model from the dropdown, enable the spaces Chat can search and select **Save** to apply changes. Access starts empty. Optionally choose an ordinary note in an enabled space for instructions. Commonplace takes a snapshot of those instructions with the first question. Start a new chat to use revised instructions or change spaces.
2. Ask for current information or say “search the web” to request a live lookup. Web search works even with all spaces disabled. If a note is open in an enabled space, Chat automatically passes its ID with the question. The assistant can request a passage when it needs context. Chat can search and read text in enabled spaces, including web clips, YouTube transcripts and PDF highlight notes. It can’t edit notes or read attachment bytes.
3. Follow a web citation in the answer or open the page by title and domain below it. Note citations use the same numbering. Expand an excerpt, open the source note, or jump to a matching YouTube timestamp. **Stop** interrupts an answer and **Retry** repeats a failed request.
4. The assistant suggests a two- to four-word topic label in its first answer. **Save** uses that title for an editable Markdown memo with source links in the space you choose. If an older chat or a reply has no title, Commonplace shortens the opening question locally. **New** clears the local conversation. Each device has its own conversation, settings and key.

If OpenAI returns **401**, test the saved key on the affected device. You can test a replacement before saving it. A successful test confirms access to the model list. Chat also needs permission to use the Responses API and the selected model. The dropdown includes preset choices for keys with restricted access to the model list.

If Chat reports `max_output_tokens`, the model used its response allowance, which includes reasoning. Selecting **Retry** on that message allows up to 32,768 output tokens per response in the next attempt with that model. This can increase the API charge. Commonplace waits for you to choose **Retry**.

For web research, Chat sends a separate query to OpenAI’s hosted web search using your selected model. It instructs the assistant to omit private details from that query. The search request excludes chat history, instructions from your notes and retrieved passages. Search requires a model with web search support.

Sending requires an internet connection. Commonplace sends your messages, recent conversation, instructions and retrieved passages to OpenAI. The local chat history and settings are in `chat.json` and the key is in `openai.key` in the device’s library directory. Both are private files (mode 0600), stored in plain text outside space sync. You can remove the key in Chat settings.

## Follow through on a capture

1. Capture a thought such as “Plan the winter garden”. Link to it from a gardening note. Convert the capture into a task, then promote it to a project when you identify several steps. Every link still targets the same ID.
2. Open **Plan** to find the project with no next action. Add “Order seeds” and “Sow seeds” there. New tasks use the project’s space. Put the second task on hold until the first one is complete.
3. **Tasks → Do** shows the project and lets you choose a step inside it. A project task with its own schedule or deadline also appears individually when that date arrives. Standalone tasks appear as soon as they’re available. The project stays open when you finish the last task.
4. **GTD review** shows GTD work including upcoming deadlines, open projects, waits, Someday, Maybe, and the past seven calendar days of completions. Use **Spaced review** for writing and learning.
5. Move the project to another space to take all its tasks along, including completed tasks. The gardening note stays where it is. Both the old link and the backlink continue to work on devices with access to both spaces.

See the [CLI walkthrough](docs/cli.md) for the same workflow in a terminal.

## Try the weekly routine

1. On Linux choose **Tasks → More task views → New series**. Try a monthly bill with a scheduled offset of `-2` days and a due offset of `0`. Preview the dates and save. **Keep** preserves missed bills, **Jump** follows the calendar and skips missed dates, and **Interval** starts counting from completion or skip. Complete the first task and open the series to see its successor.
2. Choose **Journals → New journal**. Add a reflection question, a measurement and a daily prompt. Open **Journal prompts** to answer, snooze or skip. Press **Ctrl+J** in a journal to write an entry anytime. **Journals → Entries** brings all journals together. In a single journal, use the daily chart to see averages or counts for the latest 14 recorded days. Notifications are opt-in on each device.
3. Link to a few notes from a memo. In **Spaced review** (**Ctrl+R**), filter to the notes it links to and name your filter to save it on this device. Edit a note during review and switch between Writing and Learning. **Fruitful** and **Hard** bring it back sooner. **Unfruitful** and **Easy** give it more time. **Skip** leaves its schedule alone.
4. Open the same space on another paired device. Entries, completed prompts and each note’s review schedule travel with it. Saved filters stay on the device that created them.

See [Android controls](docs/android.md#recurring-work), [CLI examples](docs/cli.md) and the [weekly API](docs/weekly.md). After updating a running development build, quit the old process with **Ctrl+Q** or `commonplace stop` and launch the new binary.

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
python3 tests/follow_through.py
python3 tests/weekly.py
python3 tests/roundtrip.py
```

The last test starts isolated Linux peers with real local sockets. It covers a first-run invite, pairing, offline capture and restarts, CLI edits, search, propagation through an intermediary, backup restoration, a project move between independently paired spaces, recurring tasks, journal answers, review state and offline article images. Pass a headless binary as its first argument to exercise that build. The [Android test instructions](docs/android.md) cover the Kotlin-to-Rust round trip and device test.
