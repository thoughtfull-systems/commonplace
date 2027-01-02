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

private enum class DraftTarget { Title, Task, Document }

@Composable
fun Editor(
    library: Library, id: String, status: Status, taskDrafts: MutableMap<String, String>,
    open: (String) -> Unit, done: () -> Unit,
    highlight: String? = null, chat: () -> Unit,
) {
    val document = rememberEditorDraft()
    var note by document::stored
    val draft = document.value
    var baseVersion by document::version
    var activeTask by rememberSaveable(id) { mutableStateOf<String?>(null) }
    val child = key(activeTask) { rememberEditorDraft() }
    var rename by rememberSaveable(id) { mutableStateOf<String?>(null) }
    var originalTitle by rememberSaveable(id) { mutableStateOf("") }
    var savedTitle by rememberSaveable(id) { mutableStateOf("") }
    var taskInput by rememberSaveable(id, stateSaver = TextFieldValue.Saver) { mutableStateOf(TextFieldValue()) }
    var quickDraft by remember(id) { mutableStateOf(taskDrafts[id].orEmpty()) }
    fun draftTask(text: String) {
        quickDraft = text
        if (text.isEmpty()) taskDrafts.remove(id) else taskDrafts[id] = text
    }
    var adding by rememberSaveable(id) { mutableStateOf(false) }
    var focusEntry by remember { mutableStateOf(false) }
    var showCompleted by rememberSaveable(id) { mutableStateOf(false) }
    var focusChild by remember { mutableStateOf(false) }
    var members by remember { mutableStateOf(emptyList<Note>()) }
    var preview by remember { mutableStateOf(emptyList<String>()) }
    var finishing by remember { mutableStateOf<Note?>(null) }
    var backlinks by remember { mutableStateOf(emptyList<Note>()) }
    var related by remember { mutableStateOf(emptyMap<String, Note>()) }
    var menu by remember { mutableStateOf(false) }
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
    var detailTarget by remember { mutableStateOf<Note?>(null) }
    val wide = LocalConfiguration.current.screenWidthDp >= 840

    LaunchedEffect(status.generation, refresh, activeTask) {
        try {
            val latest = library.get(id)
            if (pdfNotes == null && latest.attachment?.isPdf == true && !latest.trashed) {
                val visible = library.pdfNotesVisible(latest)
                // A link to a mark takes precedence over the phone's last visible pane.
                pdfNotes = visible && (highlight == null || wide)
            }
            document.receive(latest, action.busy)
            error = null
            members = when (latest.kind) {
                "project" -> library.list(project = id)
                "journal" -> library.list(journal = id)
                "series" -> library.list(series = id)
                else -> emptyList()
            }
            val selected = members.firstOrNull { it.id == activeTask }
            if (selected != null) {
                child.receive(selected, action.busy)
                if (!showCompleted && selected.completed && !child.dirty && !action.busy) activeTask = null
            } else if (activeTask != null) {
                if (child.dirty && child.stored == null) {
                    // Recreate a restored drawer even after a peer moved the task.
                    child.receive(library.get(checkNotNull(activeTask)), action.busy)
                } else if (!child.dirty && !action.busy) activeTask = null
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

    fun hasTitleEdit() = rename != null && taskInput.text.trim() != savedTitle &&
        taskInput.text.trim() != originalTitle.trim()
    val titleDirty = hasTitleEdit()
    var failed by remember { mutableStateOf<DraftTarget?>(null) }
    val pending = when {
        failed == DraftTarget.Title && titleDirty -> DraftTarget.Title
        failed == DraftTarget.Task && child.dirty -> DraftTarget.Task
        failed == DraftTarget.Document && document.dirty -> DraftTarget.Document
        titleDirty -> DraftTarget.Title
        child.dirty -> DraftTarget.Task
        document.dirty -> DraftTarget.Document
        else -> null
    }

    val dirty = pending != null

    fun perform(next: suspend () -> Unit) {
        action {
            failed = null
            // The drawer and quick rename own independent edits. Resolve a failed
            // child before attempting the project, just like closing the drawer.
            var target = DraftTarget.Title
            try {
                val key = rename
                if (key != null && hasTitleEdit()) {
                    val typed = taskInput.text
                    val latest = library.get(key)
                    val body = renamedBody(originalTitle, latest.body, typed)
                    val saved = library.edit(key, body, latest.version)
                    originalTitle = saved.body.substringBefore('\n')
                    savedTitle = typed.trim()
                    members = members.map { if (it.id == key) saved else it }
                }
                target = DraftTarget.Task
                child.flush(library)
                target = DraftTarget.Document
                document.flush(library)
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                failed = target
                throw e
            }
            // A close or navigation must never drop text typed during the write.
            if (!document.dirty && !child.dirty && !hasTitleEdit()) next()
            refresh++
        }
    }
    fun recover(target: DraftTarget, copy: Boolean) {
        dialog = null
        action {
            when (target) {
                DraftTarget.Document -> document.recover(library, id, copy)
                DraftTarget.Task -> child.recover(library, checkNotNull(activeTask), copy)
                DraftTarget.Title -> {
                    val key = checkNotNull(rename)
                    val typed = taskInput.text
                    val latest = library.get(key)
                    if (copy) library.capture(titleDraftBody(latest.body, typed))
                    if (typed == taskInput.text) rename = null
                }
            }
            failed = null
            refresh++
        }
    }
    fun change(vararg fields: Pair<String, Any?>) = perform { note = library.update(id, *fields) }
    fun navigate(target: String) {
        if (!action.busy && target != id) perform { open(note?.destination(target) ?: target) }
    }
    val saveable = note != null && dirty && !action.busy && action.error == null &&
        (!document.dirty || draft.text.isNotBlank()) && (!child.dirty || child.value.text.isNotBlank()) &&
        (!titleDirty || taskInput.text.isNotBlank())
    LaunchedEffect(draft.text, child.value.text, taskInput.text, saveable) {
        if (saveable) {
            delay(600)
            perform {}
        }
    }
    LifecycleEventEffect(Lifecycle.Event.ON_PAUSE) { if (saveable) perform {} }
    fun close() {
        if (action.busy) return
        if (dirty && (action.error != null || draft.text.isBlank() || note == null ||
            (child.dirty && child.value.text.isBlank()) || (titleDirty && taskInput.text.isBlank()))) dialog = "recover"
        else if (activeTask != null || rename != null) perform {
            activeTask = null
            rename = null
        } else if (dirty) perform { done() } else done()
    }
    BackHandler { close() }

    val current = note
    val primary = current?.let { rememberMarkdownField(document, library, status.generation, it) }
    val active = child.stored?.takeIf { it.id == activeTask }
    // A peer can complete or move an open task. Keep its field reachable
    // until the local draft has been saved or explicitly recovered.
    val currentMembers = when {
        active == null -> members
        child.dirty && members.none { it.id == active.id } -> members + active
        else -> members.map { if (it.id == active.id) active else it }
    }
    val inline = active?.let { key(it.id) { rememberMarkdownField(child, library, status.generation, it) } }
    val tools = inline?.takeIf { it.focused } ?: primary?.takeIf { it.focused }
    fun follow(target: String) {
        when {
            target.startsWith("http://") || target.startsWith("https://") ->
                runCatching { context.startActivity(Intent(Intent.ACTION_VIEW, target.toUri())) }
                    .onFailure { error = "No browser available to open this link." }
            target.startsWith("commonplace:note/") -> navigate(target.substringAfter('/'))
            target.substringBefore('#').matches(Regex("[0-9a-hjkmnp-tv-z]{26}")) -> navigate(target)
        }
    }
    fun updateWork(target: Note, fields: List<Pair<String, Any?>>) = perform {
        val updated = library.update(target.id, *fields.toTypedArray())
        if (target.id == id) note = updated else {
            members = members.map { if (it.id == updated.id) updated else it }
            if (activeTask == target.id) {
                child.receive(updated, false)
                if (updated.project != id || (!showCompleted && updated.completed)) activeTask = null
            }
        }
    }

    fun complete(task: Note) {
        if (task.series != null) perform { finishing = task }
        else updateWork(task, listOf("completed" to !task.completed))
    }
    fun closeDrawer() = perform {
        activeTask = null
        if (noteScroll.layoutInfo.visibleItemsInfo.any { it.key == "editor/$id" }) primary?.focus?.requestFocus()
    }
    fun drawer(task: Note) {
        if (activeTask == task.id) closeDrawer()
        else perform {
            rename = null
            activeTask = task.id
            focusChild = true
        }
    }
    fun beginTitle(task: Note) = perform {
        val latest = library.get(task.id)
        activeTask = null
        rename = task.id
        originalTitle = latest.body.substringBefore('\n')
        savedTitle = latest.title
        taskInput = TextFieldValue(savedTitle, TextRange(0, savedTitle.length))
    }
    fun finishTitle() {
        if (rename == null || action.busy || failed == DraftTarget.Title || dialog == "recover") return
        if (!hasTitleEdit()) rename = null
        else perform { rename = null }
    }
    fun details(item: Note) = perform {
        detailTarget = item
        dialog = "details"
    }
    fun workFields(item: Note, inlineEditor: Boolean = false): (@Composable (Boolean, () -> Unit) -> Unit)? {
        if (!item.work || item.trashed) return null
        val owner = if (inlineEditor) current else related[item.project]
        return { hint, start ->
            WorkControls(library, status, item, owner, related[item.blocker], inlineEditor, !action.busy, hint, start,
                toggle = { complete(item) },
                edit = { updateWork(item, it) },
                details = { details(item) },
                parent = { item.project?.let(::navigate) },
                recurrence = when {
                    item.series != null -> ({ navigate(item.series) })
                    item.kind == "project" && !item.archived -> ({ perform { dialog = "recurring" } })
                    else -> null
                },
                expand = { navigate(item.id) },
                close = ::closeDrawer,
            )
        }
    }

    val pinned = if (titleDirty) rename else activeTask.takeIf { child.dirty }
    val rows = remember(currentMembers, showCompleted, pinned) {
        visibleProjectTasks(currentMembers, showCompleted, pinned)
    }
    fun quickAdd() {
        val submitted = quickDraft
        if (submitted.isBlank() || action.busy || current?.kind != "project" || current.archived) return
        perform {
            val added = library.create("task", workTitleSource(submitted), project = id)
            if (quickDraft == submitted) draftTask("")
            members = members + added
        }
    }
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
                option("Copy note link") {
                    val clipboard = context.getSystemService(ClipboardManager::class.java)
                    clipboard?.setPrimaryClip(ClipData.newPlainText("Note link", current.uri))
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
    if (tools != null && !tools.locked) MarkdownTools(tools)
    // Keep the text and caret stationary during background saves.
    Box(Modifier.fillMaxWidth().heightIn(min = 4.dp)) { ActionStatus(action) }
    error?.let { Failure(it) { if (current == null) close() else error = null } }
    if (dirty && action.error != null) {
        Row(Modifier.fillMaxWidth().padding(horizontal = 14.dp), verticalAlignment = Alignment.CenterVertically) {
            Label(if (pending == DraftTarget.Document) "Unsaved" else "Unsaved task",
                Modifier.weight(1f))
            TextButton(onClick = { perform {} }) { Text("Retry") }
            TextButton(onClick = { dialog = "recover" }) { Text("Recover") }
        }
    }
    if (current == null || primary == null) {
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
                    if (current.attachment != null && draft.text.isEmpty()) {
                        WorkspaceTitle(current.displayTitle, Modifier.padding(top = 7.dp, bottom = 9.dp))
                    }
                    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                        Label(status.spaceName(current.space) + if (current.inbox) "  ·  Inbox" else "", Modifier.weight(1f))
                        Label(if (dirty) "Unsaved changes" else "Saved on device")
                    }
                    if (current.trashed) {
                        Button(enabled = !action.busy, onClick = { change("trashed" to false) }) { Text("Restore from Trash") }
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
                    if (!current.work) {
                        val summary = current.summary(related[current.blocker])
                        if (summary.isNotBlank()) Label(summary, Modifier.padding(bottom = 6.dp))
                    }
                }
                item(key = "editor/$id") {
                    LiveMarkdown(primary, library, status, current, noteScroll, ::follow, workFields(current),
                        workDetails = if (current.work) ({ details(current) }) else null)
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
                    item(key = "tasks/$id") {
                        HorizontalDivider(Modifier.padding(top = 12.dp))
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            Text("Tasks", Modifier.weight(1f), style = MaterialTheme.typography.titleMedium)
                            if (members.isNotEmpty()) {
                                Label(members.count { it.completed }.toString() + " of " + members.size)
                                TextButton(enabled = !action.busy, onClick = {
                                    perform {
                                        if (active?.completed == true && showCompleted) activeTask = null
                                        showCompleted = !showCompleted
                                    }
                                }) { Text(if (showCompleted) "Hide completed" else "Show completed") }
                            }
                        }
                    }
                    itemsIndexed(rows, key = { _, task -> task.id }) { _, task ->
                        if (rename == task.id) TitleField(taskInput, { taskInput = it }, ::finishTitle, {
                            rename = null
                            if (failed == DraftTarget.Title) {
                                failed = null
                                action.error = null
                            }
                            refresh++
                        }) else {
                            ProjectRow(task, related[task.blocker], action.busy, activeTask == task.id,
                                members.indexOfFirst { it.id == task.id }, members.size, { drawer(task) },
                                { navigate(task.id) }, { beginTitle(task) }, { complete(task) },
                                { perform { library.reorder(task.id, it) } })
                        }
                        if (task.id == activeTask && inline != null) {
                            key(task.id) {
                                LiveMarkdown(inline, library, status, active, noteScroll, ::follow,
                                    workFields(active, true), ::closeDrawer, { details(active) })
                                if (focusChild) LaunchedEffect(inline) {
                                    inline.focus.requestFocus()
                                    focusChild = false
                                }
                            }
                        }
                    }
                    if (!current.archived) item(key = "new-task/$id") {
                        if (adding || members.isNotEmpty() || quickDraft.isNotEmpty()) {
                            QuickTask(quickDraft, ::draftTask, action.busy, ::quickAdd, focusEntry, { focusEntry = false }) {
                                draftTask("")
                                adding = false
                                if (noteScroll.layoutInfo.visibleItemsInfo.any { it.key == "editor/$id" }) primary.focus.requestFocus()
                            }
                        } else TextButton(onClick = {
                            adding = true
                            focusEntry = true
                        }) { Text("Add a task") }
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
                document.replaceBody(it.body)
                baseVersion = it.version
                note = it
                dialog = null
                refresh++
            }
            "details" -> {
                val target = detailTarget ?: current
                WorkDetails(library, status, target, related + (id to current), cancel = { dialog = null }) { fields ->
                    dialog = null
                    if (fields.isNotEmpty()) updateWork(target, fields)
                }
            }
            "recurring" -> SeriesForm(library, null, current.id, "", { dialog = null }) { refresh++; dialog = null }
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
    if (dialog == "recover" && !action.busy && pending != null) {
        val target = pending
        val title = when (target) {
            DraftTarget.Task -> active?.displayTitle
            DraftTarget.Title -> savedTitle
            DraftTarget.Document -> current?.displayTitle
        }
        val body = when (target) {
            DraftTarget.Task -> child.value.text
            DraftTarget.Title -> taskInput.text
            DraftTarget.Document -> draft.text
        }
        AlertDialog(
            onDismissRequest = { dialog = null },
            title = { Text("Unsaved edits") },
            text = { Text("Save your draft of “" + title.orEmpty() +
                "” as a separate memo in Inbox, or discard your edits. Both options reload the stored version.") },
            confirmButton = {
                TextButton(enabled = body.isNotBlank(), onClick = { recover(target, true) }) { Text("Save copy") }
            },
            dismissButton = {
                TextButton(onClick = { dialog = null }) { Text("Keep editing") }
                TextButton(onClick = { recover(target, false) }) {
                    Text("Discard edits", color = MaterialTheme.colorScheme.error)
                }
            },
        )
    }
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
                note.project != null -> Text("Choose Standalone task in the Project menu first, or move the entire project.")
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
