package systems.thoughtfull.commonplace

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Intent
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.listSaver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.core.net.toUri
import androidx.lifecycle.compose.LifecycleEventEffect
import androidx.lifecycle.Lifecycle
import systems.thoughtfull.commonplace.core.WritingKey
import systems.thoughtfull.commonplace.core.WritingSession
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay

// A clean note in Back history only needs the directed selection. Keeping its whole body
// would also turn a later sync into an apparent local edit when returning through a link.
internal class MemoDraft(private val resume: TextRange = TextRange.Zero) {
    var value by mutableStateOf(TextFieldValue())
    var version by mutableStateOf<String?>(null)

    fun load(body: String) {
        value = TextFieldValue(body, if (version == null) resume else value.selection)
    }

    companion object {
        fun saver(savedBody: () -> String?) = listSaver<MemoDraft, Any>(
            save = { draft ->
                val field = draft.value
                val range = if (draft.version == null) draft.resume else field.selection
                val selection = listOf(range.start, range.end)
                val version = draft.version
                if (version == null || field.text == savedBody()) selection
                else selection + listOf(version, field.text)
            },
            restore = {
                val selection = TextRange(it[0] as Int, it[1] as Int)
                MemoDraft(selection).apply {
                    if (it.size == 4) {
                        version = it[2] as String
                        value = TextFieldValue(it[3] as String, selection)
                    }
                }
            },
        )
    }
}

@Composable
fun Editor(
    library: Library, id: String, status: Status, open: (String) -> Unit, done: () -> Unit,
    highlight: String? = null, chat: () -> Unit,
) {
    var note by remember { mutableStateOf<Note?>(null) }
    var members by remember { mutableStateOf(emptyList<Note>()) }
    var preview by remember { mutableStateOf(emptyList<String>()) }
    var finishing by remember { mutableStateOf<Note?>(null) }
    var backlinks by remember { mutableStateOf(emptyList<Note>()) }
    var related by remember { mutableStateOf(emptyMap<String, Note>()) }
    val document = rememberSaveable(saver = remember { MemoDraft.saver { note?.body } }) { MemoDraft() }
    var draft by document::value
    var baseVersion by document::version
    // Autosave updates the version while the same local editor keeps the undo stack.
    var revision by remember(id) { mutableIntStateOf(0) }
    val session = remember(id, revision) { WritingSession(draft.text) }
    DisposableEffect(session) { onDispose { session.close() } }
    fun replaceBody(body: String) {
        if (body != draft.text) {
            document.load(body)
            revision++
        }
    }
    var targets by remember { mutableStateOf(emptyMap<String, Note>()) }
    LaunchedEffect(session, draft.text, status.generation) {
        if (!draft.text.contains("[[") && !draft.text.contains("commonplace:note/")) {
            targets = emptyMap()
        } else {
            delay(120)
            val ids = session.targets()
            targets = library.resolve(ids).filterValues { !it.trashed }
        }
    }
    var menu by remember { mutableStateOf(false) }
    var previewMode by rememberSaveable(id) { mutableStateOf<Boolean?>(null) }
    var wideNotes by rememberSaveable { mutableStateOf(true) }
    var phoneNotes by rememberSaveable { mutableStateOf(false) }
    var pdfNotes by rememberSaveable { mutableStateOf<Boolean?>(null) }
    val fileState = rememberSaveableStateHolder()
    val noteScroll = rememberLazyListState()
    var dialog by rememberSaveable { mutableStateOf<String?>(null) }
    var error by remember { mutableStateOf<String?>(null) }
    var refresh by remember { mutableIntStateOf(0) }
    val action = rememberAction()
    val context = LocalContext.current
    var linkStart by rememberSaveable { mutableIntStateOf(-1) }
    var linkSource by rememberSaveable { mutableStateOf("") }
    fun pickLink(token: String?) {
        previewMode = false
        linkSource = token ?: draft.text.substring(draft.selection.min, draft.selection.max)
        linkStart = if (token == null) draft.selection.min else
            (draft.selection.max - token.length).takeIf { it >= 0 && draft.text.startsWith(token, it) }
                ?: (draft.selection.min - 2).coerceAtLeast(0)
        dialog = "link"
    }

    val wide = LocalConfiguration.current.screenWidthDp >= 840
    val readingHeight = (LocalConfiguration.current.screenHeightDp.dp - 265.dp).coerceAtLeast(280.dp)

    LaunchedEffect(status.generation, refresh) {
        try {
            val latest = library.get(id)
            if (pdfNotes == null && latest.attachment?.isPdf == true && !latest.trashed) {
                val visible = library.pdfNotesVisible(latest)
                // A link to a mark takes precedence over the phone's last visible pane.
                pdfNotes = visible && (highlight == null || wide)
            }
            if (baseVersion == null || (!action.busy && draft.text == note?.body)) {
                replaceBody(latest.body)
                baseVersion = latest.version
            }
            if (previewMode == null) previewMode = latest.opensInPreview
            note = latest
            error = null
            members = when (latest.kind) {
                "project" -> library.list(project = id)
                "journal" -> library.list(journal = id)
                "series" -> library.list(series = id)
                else -> emptyList()
            }
            if (latest.kind == "series") preview = library.preview(id = id)
            backlinks = library.list(backlinks = id)
            val refs = latest.links + listOfNotNull(latest.owner, latest.project, latest.blocker, latest.journal, latest.series) + members.mapNotNull { it.blocker }
            related = library.resolve(refs)
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            error = e.message ?: "Note unavailable"
        }
    }

    val dirty = baseVersion != null && draft.text != note?.body
    fun perform(next: suspend () -> Unit) {
        val body = draft.text
        val version = baseVersion
        action {
            if (dirty && version != null) {
                check(body.isNotBlank()) { "Write something or discard your changes." }
                val updated = library.edit(id, body, version)
                note = updated
                baseVersion = updated.version
            }
            next()
            refresh++
        }
    }
    fun change(vararg fields: Pair<String, Any?>) = perform { note = library.update(id, *fields) }
    fun navigate(target: String) {
        if (!action.busy && target != id) perform { open(note?.destination(target) ?: target) }
    }
    val saveable = note != null && dirty && !action.busy && action.error == null && draft.text.isNotBlank()
    LaunchedEffect(draft.text, saveable) {
        if (saveable) {
            delay(600)
            perform {}
        }
    }
    LifecycleEventEffect(Lifecycle.Event.ON_PAUSE) { if (saveable) perform {} }
    fun close() {
        if (action.busy) return
        if (dirty && (action.error != null || draft.text.isBlank() || note == null)) dialog = "discard"
        else if (dirty) perform { done() } else done()
    }
    BackHandler { close() }

    val current = note
    val previewing = previewMode == true
    val fileView = current?.attachment != null && !current.trashed
    val pdf = current?.attachment?.isPdf == true
    val notesVisible = if (pdf) pdfNotes == true else if (wide) wideNotes else phoneNotes
    ClassicChrome {
        TextButton(onClick = ::close, enabled = !action.busy) {
            Text(if (current?.kind == "memo" || current?.article != null || current?.attachment != null) "‹  Memos" else "‹  Back")
        }
        Spacer(Modifier.weight(1f))
        if (fileView) TextButton(enabled = !action.busy, onClick = {
            if (pdf) action { pdfNotes = library.pdfNotesVisible(current, !notesVisible) }
            else if (wide) wideNotes = !wideNotes else phoneNotes = !phoneNotes
        }) {
            Text(if (!notesVisible) "Show notes" else if (wide) "Hide notes" else "Show file")
        }
        if (current != null && !current.trashed) Box {
            TextButton(enabled = !action.busy, onClick = { menu = true }) { Text("Actions  ▾") }
            DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
                @Composable fun option(name: String, click: () -> Unit) {
                    DropdownMenuItem(text = { Text(name) }, onClick = { menu = false; click() })
                }
                option("Edit space dictionary…") {
                    perform {
                        val dictionary = library.call("spelling_dictionary", "id" to id, "space" to current.space)
                        open(dictionary.getString("id"))
                    }
                }
                option("Chat") { perform { chat() } }
                if (current.kind == "memo") option("Make task") {
                    perform { note = library.convert(id, "task") }
                }
                if (current.kind == "memo" || (current.kind == "task" && current.series == null)) option("Make project") {
                    perform { note = library.convert(id, "project") }
                }
                if (current.owner == null) option(if (current.inbox) "Process" else "Send to Inbox") {
                    perform { library.process(id, !current.inbox); done() }
                }
                if (current.owner == null) option(if (current.planning) "Remove from Plan" else "Add to Plan") {
                    change("planning" to !current.planning)
                }
                HorizontalDivider()
                if (current.owner == null) option("Review history") { dialog = "history" }
                if (current.owner == null) option(if (current.suspended) "Resume spaced review" else "Suspend spaced review") {
                    perform { library.weekly("suspend", "id" to id, "suspended" to !current.suspended) }
                }
                HorizontalDivider()
                if (current.owner != null) {
                    option("Open article") { navigate(current.owner) }
                    option("Make standalone image") {
                        perform { note = library.call("promote_image", "id" to id).note() }
                    }
                } else option("Move to space") { dialog = "move" }
                option(if (current.kind == "project") "Copy project and tasks" else "Make a copy") {
                    perform { open(library.copy(id).id) }
                }
                if (current.owner == null) {
                    option(if (current.archived) "Unarchive" else "Archive") { change("archived" to !current.archived) }
                    option("Move to Trash") { dialog = "trash" }
                }
            }
        }
    }
    ActionStatus(action)
    error?.let { Failure(it) { if (current == null) close() else error = null } }
    if (dirty && action.error != null && draft.text.isNotBlank()) {
        TextButton(onClick = { action { library.capture(draft.text); done() } }) { Text("Save a copy in Inbox") }
    }
    if (current == null) {
        if (error == null) LinearProgressIndicator(Modifier.fillMaxWidth())
    } else {
        Row(Modifier.fillMaxSize()) {
            if (fileView && (wide || !notesVisible)) {
                fileState.SaveableStateProvider(current.id + "/" + current.attachment?.blob) {
                    FilePanel(library, current, modifier = Modifier.weight(1.5f).fillMaxHeight().padding(12.dp),
                        viewer = true, highlight = highlight, generation = status.generation, open = ::navigate)
                }
                if (wide && notesVisible) VerticalDivider(Modifier.fillMaxHeight())
            }
            if (!fileView || notesVisible) LazyColumn(Modifier.weight(1f).fillMaxHeight(), state = noteScroll,
                contentPadding = PaddingValues(horizontal = 18.dp, vertical = 8.dp)) {
                item {
                    WorkspaceTitle(current.displayTitle, Modifier.padding(top = 7.dp, bottom = 9.dp))
                    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                        Label(status.spaceName(current.space) + if (current.inbox) "  ·  Inbox" else "", Modifier.weight(1f))
                        Label(if (dirty) "Unsaved changes" else "Saved on device")
                    }
                    if (current.trashed) {
                        Button(enabled = !action.busy, onClick = { change("trashed" to false) }) { Text("Restore from Trash") }
                    } else if (current.work) {
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            Checkbox(current.completed, enabled = !action.busy && !current.skipped && !(current.series != null && current.completed),
                                onCheckedChange = { if (current.series == null) change("completed" to it) else finishing = current })
                            Text(if (current.skipped) "Skipped" else if (current.completed) "Completed" else current.status.caption(),
                                Modifier.weight(1f), style = MaterialTheme.typography.titleMedium)
                            TextButton(enabled = !action.busy, onClick = { dialog = "details" }) { Text("Edit details") }
                        }
                    }
                    current.owner?.let { article ->
                        Reference("Part of", related[article]) { navigate(article) }
                    }
                    current.article?.let { article ->
                        if (article.byline.isNotBlank()) Label(article.byline, Modifier.padding(top = 6.dp))
                        if (article.capturedAt > 0) Label("Clipped " + timestamp(article.capturedAt),
                            Modifier.padding(top = 3.dp))
                    }
                    (current.article?.url ?: current.attachment?.sourceUrl)?.let { url ->
                        if (url.startsWith("https://") || url.startsWith("http://")) {
                            Text(url, Modifier.fillMaxWidth().clickable {
                                runCatching { context.startActivity(Intent(Intent.ACTION_VIEW, url.toUri())) }
                                    .onFailure { error = "No browser available to open this source." }
                            }.padding(vertical = 8.dp), style = MaterialTheme.typography.bodyMedium,
                                color = MaterialTheme.colorScheme.primary, maxLines = 2, overflow = TextOverflow.Ellipsis)
                        }
                    }
                    current.highlight?.let { pdf ->
                        ClassicButton("View highlight on page ${pdf.page}") { navigate(pdf.target(current.id)) }
                    }
                    current.journal?.let { key -> Reference("Journal", related[key]) { navigate(key) } }
                    current.series?.let { key ->
                        Reference("Series", related[key]) { navigate(key) }
                        if (!current.completed && !current.skipped && !current.trashed) {
                            OutlinedButton(enabled = !action.busy, onClick = { finishing = current }) { Text("Complete or skip") }
                        }
                    }
                    val summary = current.summary(related[current.blocker])
                    if (summary.isNotBlank()) Label(summary, Modifier.padding(bottom = 6.dp))
                    current.project?.let { key ->
                        Reference("Project", related[key]) { navigate(key) }
                    }
                    current.blocker?.let { key ->
                        Reference("Prerequisite", related[key]) { navigate(key) }
                    }
                }
                item {
                    Row(Modifier.fillMaxWidth().padding(vertical = 6.dp), verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        ClassicSegment(listOf("Markdown", "Preview"), if (previewing) "Preview" else "Markdown") {
                            previewMode = it == "Preview"
                        }
                        Spacer(Modifier.weight(1f))
                        if (!current.trashed) ClassicButton("Insert link") { pickLink(null) }
                    }
                    if (previewing) {
                        MarkdownPreview(library,
                            current.previewSource(draft.text),
                            Modifier.fillMaxWidth().height(if (current.opensInPreview) readingHeight else 345.dp).classicPanel().padding(2.dp),
                            open = ::navigate)
                    } else LiveMarkdown(
                        session, draft, targets, current.trashed && !dirty, library, status.generation, current,
                        changed = { draft = it }, pick = ::pickLink,
                        follow = { target ->
                            when {
                                target.startsWith("http://") || target.startsWith("https://") ->
                                    runCatching { context.startActivity(Intent(Intent.ACTION_VIEW, target.toUri())) }
                                target.startsWith("commonplace:note/") -> navigate(target.substringAfter('/'))
                                target.substringBefore('#').matches(Regex("[0-9a-hjkmnp-tv-z]{26}")) -> navigate(target)
                            }
                        },
                    )
                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                        TextButton(onClick = {
                            val clipboard = context.getSystemService(ClipboardManager::class.java)
                            clipboard?.setPrimaryClip(ClipData.newPlainText("Note link", current.uri))
                        }) { Text("Copy link") }

                    }
                }
                if (current.kind == "entry" && !current.trashed) item {
                    current.answerLabels().forEach { Text(it, Modifier.padding(vertical = 4.dp)) }
                    OutlinedButton(onClick = { perform { dialog = "answers" } }) { Text("Edit answers and date") }
                }
                if (current.kind == "journal" && !current.trashed) {
                    item {
                        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                            TextButton(onClick = { perform { dialog = "questions" } }) { Text("Questions & prompts") }
                            Button(enabled = !current.archived, onClick = { perform { dialog = "entry" } }) { Text("New entry") }
                        }
                        if (members.isNotEmpty()) JournalTrends(members)
                        SectionTitle("Entries")
                        if (members.isEmpty()) Label("No entries yet")
                    }
                    itemsIndexed(members, key = { _, entry -> entry.id }) { _, entry ->
                        EntryRow(entry, null) { navigate(entry.id) }
                    }
                }
                if (current.kind == "series" && !current.trashed) {
                    item {
                        val rule = current.recurrence
                        if (rule != null) Text(rule.mode.caption() + "  ·  Every ${rule.every} ${rule.unit}(s)")
                        TextButton(onClick = { perform { dialog = "series" } }) { Text("Edit recurrence") }
                        Label("Future cycles  ·  " + preview.joinToString("  ·  "))
                        SectionTitle("Occurrences")
                    }
                    itemsIndexed(members, key = { _, task -> task.id }) { _, task ->
                        MemberRow(task, related[task.blocker], !action.busy, 0, 1, { navigate(task.id) },
                            { finishing = task }, {})
                    }
                }
                if (current.kind == "project" && !current.trashed) {
                    item {
                        HorizontalDivider()
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            Text("Tasks", Modifier.weight(1f), style = MaterialTheme.typography.titleMedium)
                            Label("${members.count { it.completed }} of ${members.size}")
                            TextButton(enabled = !action.busy && !current.archived,
                                onClick = { dialog = "add" }) { Text("Add task") }
                        }
                    }
                    itemsIndexed(members, key = { _, task -> task.id }) { index, task ->
                        MemberRow(task, related[task.blocker], !action.busy, index, members.size, { navigate(task.id) },
                            { if (task.series == null) perform { library.update(task.id, "completed" to !task.completed) }
                              else finishing = task },
                            { perform { library.reorder(task.id, it) } })
                    }
                }
                if (current.links.isNotEmpty()) item {
                    SectionTitle("Links")
                    current.links.forEach { key ->
                        Reference(null, related[key]) { navigate(key) }
                    }
                }
                if (backlinks.isNotEmpty()) item {
                    SectionTitle("Backlinks")
                    backlinks.forEach { target ->
                        Reference(null, target) { navigate(target.id) }
                    }
                }
                if (!current.trashed && current.inbox) item {
                    Button(enabled = !action.busy, onClick = {
                        perform { library.process(id, false); done() }
                    }, modifier = Modifier.fillMaxWidth().padding(vertical = 16.dp)) {
                        Text(if (current.kind == "memo") "Keep memo" else "Process")
                    }
                }
            }
        }
        finishing?.let { task ->
            FinishOccurrence(task, { finishing = null }) { skip, comment ->
                finishing = null
                perform { library.finish(task.id, skip, comment) }
            }
        }
        when (dialog) {
            "history" -> ReviewHistory(library, current) { dialog = null }
            "series" -> SeriesForm(library, current, null, current.body, { dialog = null }) { dialog = null; refresh++ }
            "questions" -> JournalForm(library, current, current.body, { dialog = null }) { dialog = null; refresh++ }
            "entry" -> EntryForm(library, id, cancel = { dialog = null }) { dialog = null; open(it.id) }
            "answers" -> EntryForm(library, current.journal.orEmpty(), current, cancel = { dialog = null }) {
                replaceBody(it.body)
                baseVersion = it.version
                note = it
                dialog = null
                refresh++
            }
            "details" -> WorkDetails(library, status, current, related, cancel = { dialog = null }) { fields ->
                dialog = null
                if (fields.isNotEmpty()) change(*fields.toTypedArray())
            }
            "add" -> NewNote(library, status.spaceName(current.space), id, { dialog = null }) {
                refresh++
                dialog = null
            }
            "link" -> NotePicker(library, status, "Insert link", id,
                createLink = true, linkSpace = current.space, initialQuery = linkSource.removeSurrounding("[[", "]]").removePrefix("[["),
                cancel = { dialog = null }) { target ->
                val result = session.command(WritingKey.LINK, false, linkStart, target.id, linkSource)
                if (result != null) {
                    draft = result.field()
                    targets = targets + (target.id to target)
                } else error = "The selected text changed"
                dialog = null
            }
            "move" -> MoveNote(current, status, cancel = { dialog = null }) { target ->
                dialog = null
                perform { note = library.move(id, target) }
            }
            "trash" -> AlertDialog(
                onDismissRequest = { dialog = null },
                title = { Text(when (current.kind) {
                    "project" -> "Trash project and tasks?"
                    "series" -> "Trash series and occurrences?"
                    "journal" -> "Trash journal and entries?"
                    else -> "Trash this note?"
                }) },
                text = { Text("You can restore it from More → Trash.") },
                confirmButton = {
                    TextButton(onClick = {
                        dialog = null
                        perform { library.update(id, "trashed" to true); done() }
                    }) { Text("Move to Trash") }
                },
                dismissButton = { TextButton(onClick = { dialog = null }) { Text("Cancel") } },
            )
        }
    }
    if (dialog == "discard") AlertDialog(
        onDismissRequest = { dialog = null },
        title = { Text("Discard unsaved changes?") },
        confirmButton = { TextButton(onClick = done) { Text("Discard") } },
        dismissButton = { TextButton(onClick = { dialog = null }) { Text("Keep editing") } },
    )
}

@Composable
private fun SectionTitle(text: String) {
    HorizontalDivider()
    Text(text, Modifier.padding(top = 14.dp, bottom = 4.dp), style = MaterialTheme.typography.titleMedium)
}

@Composable
private fun Reference(label: String?, target: Note?, open: () -> Unit) {
    TextButton(enabled = target != null, onClick = open) {
        Text((label?.let { "$it  ·  " } ?: "") + (target?.displayTitle ?: "Unavailable on this device"),
            maxLines = 2, overflow = TextOverflow.Ellipsis)
    }
}

@Composable
private fun MemberRow(
    task: Note, blocking: Note?, enabled: Boolean, index: Int, count: Int, open: () -> Unit, toggle: () -> Unit,
    reorder: (String) -> Unit,
) {
    var menu by remember { mutableStateOf(false) }
    Row(Modifier.fillMaxWidth().clickable(onClick = open).padding(vertical = 4.dp),
        verticalAlignment = Alignment.CenterVertically) {
        Checkbox(task.completed, enabled = enabled && !task.skipped && !(task.series != null && task.completed), onCheckedChange = { toggle() })
        Column(Modifier.weight(1f)) {
            Text(task.displayTitle, maxLines = 2, overflow = TextOverflow.Ellipsis)
            task.summary(blocking).takeIf { it.isNotEmpty() }?.let { Label(it) }
        }
        if (count > 1) Box {
            TextButton(enabled = enabled, onClick = { menu = true }) { Text("Move") }
            DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
                DropdownMenuItem(text = { Text("Move up") }, enabled = index > 0,
                    onClick = { menu = false; reorder("up") })
                DropdownMenuItem(text = { Text("Move down") }, enabled = index < count - 1,
                    onClick = { menu = false; reorder("down") })
            }
        }
    }
}

@Composable
private fun MoveNote(note: Note, status: Status, cancel: () -> Unit, move: (String) -> Unit) {
    AlertDialog(
        onDismissRequest = cancel, title = { Text("Move to space") },
        text = {
            val options = status.spaces.filter { it.id != note.space }
            when {
                note.series != null -> Text("Move the series to take all its occurrences with it.")
                note.journal != null -> Text("Move the journal to take all its entries with it.")
                note.project != null -> Text("Clear the project in Edit details first, or move the entire project.")
                options.isEmpty() -> Text("Create or join another space in Spaces & sync first.")
                else -> LazyColumn {
                    if (note.kind == "project") item { Text("All tasks move with the project.") }
                    if (note.kind == "series") item { Text("All occurrences move with the series.") }
                    if (note.kind == "journal") item { Text("All entries move with the journal.") }
                    itemsIndexed(options) { _, target ->
                        TextButton(onClick = { move(target.id) }) {
                            Text(target.name + "  ·  " + target.id.take(8))
                        }
                    }
                }
            }
        },
        confirmButton = { TextButton(onClick = cancel) { Text("Cancel") } },
    )
}
