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
- `{"op":"edit","id":"id","body":"abc","expected":"version"}` → Note (expected optional, guards against lost edits)
- `{"op":"process","id":"id","inbox":false}` → Note (true requeues)
- `{"op":"status"}` → `{"default":"id","device":"public key","spaces":[{"id":"id","name":"Personal","peers":[{"device":"public key","synced":0,"error":""}]}],"network":"ready","generation":0}` (network also "starting" or an error message, synced 0 if never; generation increments on local data changes and remote merges. Poll status to refresh.)
- `{"op":"create_space","name":"Work"}` → `{"id":"id","name":"Work"}`
- `{"op":"default","space":"id"}` → `{"ok":true}`
- `{"op":"invite","space":"id"}` → `{"ticket":"commonplace:join/..."}` (private one-use ticket, valid 10 minutes while inviting device running, share securely, LAN)
- `{"op":"join","ticket":"commonplace:join/..."}` → `{"id":"id","name":"Personal"}` (blocks up to ~20s, use background thread; makes joined space default if device had only pristine empty initial space, else set default explicitly)
- `{"op":"sync"}` → `{"ok":true}` (requests immediate sync in background)
- `{"op":"unpair","space":"id","device":"public key"}` → `{"ok":true}`

Note = `{"id":"id","kind":"memo","space":"id","body":"# abc","title":"abc","inbox":true,"created":0,"modified":0,"version":"hash"}`.
A note URI is `commonplace:note/<id>`. No tasks or other note types yet.

The first line of the Markdown body supplies the title. The body is stored as
entered, including line breaks. The core rejects blank captures and bodies
over 4 MiB. A version is the hexadecimal BLAKE3 hash of the UTF-8 body. Changing
the Inbox flag leaves the hash and body modification time alone.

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
