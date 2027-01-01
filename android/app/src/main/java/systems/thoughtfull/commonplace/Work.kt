package systems.thoughtfull.commonplace

import android.app.DatePickerDialog
import androidx.compose.foundation.clickable
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import java.time.LocalDate
import java.time.format.DateTimeFormatter
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay

fun String.caption() = replace('-', ' ').replace('_', ' ').replaceFirstChar { it.uppercase() }

private val shortDate = DateTimeFormatter.ofPattern("MMM d, yyyy")
fun String.displayDate() = LocalDate.parse(this).format(shortDate)

fun Note.summary(blocking: Note? = null): String = listOfNotNull(
    entryOn?.displayDate(),
    recurrenceOn?.let { "Cycle " + it.displayDate() },
    if (skipped) "Skipped" else null,
    comment,
    if (inbox) "Inbox" else null,
    if (planning) "Plan" else null,
    if (archived) "Archived" else null,
    if (completed && !skipped) completedOn?.let { "Completed " + it.displayDate() } ?: "Completed" else null,
    if (status != "active") status.caption() else null,
    waiting?.let { "Waiting for $it" },
    blocker?.let {
        if (blocking?.completed == true) "Prerequisite complete"
        else "Waiting for " + (blocking?.displayTitle ?: "a task")
    },
    scheduled?.let { "Scheduled " + it.displayDate() },
    due?.let { "Due " + it.displayDate() },
).joinToString("  ·  ")

@Composable
fun Choice(label: String, options: List<String>, compact: Boolean = false, select: (String) -> Unit) {
    var expanded by remember { mutableStateOf(false) }
    Box {
        if (compact) {
            IconButton(onClick = { expanded = true }, modifier = Modifier.semantics { contentDescription = label }) {
                Text("⋯", style = MaterialTheme.typography.titleLarge)
            }
        } else {
            TextButton(onClick = { expanded = true }) {
                Text(label, Modifier.weight(1f, fill = false), maxLines = 1, overflow = TextOverflow.Ellipsis)
                Text("  ▾")
            }
        }
        DropdownMenu(expanded = expanded, onDismissRequest = { expanded = false }) {
            options.forEach { option ->
                DropdownMenuItem(text = { Text(option) }, onClick = { expanded = false; select(option) })
            }
        }
    }
}

@Composable
fun NewNote(
    library: Library, spaceName: String, parent: String? = null,
    cancel: () -> Unit, kinds: List<String> = if (parent == null) listOf("Memo", "Task", "Project", "Recurring task", "Journal")
        else listOf("Task", "Recurring task"), created: (Note) -> Unit,
) {
    var kind by rememberSaveable { mutableStateOf(kinds.first()) }
    var text by rememberSaveable { mutableStateOf("") }
    if (kind == "Recurring task") {
        SeriesForm(library, null, parent, text, cancel, created)
        return
    }
    if (kind == "Journal") {
        JournalForm(library, null, text, cancel, created)
        return
    }
    val action = rememberAction()
    AlertDialog(
        onDismissRequest = { if (!action.busy) cancel() },
        title = { Text(if (parent == null) "New note" else "Add task") },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState())) {
                if (kinds.size > 1) Choice(kind, kinds) { kind = it }
                OutlinedTextField(text, { text = it }, Modifier.fillMaxWidth(), minLines = 3, maxLines = 8,
                    placeholder = { Text(if (kind == "Task") "What needs doing?" else "Title and Markdown") })
                Spacer(Modifier.height(8.dp))
                Label("$spaceName  ·  Outside Inbox")
                ActionStatus(action)
            }
        },
        confirmButton = {
            Button(enabled = !action.busy && text.isNotBlank(), onClick = {
                action { created(library.create(kind.lowercase(), text, parent)) }
            }) { Text("Create") }
        },
        dismissButton = { TextButton(enabled = !action.busy, onClick = cancel) { Text("Cancel") } },
    )
}

@Composable
fun NotePicker(
    library: Library, status: Status, title: String, exclude: String,
    kind: String? = null, space: String? = null, createLink: Boolean = false, linkSpace: String? = null, initialQuery: String = "", cancel: () -> Unit, choose: (Note) -> Unit,
) {
    val search = remember { FocusRequester() }
    var query by rememberSaveable { mutableStateOf(initialQuery) }
    val create = rememberAction()
    var matches by remember(query, status.generation) { mutableStateOf<List<Note>?>(null) }
    var error by remember(query, status.generation) { mutableStateOf<String?>(null) }
    var submit by remember(query) { mutableStateOf(false) }
    fun createTarget() {
        val title = query.trim()
        if (createLink && title.isNotEmpty() && !create.busy) {
            create { choose(library.create("memo", "# $title", space = linkSpace)) }
        }
    }
    // Wait for this exact query before handling Enter. Prefer linking an
    // existing note, even if the keyboard was faster than the search.
    LaunchedEffect(submit, matches, error) {
        if (!submit || create.busy) return@LaunchedEffect
        if (error != null) {
            submit = false
            return@LaunchedEffect
        }
        val hits = matches ?: return@LaunchedEffect
        submit = false
        hits.firstOrNull()?.let(choose) ?: createTarget()
    }
    LaunchedEffect(query, status.generation) {
        try {
            if (query.isNotBlank()) delay(140)
            matches = library.list(kind = kind, space = space, text = query, linkPicker = createLink)
                .filter { it.id != exclude && (kind == null || (!it.archived && !it.completed)) }
                .let { notes -> if (createLink) notes.take(20) else notes }
            error = null
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            error = e.message
        }
    }
    AlertDialog(
        onDismissRequest = { if (!create.busy) cancel() },
        title = { Text(title) },
        text = {
            Column {
                if (createLink) LaunchedEffect(Unit) { search.requestFocus() }
                OutlinedTextField(query, { query = it }, Modifier.fillMaxWidth().focusRequester(search),
                    singleLine = true, placeholder = { Text("Search by title or text") },
                    keyboardOptions = if (createLink) KeyboardOptions(imeAction = ImeAction.Go) else KeyboardOptions.Default,
                    keyboardActions = KeyboardActions(onGo = { submit = true }))
                Spacer(Modifier.height(10.dp))
                create.error?.let { Text(it, color = MaterialTheme.colorScheme.error) }
                val rows = matches
                when {
                    error != null -> Text(error.orEmpty(), color = MaterialTheme.colorScheme.error)
                    rows == null -> LinearProgressIndicator()
                    rows.isEmpty() -> Text("No matching notes")
                    else -> LazyColumn(Modifier.heightIn(max = 320.dp)) {
                        items(rows, key = { it.id }) { note ->
                            Column(Modifier.fillMaxWidth().clickable(enabled = !create.busy) { choose(note) }.padding(vertical = 10.dp)) {
                                Text(note.displayTitle, maxLines = 2, overflow = TextOverflow.Ellipsis)
                                val recurring = createLink && (note.series != null || note.kind == "series")
                                Label(note.kind.caption() + "  ·  " + status.spaceName(note.space) +
                                    (if (recurring) "  ·  Recurring" else "") +
                                    (if (note.archived) "  ·  Archived" else ""))
                            }
                            HorizontalDivider()
                        }
                    }
                }
            }
        },
        confirmButton = {
            if (createLink && query.isNotBlank()) TextButton(enabled = !create.busy, onClick = ::createTarget) {
                Text("Create “${query.trim()}”", maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
        },
        dismissButton = { TextButton(enabled = !create.busy, onClick = cancel) { Text("Cancel") } },
    )
}

@Composable
fun DateRow(label: String, date: String?, required: Boolean = false, set: (String?) -> Unit) {
    val context = LocalContext.current
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        Text(label, Modifier.weight(1f))
        TextButton(onClick = {
            val initial = date?.let { LocalDate.parse(it) } ?: LocalDate.now()
            DatePickerDialog(context, { _, y, m, d -> set(LocalDate.of(y, m + 1, d).toString()) },
                initial.year, initial.monthValue - 1, initial.dayOfMonth).show()
        }) { Text(date?.displayDate() ?: "Set date") }
        if (date != null && !required) TextButton(onClick = { set(null) }) { Text("Clear") }
    }
}

@Composable
fun WorkDetails(
    library: Library, status: Status, note: Note, related: Map<String, Note>,
    cancel: () -> Unit, apply: (List<Pair<String, Any?>>) -> Unit,
) {
    var list by rememberSaveable { mutableStateOf(note.status) }
    var scheduled by rememberSaveable { mutableStateOf(note.scheduled) }
    var due by rememberSaveable { mutableStateOf(note.due) }
    var project by rememberSaveable { mutableStateOf(note.project) }
    var projectTitle by rememberSaveable { mutableStateOf(related[note.project]?.displayTitle) }
    var blocker by rememberSaveable { mutableStateOf(note.blocker) }
    var blockerTitle by rememberSaveable { mutableStateOf(related[note.blocker]?.displayTitle) }
    var waiting by rememberSaveable { mutableStateOf(note.waiting.orEmpty()) }
    var mode by rememberSaveable {
        mutableStateOf(when {
            note.waiting != null -> "Something"
            note.blocker != null -> "A task"
            else -> "None"
        })
    }
    var picker by rememberSaveable { mutableStateOf<String?>(null) }
    var suggestions by remember { mutableStateOf(emptyList<String>()) }
    LaunchedEffect(mode) {
        if (mode == "Something") {
            suggestions = try {
                library.list().mapNotNull { it.waiting }.distinct()
            } catch (_: IllegalStateException) { emptyList() }
        }
    }
    AlertDialog(
        onDismissRequest = cancel,
        title = { Text(note.kind.caption() + " details") },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState())) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text("List", Modifier.weight(1f))
                    Choice(list.caption(), listOf("Active", "Someday", "Maybe")) { list = it.lowercase() }
                }
                DateRow("Scheduled", scheduled) { scheduled = it }
                DateRow("Due", due) { due = it }
                HorizontalDivider()
                if (note.kind == "task" && note.series == null) {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Text("Project", Modifier.weight(1f))
                        TextButton(onClick = { picker = "project" }) { Text(if (project == null) "Choose" else "Change") }
                        if (project != null) TextButton(onClick = { project = null }) { Text("Clear") }
                    }
                    if (project != null) Text(projectTitle ?: project.orEmpty(), Modifier.padding(bottom = 10.dp))
                    HorizontalDivider()
                }
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text("Waiting for", Modifier.weight(1f))
                    Choice(mode, listOf("None", "Something", "A task")) { mode = it }
                }
                when (mode) {
                    "Something" -> {
                        OutlinedTextField(waiting, { waiting = it }, Modifier.fillMaxWidth(), singleLine = true,
                            placeholder = { Text("A delivery, a reply…") })
                        suggestions.filter { it != waiting && it.contains(waiting, ignoreCase = true) }.take(3)
                            .forEach { TextButton(onClick = { waiting = it }) { Text(it) } }
                    }
                    "A task" -> {
                        if (blocker != null) Text(blockerTitle ?: blocker.orEmpty())
                        TextButton(onClick = { picker = "task" }) {
                            Text(if (blocker == null) "Choose prerequisite" else "Change prerequisite")
                        }
                    }
                }
            }
        },
        confirmButton = {
            Button(enabled = (mode != "Something" || waiting.isNotBlank()) && (mode != "A task" || blocker != null),
                onClick = {
                    val changes = buildList<Pair<String, Any?>> {
                        if (list != note.status) add("status" to list)
                        if (scheduled != note.scheduled) add("scheduled-on" to scheduled)
                        if (due != note.due) add("due-on" to due)
                        if (project != note.project) add("project" to project)
                        val reason = waiting.trim().takeIf { mode == "Something" }
                        val prerequisite = blocker.takeIf { mode == "A task" }
                        if (reason != note.waiting || prerequisite != note.blocker) {
                            add("waiting-for" to reason)
                            add("blocked-by" to prerequisite)
                        }
                    }
                    apply(changes)
                }) { Text("Save") }
        },
        dismissButton = { TextButton(onClick = cancel) { Text("Cancel") } },
    )
    picker?.let { kind ->
        NotePicker(library, status, if (kind == "project") "Choose project" else "Choose prerequisite",
            note.id, kind, if (kind == "project") note.space else null, cancel = { picker = null }) {
            if (kind == "project") {
                project = it.id
                projectTitle = it.displayTitle
            } else {
                blocker = it.id
                blockerTitle = it.displayTitle
            }
            picker = null
        }
    }
}
