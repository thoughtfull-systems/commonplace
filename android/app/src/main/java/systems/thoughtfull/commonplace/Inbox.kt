package systems.thoughtfull.commonplace

import android.app.DatePickerDialog
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.key.*
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import java.time.LocalDate

@Composable
private fun InboxDate(label: String, date: String?, enabled: Boolean, set: (String?) -> Unit) {
    val context = LocalContext.current
    Row(verticalAlignment = Alignment.CenterVertically) {
        Label(label)
        TextButton(enabled = enabled, onClick = {
            val initial = date?.let(LocalDate::parse) ?: LocalDate.now()
            DatePickerDialog(context, { _, year, month, day ->
                set(LocalDate.of(year, month + 1, day).toString())
            }, initial.year, initial.monthValue - 1, initial.dayOfMonth).show()
        }) { Text(date?.displayDate() ?: "None") }
        if (date != null) TextButton(enabled = enabled, onClick = { set(null) }) { Text("Clear") }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun ColumnScope.InboxReview(library: Library, status: Status, done: () -> Unit) {
    var queue by rememberSaveable { mutableStateOf<ArrayList<String>?>(null) }
    var index by rememberSaveable { mutableIntStateOf(0) }
    var processed by rememberSaveable { mutableIntStateOf(0) }
    var skipped by rememberSaveable { mutableIntStateOf(0) }
    var retry by remember { mutableIntStateOf(0) }
    val action = rememberAction()
    LaunchedEffect(retry) {
        if (queue == null) {
            try {
                queue = ArrayList(library.list("inbox").sortedWith(compareBy(Note::created, Note::id)).map(Note::id))
            } catch (e: IllegalStateException) {
                action.error = e.message
            }
        }
    }
    val ids = queue
    val id = ids?.getOrNull(index)
    key(id) {
        var note by remember { mutableStateOf<Note?>(null) }
        var draft by rememberSaveable { mutableStateOf<String?>(null) }
        var originalBody by rememberSaveable { mutableStateOf("") }
        var version by rememberSaveable { mutableStateOf("") }
        var workLoaded by rememberSaveable { mutableStateOf(false) }
        var kind by rememberSaveable { mutableStateOf("memo") }
        var listStatus by rememberSaveable { mutableStateOf("active") }
        var completed by rememberSaveable { mutableStateOf(false) }
        var parent by rememberSaveable { mutableStateOf<String?>(null) }
        var parentTitle by rememberSaveable { mutableStateOf<String?>(null) }
        var scheduled by rememberSaveable { mutableStateOf<String?>(null) }
        var due by rememberSaveable { mutableStateOf<String?>(null) }
        var waitingMode by rememberSaveable { mutableStateOf("None") }
        var reason by rememberSaveable { mutableStateOf("") }
        var blocker by rememberSaveable { mutableStateOf<String?>(null) }
        var blockerTitle by rememberSaveable { mutableStateOf<String?>(null) }
        var picker by rememberSaveable { mutableStateOf<String?>(null) }
        LaunchedEffect(id, retry) {
            if (id != null) {
                try {
                    val loaded = library.get(id)
                    if ((!loaded.inbox || loaded.trashed) &&
                        (draft == null || draft == originalBody || draft == loaded.body)
                    ) {
                        index++
                    } else {
                        note = loaded
                        if (draft == null || (!workLoaded && draft == originalBody)) {
                            originalBody = loaded.body
                            version = loaded.version
                            draft = loaded.body
                        }
                        if (!workLoaded) {
                            kind = loaded.kind
                            listStatus = loaded.status
                            completed = loaded.completed
                            parent = loaded.project
                            scheduled = loaded.scheduled
                            due = loaded.due
                            reason = loaded.waiting.orEmpty()
                            blocker = loaded.blocker
                            waitingMode = when {
                                blocker != null -> "A task"
                                loaded.waiting != null -> "Something"
                                else -> "None"
                            }
                            val related = library.resolve(listOfNotNull(parent, blocker))
                            parentTitle = related[parent]?.displayTitle
                            blockerTitle = related[blocker]?.displayTitle
                            workLoaded = true
                        }
                    }
                } catch (e: IllegalStateException) {
                    action.error = e.message
                }
            }
        }
        fun advance(decision: String) {
            if (decision == "skip") skipped++ else processed++
            action.error = null
            index++
        }
        fun apply(decision: String, stop: Boolean = false) {
            val body = draft
            val current = note
            if (id == null || body == null) {
                if (stop) done() else if (id != null) advance("skip")
                return
            }
            if (current == null) {
                if (workLoaded) {
                    action.error = "Retry loading this item before saving its details"
                    return
                }
                action {
                    library.triage(id, version, body, "skip")
                    if (stop) done() else advance("skip")
                }
                return
            }
            val work = kind == "task" || kind == "project"
            val fields = mutableListOf<Pair<String, Any?>>()
            if (decision != "trash" && kind != current.kind) fields += "kind" to kind
            if (decision != "trash" && work) {
                if (listStatus != current.status) fields += "status" to listStatus
                if (completed != current.completed) fields += "completed" to completed
                if (scheduled != current.scheduled) fields += "scheduled-on" to scheduled
                if (due != current.due) fields += "due-on" to due
                val project = parent.takeIf { kind == "task" }
                if (project != current.project) fields += "project" to project
                val waiting = reason.trim().takeIf { waitingMode == "Something" }
                val prerequisite = blocker.takeIf { waitingMode == "A task" }
                if (waiting != null && waiting.isBlank()) {
                    action.error = "Enter what you’re waiting for"
                    return
                }
                if (waitingMode == "A task" && prerequisite == null) {
                    action.error = "Choose a prerequisite task"
                    return
                }
                if (waiting != current.waiting || prerequisite != current.blocker) {
                    fields += "waiting-for" to waiting
                    fields += "blocked-by" to prerequisite
                }
            }
            if (decision == "archive") fields += "archived" to true
            if (decision == "skip" && body == originalBody && fields.isEmpty()) {
                if (stop) done() else advance("skip")
                return
            }
            action {
                library.triage(id, version, body, if (decision in listOf("skip", "trash")) decision else "keep", *fields.toTypedArray())
                if (stop) done() else advance(decision)
            }
        }
        val current = note
        val failed = action.error != null
        val complete = ids != null && id == null
        BackHandler { if (!action.busy) apply("skip", stop = true) }
        ClassicChrome {
            TextButton(enabled = !action.busy, onClick = { apply("skip", stop = true) }) { Text("‹  Exit") }
            Text("Inbox review", Modifier.weight(1f), style = MaterialTheme.typography.titleMedium,
                fontWeight = FontWeight.SemiBold)
            if (current != null) Label(status.spaceName(current.space))
        }
        Column(
            Modifier.fillMaxWidth().weight(1f).verticalScroll(rememberScrollState()).padding(horizontal = 16.dp, vertical = 18.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            when {
                !failed && (ids == null || (id != null && current == null)) ->
                    LinearProgressIndicator(Modifier.fillMaxWidth())
                complete -> {
                    Text(if (ids.orEmpty().isEmpty()) "Inbox is empty" else "Inbox pass complete",
                        style = MaterialTheme.typography.headlineSmall)
                    if (ids.orEmpty().isNotEmpty()) Label("$processed processed  ·  $skipped skipped")
                }
                current != null && ids != null -> {
                    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                        Text("Sort the inbox", Modifier.weight(1f), style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold)
                        Label(if (ids.size - index == 1) "Last one" else "${ids.size - index - 1} more")
                    }
                    val colors = MaterialTheme.colorScheme
                    val processKey = Modifier.onPreviewKeyEvent { event ->
                        if (!action.busy && event.type == KeyEventType.KeyDown && event.key == Key.Enter &&
                            event.isCtrlPressed && !event.isShiftPressed && !event.isAltPressed && !event.isMetaPressed
                        ) {
                            apply("keep")
                            true
                        } else false
                    }
                    FilePanel(library, current)
                    OutlinedTextField(draft.orEmpty(), { draft = it },
                        Modifier.fillMaxWidth().height(260.dp).then(processKey).semantics { contentDescription = "Inbox note" },
                        enabled = !action.busy, shape = RoundedCornerShape(2.dp),
                        colors = OutlinedTextFieldDefaults.colors(
                            unfocusedContainerColor = colors.surfaceContainerLowest,
                            focusedContainerColor = colors.surfaceContainerLowest,
                            unfocusedBorderColor = colors.outlineVariant,
                        ),
                        placeholder = { Text("Title and Markdown") },
                    )
                    if (current.kind == "memo" || current.work) {
                        val kinds = if (current.series == null) listOf("Memo", "Task", "Project")
                            else listOf(current.kind.caption())
                        FlowRow(horizontalArrangement = Arrangement.spacedBy(12.dp), itemVerticalAlignment = Alignment.CenterVertically) {
                            Row(verticalAlignment = Alignment.CenterVertically) {
                                Label("Type")
                                if (kinds.size > 1) Choice(kind.caption(), kinds) { kind = it.lowercase() }
                                else Text(kind.caption(), Modifier.padding(horizontal = 8.dp))
                            }
                            if (kind != "memo") {
                                Row(verticalAlignment = Alignment.CenterVertically) {
                                    Label("Status")
                                    Choice(listStatus.caption(), listOf("Active", "Someday", "Maybe")) { listStatus = it.lowercase() }
                                }
                                Row(verticalAlignment = Alignment.CenterVertically) {
                                    Checkbox(completed, { completed = it }, enabled = !action.busy)
                                    Text("Completed")
                                }
                            }
                        }
                    }
                    if (kind == "task" || kind == "project") {
                        FlowRow(horizontalArrangement = Arrangement.spacedBy(12.dp), itemVerticalAlignment = Alignment.CenterVertically) {
                            InboxDate("Due", due, !action.busy) { due = it }
                            InboxDate("Scheduled", scheduled, !action.busy) { scheduled = it }
                        }
                        if (kind == "task" && current.series == null) {
                            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                                Column(Modifier.weight(1f)) {
                                    Label("In")
                                    Text(if (parent == null) "Top level" else parentTitle ?: parent.orEmpty())
                                }
                                TextButton(enabled = !action.busy, onClick = { picker = "project" }) { Text("Search…") }
                                if (parent != null) TextButton(enabled = !action.busy, onClick = { parent = null; parentTitle = null }) { Text("Clear") }
                            }
                        }
                        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                            Text("Waiting", Modifier.weight(1f))
                            Choice(waitingMode, listOf("None", "Something", "A task")) { waitingMode = it }
                        }
                        when (waitingMode) {
                            "Something" -> OutlinedTextField(reason, { reason = it }, Modifier.fillMaxWidth(),
                                singleLine = true, label = { Text("Who or what") }, enabled = !action.busy)
                            "A task" -> Row(verticalAlignment = Alignment.CenterVertically) {
                                Text(blockerTitle ?: "Choose a prerequisite", Modifier.weight(1f))
                                TextButton(enabled = !action.busy, onClick = { picker = "task" }) { Text("Search…") }
                            }
                        }
                    }
                }
            }
            if (action.busy) LinearProgressIndicator(Modifier.fillMaxWidth())
            action.error?.let { message ->
                Text(message, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall)
            }
            if (failed && id != null && draft != null && draft != originalBody) {
                TextButton(enabled = !action.busy, onClick = {
                    action { library.capture(draft.orEmpty()); advance("skip") }
                }) { Text("Save draft as a new capture") }
            } else if (failed) {
                TextButton(onClick = { action.error = null; retry++ }) { Text("Retry") }
            }
        }
        if (complete || current != null || (failed && id != null && draft == null)) {
            Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp)) {
                HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)
                FlowRow(
                    Modifier.fillMaxWidth().padding(top = 4.dp),
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                    itemVerticalAlignment = Alignment.CenterVertically,
                ) {
                    when {
                        complete -> ClassicButton("Close review", filled = true, onClick = done)
                        current == null -> TextButton(onClick = { advance("skip") }) { Text("Skip") }
                        else -> {
                            ClassicButton("Process", filled = true, enabled = !action.busy) { apply("keep") }
                            ClassicButton("Archive", enabled = !action.busy) { apply("archive") }
                            TextButton(enabled = !action.busy, onClick = { apply("trash") },
                                colors = ButtonDefaults.textButtonColors(contentColor = MaterialTheme.colorScheme.error)) {
                                Text("Trash")
                            }
                            TextButton(enabled = !action.busy, onClick = { apply("skip") }) { Text("Skip") }
                        }
                    }
                }
            }
        }
        picker?.let { kind ->
            if (current != null) {
                NotePicker(library, status, if (kind == "project") "Search projects" else "Search tasks",
                    current.id, kind, if (kind == "project" && current.project != null) current.space else null,
                    cancel = { picker = null }) {
                    if (kind == "project") {
                        parent = it.id
                        parentTitle = it.displayTitle
                    } else {
                        blocker = it.id
                        blockerTitle = it.displayTitle
                    }
                    picker = null
                }
            }
        }
    }
}
