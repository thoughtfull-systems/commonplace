# Local API

The CLI, GTK and Android use the same JSON contract. One JSON object per call.
On Linux, open a connection to `instance.sock` in the library directory for each
request. Send one compact UTF-8 JSON object followed by a newline. Read one
newline-terminated JSON response. GTK calls `Core::call` in the owning process.
Android calls `Mobile.request` through the generated UniFFI bindings.
Success is the response object directly. Failure is `{"error":"message"}`.
Times are Unix milliseconds. IDs are lowercase base32. Text is plain UTF-8 Markdown.
The following examples show request → response shapes, including optional fields.

- `{"op":"capture","body":"abc"}` → Note (always device default space, memo in inbox)
- `{"op":"list","inbox":true,"space":"id","query":"text"}` → `{"notes":[Note,...]}` (all 3 filters optional, omit for all. inbox false selects processed only. newest edits first)
- `{"op":"get","id":"id"}` → Note
- `{"op":"import_file","path":"/absolute/local/path","name":"document.pdf","mime":"application/pdf","body":"Optional Markdown"}` → File note. The path is required and the other fields are optional. Import copies the bytes into the device's default space and creates a file note directly in the library. File notes have `blob` (a BLAKE3 content hash), `file-name`, `file-mime`, `file-size` (bytes), and `file-available` (local availability). The Markdown body and file metadata sync independently of the bytes. To attach a missing lead image to an existing article, supply `"article":"article ID"`. This imports it into the article’s space and adds the embed under the heading in one commit.
- `{"op":"import_web_clip","capture-id":"UUID","clip":{"url":"https://example.org/","title":"Essay","authors":["Pat"],"published-on":"2026-09-08","body":["Text",{"image":0,"alt":"Map"}]},"images":[{"data":"BASE64"}]}` → `{"note":"article ID","space":"space ID","images":["image ID"]}`. Authors, publication date and capture UUID are optional. An identical retry with the same UUID returns the saved IDs. Each image entry supplies bytes and must occur in the Markdown parts by zero-based index. The article and file notes are saved in the device default space outside Inbox. Article metadata includes `source-url`, `authors`, `published-on` when known, and `captured-at`. Search includes source and authors.
- `{"op":"import_web_clip","capture-id":"UUID","clip":{"url":"https://example.org/report#page=2","title":"Report.pdf"},"pdf":"BASE64"}` → `{"note":"file ID","space":"space ID","images":[]}`. Send the PDF bytes (up to 32 MiB decoded) in place of the article body and images. The standalone file note has `file-mime` set to `application/pdf`, the original `source-url` and `captured-at`. It follows the same default-space and retry rules as an article.
- `{"op":"import_local_pdf","capture-id":"UUID","url":"file:///home/me/Downloads/Report%20Final.pdf#page=1"}` → `{"note":"file ID","space":"space ID","images":[]}`. The Linux Firefox host forwards only the local PDF tab URL and capture UUID. The importer copies the file outside Inbox and stores its filename without the local URL. Retrying the same capture with identical bytes returns the existing note.
- `{"op":"update","id":"article ID","authors":["Taylor Turner"]}` → Article note. Replaces the byline, preserving the body, source, and publication date. Use an empty array to clear the byline.
- `{"op":"promote_image","id":"image ID"}` → File note. Removes its article `owner` while preserving the ID and all embeds. Lists hide owned images unless following links from a note or using `"include-owned":true`. Moving, copying, archiving, trashing and restoring the article include its owned images.
- `{"op":"open_file","id":"id"}` → `{"path":"/absolute/local/copy","file-name":"document.pdf","file-mime":"application/pdf","file-size":123}`. Fetches an uncached attachment from a paired peer if necessary and creates a read-only viewing copy. Use `"local-only":true` to fail immediately if the attachment is unavailable locally. The operation can wait for networking and should run off the UI thread.
- `{"op":"pdf_highlight","id":"PDF note ID","blob":"hash","page":2,"quote":"Selected text","rectangles":[[100000,200000,500000,250000]]}` → Highlight note. The source must be a live PDF file note with the specified attachment hash. A highlight is an independent note in the source's space, initially outside Inbox. Its immutable anchor fields are `pdf-source`, `pdf-blob`, `pdf-page`, `pdf-quote`, and `pdf-rectangles`. Page numbers start at 1. Rectangles contain `[left,top,right,bottom]` in millionths of the displayed page width and height, starting from its upper-left corner, after crop and rotation. The quote may be empty for area selection. Repeating the same selection returns the existing highlight. The body is editable Markdown with a source wikilink in the form `[[SOURCE#highlight-HIGHLIGHT|Show in PDF · page 2]]`. Ordinary `commonplace:note/SOURCE#highlight-HIGHLIGHT` addresses resolve to the same location.
- `{"op":"pdf_highlights","id":"PDF note ID","blob":"hash"}` → `{"notes":[Highlight note,...]}`. Returns current marks for the specified attachment, including highlights moved to other locally available spaces. Trashed highlights are excluded.
- `{"op":"pdf_position","id":"PDF note ID","blob":"hash"}` → `{"page":1,"top":0,"notes-visible":false}` (or the last saved reader settings). To save a position, include `page` and `top`, the latter in millionths of the displayed page height. Supply `notes-visible` to remember the notes pane for that PDF. The position and pane visibility are independent synced fields on the source note, tied to that version of the PDF. Neither changes the Markdown revision or content timestamp.
- `{"op":"attachment_mode","space":"id","mode":"full"}` → `{"ok":true}`. Set the device-local attachment policy to `full` or `on-demand` for this space. Linux defaults to full and Android to on-demand.
- `{"op":"edit","id":"id","body":"abc","expected":"version"}` → Note (expected optional, guards against lost edits)
- `{"op":"process","id":"id","inbox":false}` → Note (true requeues)
- `{"op":"triage","id":"id","expected":"version","body":"abc","decision":"keep"}` → Note. In Inbox, apply a guarded edit and a decision. Decisions are `keep`, `task`, `project`, `trash`, and `skip`. Skip retains the Inbox flag and saves edits. The body is optional. Supply `kind` to change between memo, task and project while a note remains in Inbox, subject to its existing project and prerequisite relationships. Recurring tasks stay with their series. Changing to a memo clears work fields. Supply applicable work fields (`scheduled-on`, `due-on`, `project`, `status`, `waiting-for`, `blocked-by`, `completed`) for tasks or projects. `archived` and `planning` are also accepted. Assigning a standalone, non-recurring capture or task to a project in another space moves the note to the project's space with its existing ID.
- `{"op":"markdown","body":"abc"}` → A read-only preview with `blocks`, rendered PNG `drawings`, linked note `titles` and an `embeds` map of image attachment metadata keyed by note ID. Resolve local images with `open_file`.
- `{"op":"status"}` → `{"default":"id","device":"public key","spaces":[{"id":"id","name":"Personal","peers":[{"device":"public key","name":null,"synced":0,"error":""}]}],"network":"ready","generation":0}` (network also "starting" or an error message, synced 0 if never; generation increments on local data changes and remote merges. Poll status to refresh.)
- `{"op":"create_space","name":"Work"}` → `{"id":"id","name":"Work"}`
- `{"op":"rename_space","space":"id","name":"Studio"}` → `{"id":"id","name":"Studio"}`. The name syncs with the space.
- `{"op":"rename_device","device":"public key","name":"Tablet"}` → `{"device":"public key","name":"Tablet"}`. This label is local and applies wherever the device is paired. An empty name clears the label.
- `{"op":"default","space":"id"}` → `{"ok":true}`
- `{"op":"invite","space":"id"}` → `{"ticket":"commonplace:join/..."}` (private one-use ticket, valid 10 minutes while inviting device running, share securely, LAN)
- `{"op":"join","ticket":"commonplace:join/..."}` → `{"id":"id","name":"Personal"}` (blocks up to ~20s, use background thread; makes joined space default if device had only pristine empty initial space, else set default explicitly)
- `{"op":"sync"}` → `{"ok":true}` (requests immediate sync in background)
- `{"op":"unpair","space":"id","device":"public key"}` → `{"ok":true}`

Note = `{"id":"id","kind":"memo","space":"id","body":"# abc","title":"abc","inbox":true,"created":0,"modified":0,"version":"hash"}`.
A note URI is `commonplace:note/<id>`. The current note kinds are `memo`, `article`, `file`, `highlight`, `task`, `project`, `series`, `journal` and `entry`. See [weekly routine commands](weekly.md) for recurrence rules, prompts, typed answers, review sessions and local filters.

The first line of the Markdown body supplies the title. The body is stored as
entered, including line breaks. The core rejects blank captures and bodies
over 4 MiB. A version is the hexadecimal BLAKE3 hash of the UTF-8 body. Changing
the Inbox flag leaves the hash and body modification time alone.

## Tasks, projects, and links

Each successful write returns the resulting note. The following operations apply to an existing note by ID unless they create one.

| Operation | Fields and behavior |
| --- | --- |
| `create` | Supply `kind`, `body`, and optionally typed fields. A task with a `project` uses its parent’s space. Other notes use the capture default. New notes skip Inbox. |
| `convert` | Supply `kind` and optionally typed fields. A memo can become a task or project. A standalone or ordinary project task can become a project. Recurring tasks keep their series. Conversion clears Inbox. |
| `update` | Supply the fields to change. Omitted fields retain their values. Use JSON null to clear optional links, dates or waits. |
| `reorder` | Supply `direction` of `up` or `down` to move a task in its project. |
| `move` | Supply destination `space`. A project moves with its tasks and series. Move a journal or series to take all its entries or occurrences along. Detach a task from its project before moving just that task. |
| `copy` | Copy a note with new IDs. Project copies have fresh incomplete tasks and remapped internal prerequisites. Markdown references stay unchanged. |

Tasks and projects have a `status` of `active`, `someday` or `maybe`, optional `scheduled-on` and `due-on` calendar dates in YYYY-MM-DD form, and a boolean `completed` flag. Completing sets `completed-on`. Reopening clears it. Use either `waiting-for` with free text or `blocked-by` with the ID of a prerequisite task. Each replaces the other. A task can have one `project` ID. All kinds support the booleans `planning`, `archived` and `trashed`.

The `links` array gives the unique targets in Markdown order. The core recognizes `[[ID]]`, `[[ID|label]]`, `[label](commonplace:note/ID)`, bare note URIs and embeds. Inline and fenced code do not create links. Typed prerequisites and project membership have separate fields.

On `list`, choose a `view` of `all` (default), `inbox`, `execute`, `plan`, `review` or `trash`. All excludes Trash but includes archived notes. Filter by `kind`, `kinds` (an array), `project`, `series`, `journal`, `linked-from` or `backlinks` in addition to the ordinary space and text filters. A project filter returns tasks in project order. Filter journal entries by inclusive `entry-from` and `entry-through` dates. Plan and Review rows include a `section` label. An optional `today` date controls date comparisons and the date recorded when completing work.

## Editing from scripts

Read a memo with `commonplace --json get ID`. Keep the original version while
editing the text. Send the replacement on stdin so that shell quoting and
trailing newlines survive. In a shell with `jq`, given a note ID in `id`,

```sh
note=$(commonplace --json get "$id")
version=$(printf '%s' "$note" | jq -r .version)
printf '%s' "$note" | jq -j '.body + "\n\nAnother thought."' |
    commonplace edit "$id" --expected "$version" -
```

If another client changed the body before this edit reached the local instance,
the CLI exits with an error and leaves the stored text untouched. Read the
latest version and decide how to apply the draft. Edits made on two disconnected
devices can both succeed locally. Sync resolves them as documented in the
[storage notes](storage.md).
