package systems.thoughtfull.commonplace

import android.content.ClipData
import android.content.ClipboardManager
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.LifecycleEventEffect
import androidx.lifecycle.Lifecycle
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay

fun TextFieldValue.withLink(target: Note): TextFieldValue {
    val name = text.substring(selection.min, selection.max).ifBlank { target.displayTitle }
        .replace("\\", "\\\\").replace("[", "\\[").replace("]", "\\]")
    val link = "[$name](${target.uri})"
    return TextFieldValue(text.replaceRange(selection.min, selection.max, link),
        TextRange(selection.min + link.length))
}

@Composable
fun Editor(library: Library, id: String, status: Status, open: (String) -> Unit, done: () -> Unit) {
    var note by remember { mutableStateOf<Note?>(null) }
    var members by remember { mutableStateOf(emptyList<Note>()) }
    var backlinks by remember { mutableStateOf(emptyList<Note>()) }
    var related by remember { mutableStateOf(emptyMap<String, Note>()) }
    var draft by rememberSaveable(stateSaver = TextFieldValue.Saver) { mutableStateOf(TextFieldValue()) }
    var baseVersion by rememberSaveable { mutableStateOf<String?>(null) }
    var menu by remember { mutableStateOf(false) }
    var dialog by rememberSaveable { mutableStateOf<String?>(null) }
    var error by remember { mutableStateOf<String?>(null) }
    var refresh by remember { mutableIntStateOf(0) }
    val action = rememberAction()
    val context = LocalContext.current

    LaunchedEffect(status.generation, refresh) {
        try {
            val latest = library.get(id)
            if (baseVersion == null || (!action.busy && draft.text == note?.body)) {
                if (draft.text != latest.body) draft = TextFieldValue(latest.body)
                baseVersion = latest.version
            }
            note = latest
            error = null
            members = if (latest.kind == "project") library.list(project = id) else emptyList()
            backlinks = library.list(backlinks = id)
            val refs = latest.links + listOfNotNull(latest.project, latest.blocker) + members.mapNotNull { it.blocker }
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
        if (!action.busy && target != id) perform { open(target) }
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
    Heading(current?.kind?.caption() ?: "Note") {
        if (current != null && !current.trashed) Box {
            TextButton(enabled = !action.busy, onClick = { menu = true }) { Text("Actions  ▾") }
            DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
                @Composable fun option(name: String, click: () -> Unit) {
                    DropdownMenuItem(text = { Text(name) }, onClick = { menu = false; click() })
                }
                if (current.kind == "memo") option("Make task") {
                    perform { note = library.convert(id, "task") }
                }
                if (current.kind == "memo" || current.kind == "task") option("Make project") {
                    perform { note = library.convert(id, "project") }
                }
                option(if (current.inbox) "Process" else "Send to Inbox") {
                    perform { library.process(id, !current.inbox); done() }
                }
                option(if (current.planning) "Remove from Plan" else "Add to Plan") {
                    change("planning" to !current.planning)
                }
                HorizontalDivider()
                option("Move to space") { dialog = "move" }
                option(if (current.kind == "project") "Copy project and tasks" else "Make a copy") {
                    perform { open(library.copy(id).id) }
                }
                option(if (current.archived) "Unarchive" else "Archive") { change("archived" to !current.archived) }
                option("Move to Trash") { dialog = "trash" }
            }
        }
        TextButton(onClick = ::close, enabled = !action.busy) { Text("Done") }
    }
    ActionStatus(action)
    error?.let { Failure(it) { if (current == null) close() else error = null } }
    if (dirty && action.error != null && draft.text.isNotBlank()) {
        TextButton(onClick = { action { library.capture(draft.text); done() } }) { Text("Save a copy in Inbox") }
    }
    if (current == null) {
        if (error == null) LinearProgressIndicator(Modifier.fillMaxWidth())
    } else {
        LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(horizontal = 18.dp, vertical = 8.dp)) {
            item {
                Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                    Label(status.spaceName(current.space) + if (current.inbox) "  ·  Inbox" else "", Modifier.weight(1f))
                    Label(if (dirty) "Unsaved changes" else "Saved on device")
                }
                if (current.trashed) {
                    Button(enabled = !action.busy, onClick = { change("trashed" to false) }) { Text("Restore from Trash") }
                } else if (current.work) {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Checkbox(current.completed, enabled = !action.busy, onCheckedChange = { change("completed" to it) })
                        Text(if (current.completed) "Completed" else current.status.caption(),
                            Modifier.weight(1f), style = MaterialTheme.typography.titleMedium)
                        TextButton(enabled = !action.busy, onClick = { dialog = "details" }) { Text("Edit details") }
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
                OutlinedTextField(
                    draft, { draft = it }, Modifier.fillMaxWidth().padding(top = 8.dp),
                    minLines = 4, maxLines = 14, readOnly = current.trashed && !dirty,
                    placeholder = { Text("Title and Markdown") },
                )
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                    TextButton(onClick = {
                        val clipboard = context.getSystemService(ClipboardManager::class.java)
                        clipboard?.setPrimaryClip(ClipData.newPlainText("Note link", current.uri))
                    }) { Text("Copy link") }
                    if (!current.trashed) TextButton(onClick = { dialog = "link" }) { Text("Insert link") }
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
                        { perform { library.update(task.id, "completed" to !task.completed) } },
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
        when (dialog) {
            "details" -> WorkDetails(library, status, current, related, cancel = { dialog = null }) { fields ->
                dialog = null
                if (fields.isNotEmpty()) change(*fields.toTypedArray())
            }
            "add" -> NewNote(library, status.spaceName(current.space), id, { dialog = null }) {
                refresh++
                dialog = null
            }
            "link" -> NotePicker(library, status, "Insert link", id, cancel = { dialog = null }) {
                draft = draft.withLink(it)
                dialog = null
            }
            "move" -> MoveNote(current, status, cancel = { dialog = null }) { target ->
                dialog = null
                perform { note = library.move(id, target) }
            }
            "trash" -> AlertDialog(
                onDismissRequest = { dialog = null },
                title = { Text(if (current.kind == "project") "Trash project and tasks?" else "Trash this note?") },
                text = { Text("You can restore it from All → Trash.") },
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
        Checkbox(task.completed, enabled = enabled, onCheckedChange = { toggle() })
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
                note.project != null -> Text("Clear the project in Edit details first, or move the entire project.")
                options.isEmpty() -> Text("Create or join another space in Spaces & sync first.")
                else -> LazyColumn {
                    if (note.kind == "project") item { Text("All tasks move with the project.") }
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
