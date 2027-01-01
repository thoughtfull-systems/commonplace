# Porting Zibaldone’s Markdown editor

**Replace Commonplace’s plain-text note editor with Zibaldone’s live Markdown editor.**
Commonplace edits source in a GTK TextView on Linux and a Compose text field on Android.
Preview renders a separate copy. Editing a passage you just read means switching views and
finding it again.

In Zibaldone, you put the caret in the sentence you’re reading. The Markdown marks appear
around the part you’re editing. Move away and they disappear. The first milestone is to
fix a sentence, tick a box and follow a link in that same view without losing your place.

Use Zibaldone’s default Linux editor at `ba50cb4` as the reference for how editing feels on
both platforms. Its Rust editor tests, GTK widget tests and window tests capture details
that a screenshot misses. For Android touch controls and the soft keyboard, also consult
the original Commonplace app in `vibes/commonplace`, as the [project brief](../REBOOT.md)
suggests.

## What to reuse

- **Commonplace** already has a [Markdown parser and list commands](../core/src/markdown),
  link insertion, backlinks and offline renderers for Preview. Reuse those inside the new
  editor. The missing piece is mapping every displayed word, marker and drawing back to the
  Markdown it edits.
- **Zibaldone** has a shared editing engine in `core/src/editor/`, source spans and commands in
  `core/src/editing.rs`, and a native GTK/Pango editor in `linux/src/editor_widget.rs`.
  Adapt those components and their tests. Keep layout, hit testing, scrolling, input methods
  and clipboard integration native. Share the rules for what appears and how actions edit
  the Markdown through Rust and UniFFI.
- **Storage** needs an adapter. Start with Zibaldone’s detached Loro text for a local editing
  session. Autosave its Markdown through Commonplace’s [version-checked edits](api.md).
  Keep undo history across saves. On a conflict, let the user keep a copy in Inbox or
  reload the saved version. Directly editing synced Loro text would change how two offline edits
  [merge](storage.md) and requires a separate storage decision.

## Implementation order

Each step includes Linux and Android. Start in the main memo editor with the existing
Markdown and Preview views available during the trial. Use the same sample notes and
command sequences on both devices. Steps 1–3 deliver the first milestone. Tables and images
depend on that work because a click on a drawing must select the right source even as the
surrounding text reflows. Image paste also needs working embeds and selection tracking.

### 1. Get the caret, selection and undo right

Port selection, movement, deletion, grouped typing, undo and redo together with the smallest
useful display model. Start with a heading, wrapped prose, emphasis and a link. Give every
visible run a source range. Convert Rust byte offsets to Android UTF-16 at the boundary.
Keep the native input method in charge of composing text. Group continuous typing until a
one-second pause or caret move. Give paste, newline and structural edits their own undo steps.

Move into bold text from either side. The caret should land just inside the delimiters,
which reappear dimmed. Another arrow can step through the exposed marks. Drag across the
formatted words and include the hidden marks in the selection. Check word movement, reversed
selections, double-click words, triple-click lines, touch handles and vertical movement
through wraps. Delete a combined character in one step. Undo must restore the selection.

Try this with a soft keyboard, accents, emoji and a long note before committing to the
widget design. Verify that moving the caret never triggers a save and that saving, pausing
the app and returning from another pane keep the draft and caret intact.

### 2. Make everyday writing and outlining feel right

- Reveal only the constructs touched by the selection, including their edges. Add heading
  levels, strong, emphasis, strike, underline, highlight, code, escapes, quotes and rules.
  Preserve literal examples. Keep the first line consistent with Commonplace’s title rules.
- Wrap a selection with typed delimiters, keeping boundary newlines outside and the content
  selected for another keystroke. Prefix selected lines with `>`. Enter leaves one quote
  level and Shift+Enter continues it. Complete code fences and display math with indentation
  and caret placement intact. In a nested item, the third backtick should leave the caret
  ready for a language name. Enter then puts it between the fences. Paste stays literal.
- Reuse the list engine for continuation, empty-item exit, indentation, moving whole
  subtrees and renumbering. Add selection-aware commands, hanging indents, aligned numbers,
  stable bullets and clickable checkboxes. Keep the box visible at the end of an empty task.
  Moving left from its text stops after the space, then just after the closing bracket.
  Toggling a box keeps the caret and viewport where they were. Keep checklist state separate
  from task status.
- Support Zibaldone’s Ctrl+Enter to move down and Ctrl+Shift+Enter to move up in the main
  editor when a list move applies. Keep Alt+arrows and give capture, Inbox and task actions
  their existing shortcuts in context. Put indent and outdent within easy reach above the
  Android keyboard, followed by formatting and link actions.

Use a real project outline as the first daily trial. Split item 9, indent a child, move its
parent, tick a different row and undo each action. Check numbering, selection direction,
marker alignment and scroll position after each step. A structural command takes one Undo.

### 3. Write and follow links without losing the passage

Open the picker on `[[`. Search or create a note from the query, and let two opening brackets
wrap selected text as a label. Keep the existing Insert link action and support both stored
link forms, Commonplace IDs, bare URLs and PDF highlight fragments. Show the current formatted
title for an unlabeled target. A rename updates the display without changing Markdown or
adding an undo step. Keep explicit labels even when they match the title.

On Linux, click to follow, Ctrl+click to edit and Ctrl+O to follow at the caret or open
quick search elsewhere. Provide touch actions for both operations. Return through Back to
the same visible line and selection.
Test missing, archived and moved targets, picker cancellation and undo after insertion.

### 4. Edit tables where they appear

Port Zibaldone’s `pipe_tables.rs` and cell source mapping. Click or tap a rendered cell to
select its exact Markdown, including nested cells. Enter the right source line with the
arrow keys. Tab and Shift+Tab navigate and align pipe cells. In fenced list tables, preserve
outline indentation and selected subtrees. Test narrow screens, header rows and columns,
escaped pipes and undo of a whole alignment change.

### 5. Keep images, formulas and diagrams in the text

Start with an inline image between two words. Reserve its space on the baseline, scale wide
images and reveal editable source in place. Reuse Commonplace’s attachment cache, offline
placeholders and file navigation. Then add inline and display math, fenced math and Mermaid
using the existing offline renderers. Keep ordinary prices literal.

Retain the previous drawing while a replacement is pending. Discard stale results after edits
or navigation. Show failed source with its error. Test a late image load above the caret,
repeated source reveals, quoted images and a formula in a table. The same text should stay
under the pointer and the viewport should stay anchored.

### 6. Finish clipboard and spelling

Support exact Markdown as plain text, formatted HTML and a Commonplace fragment carrying
embedded images. Reuse available files by hash across spaces and rewrite only affected embeds.
Handle image-only paste as one undo step. A delayed paste follows nearby edits and cancels
if the destination changes or the user switches notes.

Add offline spelling suggestions for prose, an editable dictionary note per space and
an option to ignore a word in one note. Check that underlines track edits and exclude code
and addresses.

## Rollout and verification

Port Zibaldone’s `core/src/editor/tests.rs` examples as shared fixtures with source, directed
selection, action, expected source, visible text and undo result. Run them through Rust and
the Android bindings. Exercise native layout and input under headless Sway and on Android.
Compare the same notes side by side with Zibaldone after steps 1–3 before tuning rich blocks.

Extend the editor to task and project bodies, journals, file notes, Inbox, spaced review and
capture as their save and keyboard flows pass. Check read-only Trash, failed saves, stale
versions, accessibility, keyboard composition and long clipped articles on both clients.
Make live editing the default once these workflows pass. Keep a source view for inspecting
Markdown and retain Preview for reading clips during the transition.

## Separate sync work

Zibaldone can undo local typing while keeping another device’s edits and show live peer
cursors. Commonplace currently resolves competing offline bodies to one whole version.
Before porting those features, test two devices editing adjacent words, syncing and undoing
on just one device. Plan compatibility with existing bodies, older clients and CLI writes.
