# Commonplace reboot

**Commonplace is a private, single-user app for me across my own devices.** I use it for ideas and interests, obligations, projects and tasks, appointments and reminders, qualitative and quantitative journals, and things I want to remember. Keep the Commonplace name and rebuild the app in its own private repository. Open-source distribution, multi-user collaboration, and specialized handling of simultaneous edits are out of scope.

## How to decide what belongs

Start with something I actually do. Before adding a feature, describe the task it helps me accomplish and where the existing tools fall short. Apply that test to suggestions from the original Commonplace in `vibes` and Zibaldone too. A feature’s popularity in similar apps carries no weight on its own.

Connect things primarily through Markdown links and backlinks. For example, I can write a Gardening note, link to it from a book or project, and browse its backlinks to find related material. Let searches and review filters follow links in either direction. This is how I group notes by topic. Leave tags out.

## One note model

Everything is a note with a Markdown body. The title is the plain text of the first line. Each note kind has a schema for its typed fields, including dates, timestamps, numbers, and links. Memos, projects, tasks, journals, journal entries, and files all use this model. A file note describes and references a blob, which can be an image, PDF, or another file. Notes can be linked, and full-text search and typed search expressions work across note kinds. A saved expression can drive a view or scope a review.

**Decision 1. Each note has exactly one kind at a time.** To plan a reading session, I create a task called “Read the gardening PDF” and link it to the PDF note. The task holds the schedule and completion date. Spaced review works across note kinds, so the PDF can have its own review schedule. Completing the task leaves the PDF eligible for review.

**Decision 2. Quick capture first, clarify later.** On Linux, Android, and the CLI, I enter text and save it as a memo with the Inbox flag set in the device’s default space. When I process it, I can keep it as a memo, make it a task, or start a project.

Support three explicit conversions among existing notes. A memo can become a task or a project, and a task can become a project. Keep the same note ID, Markdown body, and backlinks through each conversion. Journal entries start from a journal or one of its prompts.

**Decision 3. Inbox is a queue for any note.** I can flag a new or existing note of any kind for processing. Queuing it preserves its kind and ID. While the flag is set, the note stays out of spaced review. Processing clears the flag and ordinary review eligibility rules apply again. Skipping it for this pass keeps it in Inbox.

**Decision 4. Only quick captures enter Inbox automatically.** Queue each memo I enter through Quick Capture, including text shared into that workflow from Android. File imports, shared attachments, and web clips are saved directly to the library.

Memos written directly in the editor, tasks added to projects, journal entries, generated occurrences, PDF highlights, and AI-generated notes start outside Inbox. I can still queue any of them manually.

**Decision 5. A clipped article owns its captured image notes.** Each image has its own ID, Markdown body, and metadata. I can open it and link to it directly. By default, owned images stay out of ordinary listings and spaced review. They move with the article. I can promote an image to a standalone note, keeping its ID so the article’s embed and other links still work.

**Decision 6. Deleting an article deletes its owned images.** Trash and restore them together. Before permanent deletion, including when emptying Trash, check for links and embeds from notes that will survive. If any would break, show the affected images and referring notes. Let me promote selected images to standalone notes, proceed with deletion, or cancel. Promotion preserves the image IDs. Permanently delete the article and all images it still owns, even those with incoming links.

**Decision 7. PDF highlights are independent notes.** Create each highlight in the PDF’s space with the quotation, my commentary, and a link to the exact passage. An area highlight can mark a page without selectable text. I can move the highlight and the PDF independently. Deleting the PDF leaves the highlight, quotation, and commentary intact. The source link can show that the PDF is unavailable. Highlights are searchable, linkable, and eligible for spaced review.

**Decision 8. A task belongs to at most one project.** A task can stand alone or name one project through a typed link in its project field. That field determines whose task list it appears in. Any number of other projects can reference the task through Markdown links and appear in its backlinks. Link reference material from the project’s Markdown body.

**Decision 9. Start with a flat project and task hierarchy.** A project contains one level of tasks. Use Markdown links to connect related projects and nested Markdown checklists for smaller steps. Each checklist item tracks just its checkmark. Make a step a separate task when it needs its own schedule or GTD status.

**Decision 30. Keep each project and all its tasks in one space.** Moving a project moves every task that belongs to it, including completed tasks. To move a task to another space independently, first remove it from the project. Notes referenced only through Markdown links stay where they are.

**Decision 32. Trash and restore related notes together.** Trashing a journal includes its entries. Trashing a recurring series includes its occurrences. Trashing a project includes its tasks and any recurring series with their occurrences. Restoring the parent restores only the notes trashed with it. Anything already in Trash stays there. Ordinary Markdown links have no effect on what gets trashed or restored.

**Decision 33. Archive and unarchive related notes together.** Use the same groups as Trash. Archived notes remain searchable and accessible but stay out of active views and routine reviews. Pause journal prompts and recurring task generation, including series inside archived projects. Preserve dates and GTD statuses. Unarchiving restores the previous state and resumes prompts and recurrence for anything active again. Children already archived separately stay archived.

**Decision 34. Copy a parent as a reusable template.** Give every copy a new ID. A copied project includes fresh, incomplete copies of its tasks. A copied journal keeps its questions and starts with no entries. A copied recurring series keeps its rule and Markdown template and starts without past occurrences. Apply the same rule to recurring tasks inside a copied project. Ordinary Markdown links keep pointing to their original targets.

**Decision 35. Define note kinds and typed fields in application code.** Add a new kind or field through a code change when a concrete workflow calls for it. Journal questions and answer choices remain configurable within the built-in journal model.

**Decision 36. Let older devices edit unfamiliar note kinds.** Show an unfamiliar kind as a generic note with an editable Markdown body. Keep its original kind and preserve every unfamiliar field when saving and syncing. If a newer version adds fields to a known kind, older devices leave those fields intact too.

**Decision 37. Sort Recently Edited by the last content change.** Update the content timestamp when I edit the Markdown body or change substantive typed values such as journal answers. Track reviews, stars, archiving, reading position, task scheduling, and completion separately. If I review a hundred notes and rewrite two, only those two move up in Recently Edited.

Give task completion and journal events their own dates. Use `-on` for calendar dates and `-at` for timestamps.

### Devices and spaces

Linux and Android should support the same everyday workflows and follow the same rules. Quick capture should be available from outside the main app on both, using a shortcut or launcher on Linux and the share sheet or a capture shortcut on Android. The CLI should use the same model and support capture, search, and task operations so it can participate in the same workflows.

Each device has one default space. A personal device can default to Personal and a work device to Work. Quick capture always uses the device’s default space, regardless of which space is open or where the last note was saved. Standalone creation through the main app, clipper, and CLI uses the same default.

When I add a task to a project or write an entry in a journal, the new note goes in the project’s or journal’s space. When Commonplace generates a recurring task’s next occurrence, it goes in the series note’s space. These rules apply even when the parent note is outside the device’s default space.

I would use **Move to space** on a device that holds both spaces. A note keeps its ID when its space changes. Links identify a note by that ID, so a link I made before the move still opens it wherever the destination space is available. On a device that only holds the source space, the link shows the note as unavailable after sync. Use **Copy** when I want an independent note with a new ID.

## Tasks, projects, and dates

Keep Commonplace’s four GTD modes.

- **Inbox** presents one queued note at a time. I can mark it processed as it stands, act on it using the options for its kind, or skip it for this pass.
- **Execute** shows actionable projects, standalone tasks, and project tasks with their own schedule or deadline. Open a project to choose what to do next, add tasks, or reorder them.
- **Plan** keeps a queue of items I set aside for planning and shows active projects with no next action. I can leave an item in the queue across sessions without changing its GTD list.
- **Review** walks through open projects, what I’m waiting for and why, upcoming dates and deadlines, Someday, Maybe, and work completed in the past week. Keep Someday and Maybe separate.

### What appears in Execute

Exclude work in Inbox, Someday, Maybe, Waiting, the archive, or Trash, as well as completed work. A future scheduled date defers work until that day. Apply these rules before considering stars or dates for display.

- **Standalone tasks** appear when actionable, including undated tasks.
- **Projects** appear as projects when they have at least one actionable, unfinished task and the project itself is available. An undated project can appear immediately. Open it to see the tasks that move it forward.
- **Tasks within projects** get their own row only when their own scheduled or due date brings them into view.

**Decision 11. Show upcoming deadlines in Review.** An otherwise actionable project task with only a due date gets its own row in Execute on the due date and stays visible while overdue. Set an earlier scheduled date to bring it into Execute sooner. Review shows upcoming deadlines even when the task has no row in Execute yet.

**Decision 12. Project and task dates and statuses are independent.** Scheduling a project controls when the project itself can appear in Execute. It never gives its tasks individual rows. A task scheduled for today can appear even if its project starts next month or is in Someday or Maybe. Evaluate the task using its own dates and status.

**Decision 13. Complete projects manually.** Finishing the last task leaves the project open without prompting. An active project with no next action drops out of Execute and appears in Plan, where I can add another task or mark the project complete.

A project’s Markdown body holds its outcome, planning, and links. A task feels like a note with one actionable checkbox. Its completion state is a typed field so views, CLI commands, and recurrence can all use it.

### Waiting and prerequisites

**Decision 10. One Waiting control offers two alternatives.** Choose **Waiting for something** to enter a free-text reason in `waiting-for`, or **Waiting for a task** to select a single prerequisite in `blocked-by`. The prerequisite is a typed task link and can be a standalone task or a task in another project.

Both kinds of wait appear in the Waiting review. Clear an external wait manually. A task link blocks work only while its prerequisite is incomplete. Completing the prerequisite automatically lifts the block and reapplies the usual Execute rules. If the newly available task is an undated step in a project, the project can now appear in Execute while the step stays inside it.

Suggest previous Waiting For values as I type.

### Dates and recurrence

A scheduled date controls when a task comes into view. A due date records its deadline. A recurrence date identifies a particular cycle and can supply offsets for the other two dates. Following Zibaldone’s model, each realized occurrence is a distinct task note with its own history. Completing or skipping an occurrence advances the series at most once.

**Decision 14. Support all three recurrence modes.**

- **Keep** preserves every missed occurrence. Each unpaid bill remains a separate obligation.
- **Jump** skips missed dates and resumes on the next matching calendar date. A Monday workout stays on Mondays even if I finish late.
- **Interval** counts from the day I complete or skip the task. If I water a plant late, the next watering is still a week away.

**Decision 15. Choose the mode when creating the series.** Completion and skip use that mode automatically, without prompting. I can change the mode by editing the series. Rescheduling one occurrence changes its scheduled date, due date, or both while preserving its recurrence date and the series rule. For example, moving this Monday’s workout to Tuesday keeps the next workout on Monday. Interval still counts from the actual completion or skip date.

**Decision 16. Create all outstanding occurrences and calculate calendar previews.** Keep creates a separate task for every outstanding cycle, even if earlier tasks are still open. I can complete them in any order. Jump and Interval normally have one open task each. Browsing future dates calculates previews without creating notes.

Proposed timing for Keep follows Zibaldone. As the local date changes, create any missing tasks through today, including those whose scheduled date arrives before their recurrence date. Check in the background while running, on startup or resume, after sync, and when the series changes. If the device was asleep for a month, catch up before showing the task list. Each device can do this offline using the same ID for the same occurrence, so sync brings the copies together.

**Decision 17. Create the next task immediately.** Create the first task when I save the series. When I complete or skip the last open occurrence and the series continues, immediately create the next task in the series’ space. For Keep, this happens when I clear the backlog. I can edit, reschedule, or complete that task right away. Later occurrences remain calculated calendar previews.

**Decision 18. The recurrence date identifies the cycle.** Use it as the base for optional scheduled and due date offsets. Record the actual creation time separately. A future recurrence date never delays creation of the next task or supplies an implicit schedule or deadline.

**Decision 19. Apply ordinary Execute rules immediately.** An occurrence with neither a scheduled nor a due date is undated. An otherwise actionable standalone task appears immediately, even if the cycle is six months away. An undated project task stays inside its project and can make the project actionable. To defer a task until its recurrence date, set a scheduled offset of zero days. A due date alone leaves a standalone task actionable before its deadline.

**Decision 20. Use the series as the template.** When creating an occurrence, copy the series’ current Markdown body and reset all checklist items to unchecked. Edits and comments on an occurrence stay with it. Edit the series directly to change the template. Template edits affect only tasks created afterward, so even the next task keeps its own body if it already exists.

**Decision 31. Keep a recurring series and all its occurrences in one space.** Moving the series includes every existing occurrence, whether open, completed, or skipped. An occurrence cannot move to another space independently. When a project moves, its recurring tasks bring their entire series history with them.

Preview dates before saving. Let me record a comment when I complete or skip an occurrence. Keep past occurrences accessible from the series.

For personal obligations, try Commonplace’s month-end rule. A bill due on the 31st falls on February 28 or 29 and returns to March 31. Consider holiday and vacation exceptions.

**Decision 44. Defer calendar integration.** Revisit appointment support and calendar providers later. Keep task scheduling, deadlines, and calculated previews of recurring tasks independent of any calendar connection.

**Decision 45. Set reminders aside.** Leave open whether reminders need a separate feature beyond recurring tasks or future calendar appointments. Keep recurring tasks and journal prompts as planned.

## Journals and review

Keep journals as notes that define prompts, answer fields, and optional prompt schedules. Each entry is a note linked to its journal. Use Markdown for reflections and typed fields for measurements and short answers, so entries can be searched and numerical values can be used as data. Support entries started from a prompt and entries written whenever I choose.

**Decision 27. Each journal has one ordered list of questions.** Opening **New entry** from the journal or answering any of its scheduled prompts shows the same questions. I can leave any question unanswered. For different sets of questions, I can create separate journals and read them together in the unified timeline.

**Decision 28. Write reflections in the entry’s Markdown body.** Start a new entry with the date as its editable title and a Markdown heading for each prose question, in order. I can rewrite or remove headings and write freely anywhere in the body. Renaming a question leaves past entries untouched. Store measurements, choices, and short answers as typed fields keyed by question ID.

**Decision 29. Keep each journal and all its entries in one space.** Save new entries directly to the journal’s space, bypassing Inbox, and allow backdating. Moving a journal moves all its entries with it. An entry cannot move to another space independently.

Keep Commonplace’s fixed prompts and random prompts within a time window. Choose which devices notify me, with actions to answer, snooze, or skip. Show a timeline across journals and, for one journal, chart numbers, scales, durations, and times of day or count choices and yes/no answers by day.

Give questions and choices stable IDs so renaming or retiring them preserves earlier structured answers and charts. Generate the same random prompt times on each device from the journal, schedule, and date. Sync answers, skips, and snoozes by prompt. After a device wakes, show only the latest outstanding prompt from today for each journal.

### Spaced review and incremental writing

Use spaced review to revisit ideas, refine drafts over several sessions, reconsider commitments, and practice recall. I can open a note, edit its Markdown, and decide when to revisit it. GTD Review still checks commitments and project progress separately.

**Decision 21. Select notes by query and share one review schedule per note.** Any note kind can participate without enrollment. A saved or ad hoc query selects the notes for a session. For a handpicked set, I can link to drafts from a “Writing this month” memo and review the notes it links to.

Each note has one review schedule and history across all matching views. If I revise a draft in a project review and set its next review for Friday, it also waits until Friday in a topic review. Changing a query or removing a link leaves the note’s schedule and history intact.

Keep review dates independent of task dates. Keep Inbox items out until processed. By default, leave out owned images and tasks that already have a schedule, deadline, or recurrence.

**Decision 22. Review the oldest due date first.** Group matching notes by review date, starting with the oldest overdue day and ending with today. Leave future dates out. Treat a never-reviewed note with no review date as due today. Shuffle it together with notes explicitly due today. Shuffle each day’s group once per session so the order stays stable while I work.

Show elapsed session time, my position in the filtered queue (for example, “12 of 84”), and the review date of the current group. I can stop at any point without a quota or time limit. Building the queue leaves notes unchanged. If I stop before reaching a new note, it joins the next session’s current-day group. A missed explicit review date stays overdue.

**Decision 23. Rate each review according to its purpose.** In incremental writing, a productive session is a reason to return sooner. In learning, easy recall is a reason to wait longer. Both modes update the same next review date for the note. Preserve the mode and the original response in review history.

| Mode | First action | Middle action | Last action |
| --- | --- | --- | --- |
| Incremental writing and refinement | Fruitful → sooner | Skip | Unfruitful → later |
| Memory and learning | Easy → later | Skip | Hard → sooner |

**Decision 24. One scheduler, with a Writing/Learning toggle during review.** Use [FSRS-7 in the shared Rust core](https://github.com/open-spaced-repetition/fsrs-rs/releases/tag/v7.0.0) for both modes. Each note has one scheduling state, one next review date, and one history. The toggle changes only the button labels and order. I can switch while looking at any note without changing the note, resetting its progress, or rescheduling it.

Fruitful and Hard invoke the same sooner action. Unfruitful and Easy invoke the same later action. Both use the note’s current state, including ratings made in the other mode. The [FSRS model](https://github.com/open-spaced-repetition/awesome-fsrs/wiki/The-Algorithm) predicts recall, so treat intervals based on mixed writing and learning feedback as suggestions for when to revisit the note. A productive writing session says nothing about whether I remembered it.

Proposed mapping follows [Anki’s two-button approach](https://docs.ankiweb.net/manual/studying) with Again for sooner and Good for later. Commonplace’s Hard means I want more practice. The internal FSRS grade called Hard assumes successful recall.

**Decision 25. Skip for this session only.** In either mode, Skip moves to the next note and keeps the skipped note out for the rest of the session. It records no rating and leaves the note’s review history, FSRS state, and due date unchanged. The note is eligible again in the next matching session, even later the same day.

**Decision 26. Suspend spaced review until manually resumed.** Suspension excludes a note from every spaced review session while keeping it available in search and ordinary views. Preserve its FSRS state, review history, and due date. On resuming, apply the usual queue rules. If the due date passed during suspension, the note returns as overdue.

Add explicit recall cards later, including front/back and cloze cards linked to their source notes.

## Writing, finding, and reusing notes

- **Capture and return.** Keep the Linux tray and keyboard shortcut, plus Android sharing, Quick Settings tile, and home-screen shortcut. After saving, return to the app or search I was using.
- **Edit in place.** Autosave Markdown and reveal syntax at the cursor. Keep list continuation, indentation, checklist toggles, inline images, and undo. Use `[[` to find or create a note. Show the target’s current title unless I supplied a label. Show backlinks and restore my reading position when I go back.
- **Organize.** Star notes I need often. Keep archived material searchable and out of routine queues. Use a separate trash view with restore. Let me see Personal and Work together or filter by space while keeping capture tied to the device default.
- **Save a view.** Combine words, typed fields, missing values, and relative date ranges. Save the expression, scope, and sort together. For example, a Work query for open tasks due in the next seven days should update every morning. Use the same expressions in the app, CLI, and spaced reviews.
- **Use notes from other tools.** Keep `commonplace:note/<id>` links and `commonplace print URI`, which prints a task with its project brief for a coding agent. Return a link from CLI capture. Add Zibaldone’s JSON search results, raw Markdown reads, and guarded writes that check whether the note has changed since the caller read it.

### Ideas to evaluate against my workflows

- Use **Quick Open** to jump to a note by title. In full-text search, suggest field names, highlight matching passages, and keep the results and scroll position when opening a note.
- Copy a selection as Markdown, formatted HTML, or a fragment containing its embedded images. Support offline spelling suggestions, an editable dictionary note per space, and words ignored for one note.
- View an attachment beside its editable note in a split pane, with the ability to show or hide the note. On narrow phones, switch between the attachment and note. Print or export notes to PDF on Linux with the same tables, images, formulas, and diagrams as the editor.
- Try a reading note with links and spaced review. If I often search by author or publication date, consider adding those fields in code.

### Markdown dialect

Use Zibaldone’s note-body syntax across note kinds on Linux and Android. Store the Markdown source so I can edit it in place, read it through the CLI, and move notes between devices. Start with CommonMark plus pipe tables, task lists, strikethrough, and automatic links for bare web addresses. Use `#` for headings and display raw HTML as text.

- **List tables.** In a fenced `table` block, each outer list item is a row and each nested item is a cell. Cells can hold paragraphs, lists, code, math, and even another table. Support `header-rows` and `header-columns`, defaulting to one header row and zero header columns. Render the table as a grid and let me edit the Markdown behind each cell.
- **Math.** Use LaTeX syntax inside `$…$` for inline math and `$$…$$` or a fenced `math` block for display equations. Keep ordinary prices such as `$5 and $10` readable as text.
- **Diagrams.** Render fenced `mermaid` blocks in the note. When a diagram or formula fails to render, show its editable source and the error.
- **Text and links.** Use `=underline=`, `==highlight==`, and `===both===`. Support formatted wikilink labels and `![[id|caption]]` embeds. Keep examples literal inside ordinary code spans and blocks.

## Reference material and AI

Carry over Zibaldone’s files, images, and web clipper. Save article text, images, source URL, author, and publication date when available. Save web PDFs directly. Preserve timestamped YouTube transcripts so I can search the transcript and jump to the matching part of the video. When captions are unavailable, keep the video details and tell me the transcript is missing.

Scroll continuously through a PDF and reopen it where I left off, including on another synced device. Let me show or hide its editable note pane and remember that choice for the document. Following a highlight’s source link opens the PDF at the marked passage whenever the document is available. A highlight can become the source for a recall card.

Keep built-in AI chat alongside the current note. Try Zibaldone’s device-local session with an option to save a conversation as an editable transcript note. Let me choose which spaces the assistant can search and read. Link answers back to source notes. Follow Zibaldone’s separate web search request for current public information, even when library access is off. Show clickable citations on Linux and Android and preserve them in saved transcripts. Keep custom instructions in an ordinary note and the model selection and credentials on each device. If chat gets editing tools, use the CLI’s check for intervening edits.

## Local-first sync

Sync lets me pick up where I left off on another device and keeps extra copies in case I lose a device. If I complete a task, answer a journal prompt, or review a note on my phone, my laptop should reflect that state when it syncs.

Every edit saves to the device and works offline. Use encrypted, per-space device-to-device sync between my own devices. Send changes immediately to reachable devices and catch up as others reconnect. My work computer can sync Work alone while my phone syncs both Work and Personal. Each device keeps its own capture default.

Pair my devices nearby or by QR code. Let me choose which spaces each device syncs and run **Sync now**. For each space, show the last successful sync and any failures per device. Show which devices have confirmed a complete copy including attachments, and which local changes or files still need a second confirmed copy.

**Decision 38. Choose attachment replication separately for each space on each device.** Default to full replication on Linux and on-demand downloads on Android. Both modes keep all synced notes and Markdown bodies available offline. Full replication also downloads every attachment. On-demand mode fetches files when opened and caches them locally. An uncached file needs a reachable peer with a copy.

On a device using on-demand downloads, keep newly captured files out of cache eviction until a device storing a full copy of that space confirms it has them.

### Offline edits

Assume I normally edit on one device at a time. Keep independent edits and use last-write-wins for conflicts. If I change a task’s due date on my phone and its body on my laptop, keep both. If I change the due date twice, use the later write. A sync retry should count each action once, including creation of the next recurring task.

### Resuming a move

Move a journal with its entries, a project with its tasks, or a series with its occurrences as one resumable operation. Include any recurring series inside the moving project in the same operation. Keep every note ID so links continue to work. Save the entire group in the destination before removing anything from the source.

1. **Mark the note for the move.** Before changing either space, save a pending move on the initiating device with the note ID, source space, destination space, and a stable ID for this move. Keep that record until cleanup finishes.
2. **Copy to the destination.** Save the note’s current state under its existing ID and make its owned files available in the destination. Leave earlier edits in the source space’s revision history. Record which move made the copy as part of that write. If required file data is still on an offline peer, leave the move pending and keep the source intact.
3. **Remove the source entry.** Once the destination copy and files are durably saved on this device, remove the note from the source space. Then clear the pending move. Each space syncs its own change when its peers are reachable.

On restart, resume each pending move from its first unfinished step. If the destination already has the completed copy for this move, skip straight to source cleanup, preserving any later edits to the copy. If cleanup already removed the source entry, clear the pending record.

### Settings and recovery

**Decision 42. Keep saved searches and review queries on the device.** Show each built-in view once, regardless of how many spaces are enabled. For example, selecting All Spaces gives me one All Projects view covering all enabled spaces. Adding a space never adds another set of built-in searches. A note’s review schedule and history still sync with the note.

**Decision 43. Follow the active space selection by default.** Saved searches and review queries use the spaces selected when I run them. I can explicitly name one or more spaces in the expression to fix the scope across changes to the active selection. A copied search preserves that choice. If a named space is unavailable on this device, indicate which space is missing and search only the available named spaces. If none are available, show no results.

Support manual reuse with a proposed **Copy search** action. Copy the name, query, scope, and sort as text I can paste into a synced memo. On another device I can open the search and save an independent local copy. If that device already has the same definition, offer to open it. Later edits stay local.

Keep window layout, capture defaults, notification preferences, and credentials on the device.

**Decision 39. Start with Trash and external backups.** Restore trashed notes in the app. Replace a lost device from a complete copy on another device. Because edits and deletions sync, use external backups to recover overwritten content or permanently deleted notes. Document how to back up and restore a complete space, including attachments, and verify the procedure on a separate test library.

**Decision 40. Retain note revisions from the first release.** Preserve enough history to reconstruct earlier note content after saving, reopening, syncing, and compacting storage. Later, let me browse a note’s revisions, compare changes, and restore earlier content as a new edit to the same note. Preserve intervening revisions so I can undo a restore.

Start by testing [Loro’s full snapshots and historical checkout](https://docs.rs/loro/latest/loro/) with the existing per-space update log. Verify that an earlier Markdown body and typed field can both be recovered on a second device after compaction.

**Decision 41. Keep revisions in the space where the edits happened.** The destination starts its revision history for the moved note with the version received at the move. Viewing earlier revisions requires access to the source space. The note keeps its ID, review schedule, and review history. Past occurrences move with a recurring series as separate notes, each with the same rule for its own revisions.

## Application architecture

**Decision 47. Share a Rust core across native clients and the CLI.** Use GTK 4 and libadwaita on Linux and Kotlin with Jetpack Compose on Android. Connect Android to Rust through UniFFI. The core owns the note model, storage, synchronization, search, GTD views, recurrence, review scheduling, and Markdown parsing.

Share editing commands and Markdown behavior where practical. Let each native interface handle rendering, text input, selection, and platform integration. Verify that the same edits produce the same Markdown on Linux and Android.

**Decision 48. Store each space in one Loro document.** Keep notes, typed fields, and revision history in the space’s document. Store binary attachments separately and reference them from file notes. Each device builds a local SQLite search index from its synced data and available files. Verify that deleting and rebuilding the index preserves all notes, attachments, and revisions.

Measure cold startup time and memory use with a large sample space containing revision history, especially on Android.

**Decision 49. Run one Linux application process with an explicit headless mode.** On the desktop, GTK calls the Rust core directly in the process that owns storage and sync. Closing the window leaves the instance running. The CLI and clipper reach it over a local Unix socket.

Keep the core and background services independent of GTK so the headless build can run under systemd without a graphical session. The always-on machine on my local network joins selected spaces as a regular peer, keeps full copies including attachments, and makes those copies available for external backups. My phone and laptop can sync through it even when they are online at different times. They can still sync directly. A future service such as CalDAV could use this machine if I revisit calendar integration.

### Technology candidates

| Area | Starting point | Why it fits Commonplace |
| --- | --- | --- |
| Persistence and sync | Commonplace’s snapshot and update log, iroh with Tokio for encrypted peer connections | Save offline edits incrementally and exchange missing changes. Use Android WorkManager for background catch-up. Keep the existing UUIDv7 and lowercase Base32 format for ordinary note IDs. |
| Search and files | SQLite FTS5 through rusqlite, BLAKE3 for content-addressed files | Search titles, Markdown, typed fields, and extracted PDF text. Show ranked snippets and backlinks. |
| Editing and reading | pulldown-cmark for shared Markdown parsing, Poppler for PDF rendering and text extraction on Linux | Reuse Zibaldone’s approach to link labels, selections, and undo. Try inline images, touch selection, and keyboard input on both platforms before committing to a custom editor. Check that the Android PDF reader can reopen the same highlights. |
| Math and diagrams | Zibaldone’s RaTeX and merman renderers with resvg | Render offline in the Rust core. Cache the result by source and rendering mode. Keep rendering behind a Cargo feature so quick tests can skip those dependencies. |
| Web clipper | TypeScript Firefox extension using Defuddle and native messaging | Send clips to the local instance even when the window is closed. |
| Editor tools | Loro UndoManager, Spellbook with Hunspell dictionaries, and CBOR for clipboard fragments | Undo local edits while retaining synced changes, check spelling offline, and carry images with copied Markdown. |
| PDF export | Typst behind an optional Linux Cargo feature | Typeset the same parsed Markdown and reuse rendered math and diagrams. |
| Background work | Tokio workers and streaming requests through reqwest | Keep indexing, file transfers, rendering, and chat responses from blocking typing or capture. |

Use the original Commonplace Android app as the reference for mobile behavior. Zibaldone describes Android in its design documents. For recurring tasks, start from Zibaldone’s implementation and adapt the calendar examples in `vibes/commonplace-recurring-actions-test-cases.md` to the separate occurrence model.

## Fast Rust builds with Nix

Adopt Zibaldone’s Nix flake and Crane approach from the first Rust build. The goal is to edit Commonplace, run tests, and rebuild the NixOS package while reusing compiled dependencies.

- **Packages and checks.** Pin nixpkgs and Crane. Use `craneLib.buildDepsOnly` to cache compiled dependencies in the Nix store. Pass the same `cargoArtifacts` to the development package, production package, and workspace tests under `nix flake check`. Keep the toolchain, native GTK inputs, and compiler flags consistent. Give the Firefox extension its own build inputs.
- **Local development.** Use devenv, incremental Cargo builds, the mold linker, and cargo-nextest. Follow Zibaldone’s lean debug profiles and use sccache for external dependencies. Give each worktree its own `target/`, seeded from the main checkout with copy-on-write where available. Rebuild workspace crates from the current worktree.
- **Verification.** After a warm build, change one Rust source file and check that the dependency derivation stays the same across Linux packages and tests. Keep development data separate from the real library. Run two isolated instances to exercise sync and interrupted moves, and use a controllable date for recurrence, prompts, and reviews. Start the headless build without a display and verify CLI access and sync after a restart.

## Development practices

Record hard-to-reverse choices and their rationale in short decision records. Keep the current storage, sync, Markdown, and CLI specifications alongside the code they describe. Develop shared features on Linux and Android together using the same sample libraries. Exercise GTK under headless Sway and check the same workflows on Android.

Make development builds the default from source. Give development and production their own app IDs, commands, sockets, storage, and clipper identities so both can run side by side.

## Proposed build order

**Decision 46. Start with an empty library.** I can bring over individual notes manually. Use the original Commonplace and Zibaldone as references for behavior and implementation. Revisit a migrator only if enough material needs to come over to justify one.

**Decision 50. Start with end-to-end quick capture.** Build the shared Rust core, Nix packages, Linux and Android clients, CLI, and headless sync peer together. Limit the first milestone to memos. The acceptance test is to capture a memo offline on the phone, reconnect, find it in Inbox on Linux, edit it through the CLI, and see the edit on the phone.

1. **Capture and sync.** Verify the round trip above on paired devices. Check that capture always lands in the device’s default space. Restart with unsynced changes and confirm they survive. Test the always-on peer as an intermediary and restore an external backup.
2. **Follow through.** Link to a memo, make it a task, then promote it to a project. Verify that the original link works after each conversion and after an offline move to another space. Find the project through a focused view, search, and the CLI.
3. **Run the weekly routine.** Work through a GTD review, complete or skip a recurring task and see its successor, answer a journal prompt, and try a spaced-review session scoped by a saved filter.
4. **Connect the rest of the library.** Bring in files, images, PDF highlights, and web clips including YouTube transcripts. Add AI chat once the app can retrieve and cite the notes and captures it uses. Add recall cards once note review is useful in daily use.

Use a small sample library to verify task selection, recurrence, and the first review queue on both platforms.
