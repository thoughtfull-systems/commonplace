package systems.thoughtfull.commonplace

import android.app.DatePickerDialog
import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.input.key.*
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.*
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import java.time.LocalDate
import java.time.format.DateTimeParseException

@Composable
private fun WorkMenu(
    name: String, label: String, body: @Composable ColumnScope.(dismiss: () -> Unit) -> Unit,
) {
    var expanded by remember { mutableStateOf(false) }
    Box {
        FilledTonalButton(
            onClick = { expanded = true },
            modifier = Modifier.heightIn(min = 44.dp).widthIn(max = 225.dp)
                .semantics { contentDescription = "$name · $label" },
            shape = MaterialTheme.shapes.medium,
            contentPadding = PaddingValues(horizontal = 8.dp, vertical = 4.dp),
        ) {
            Text(label + " ▾", maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
        DropdownMenu(expanded, { expanded = false }, modifier = Modifier.widthIn(max = 310.dp)) {
            body { expanded = false }
        }
    }
}

@Composable
private fun WorkDate(
    label: String, own: String?, inherited: String?, change: (String?) -> Unit,
) {
    val context = LocalContext.current
    val date = own ?: inherited
    val display = when {
        own != null -> own.displayDate()
        inherited != null -> "(" + inherited.displayDate() + ")"
        else -> label
    }
    val name = if (label == "Plan") "Scheduled" else label
    val hint = if (own == null && inherited != null) " · Inherited" else ""
    WorkMenu("$name date$hint", display) { dismiss ->
        fun set(day: LocalDate?) {
            dismiss()
            change(day?.toString())
        }
        var text by remember(own) { mutableStateOf(own.orEmpty()) }
        var invalid by remember { mutableStateOf(false) }
        fun submit() {
            try {
                set(text.trim().takeIf { it.isNotEmpty() }?.let(LocalDate::parse))
            } catch (_: DateTimeParseException) { invalid = true }
        }
        OutlinedTextField(text, { text = it; invalid = false }, Modifier.padding(horizontal = 12.dp),
            singleLine = true, label = { Text("$name date") }, placeholder = { Text("YYYY-MM-DD") },
            isError = invalid, supportingText = if (invalid) ({ Text("Enter a valid date as YYYY-MM-DD") }) else null,
            keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done),
            keyboardActions = KeyboardActions(onDone = { submit() }))
        DropdownMenuItem(text = { Text("Choose date…") }, onClick = {
            val day = date?.let(LocalDate::parse) ?: LocalDate.now()
            DatePickerDialog(context, { _, y, m, d -> set(LocalDate.of(y, m + 1, d)) },
                day.year, day.monthValue - 1, day.dayOfMonth).show()
        })
        DropdownMenuItem(text = { Text("Today") }, onClick = { set(LocalDate.now()) })
        DropdownMenuItem(enabled = own != null, text = {
            Text(if (inherited != null) "Inherit " + inherited.displayDate() else "Clear date")
        }, onClick = { set(null) })
    }
}

@Composable
internal fun WorkControls(
    note: Note, project: Note?, inline: Boolean, enabled: Boolean, hint: Boolean, start: () -> Unit,
    toggle: () -> Unit, edit: (String, Any?) -> Unit, details: () -> Unit, move: () -> Unit,
    parent: () -> Unit, recurrence: (() -> Unit)?, expand: () -> Unit, close: () -> Unit,
) {
    Column(Modifier.fillMaxWidth()) {
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
            if (!note.skipped) Checkbox(note.completed, enabled = enabled && !(note.series != null && note.completed),
                modifier = Modifier.semantics { contentDescription = "Toggle completion" },
                onCheckedChange = { toggle() })
            Row(Modifier.weight(1f).horizontalScroll(rememberScrollState()),
                horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
                if (!note.archived) {
                    WorkDate("Plan", note.scheduled, project?.scheduled) { edit("scheduled-on", it) }
                    WorkDate("Due", note.due, project?.due) { edit("due-on", it) }
                }
                val status = when {
                    note.skipped -> "Skipped"
                    note.waiting != null -> "Waiting for " + note.waiting
                    note.blocker != null -> "Waiting for task"
                    else -> note.status.caption()
                }
                WorkMenu("Status", status) { dismiss ->
                    for (name in listOf("active", "someday", "maybe")) {
                        DropdownMenuItem(text = { Text(name.caption()) }, enabled = enabled,
                            onClick = { dismiss(); edit("status", name) })
                    }
                    DropdownMenuItem(text = { Text("Waiting and prerequisites…") },
                        enabled = enabled, onClick = { dismiss(); details() })
                }
                if (!inline && note.kind == "task" && note.series == null) {
                    WorkMenu("Project", project?.displayTitle ?: "No project") { dismiss ->
                        if (project != null) DropdownMenuItem(text = { Text("Open " + project.displayTitle) },
                            onClick = { dismiss(); parent() })
                        DropdownMenuItem(text = { Text("Move to project…") }, enabled = enabled,
                            onClick = { dismiss(); move() })
                        if (note.project != null) DropdownMenuItem(text = { Text("Standalone task") },
                            enabled = enabled, onClick = { dismiss(); edit("project", null) })
                    }
                }
            }
            if (inline) {
                IconButton(enabled = enabled, onClick = close, modifier = Modifier.semantics { contentDescription = "Close task editor" }) {
                    Text("×", style = MaterialTheme.typography.titleLarge)
                }
            }
            Box {
                var menu by remember { mutableStateOf(false) }
                IconButton(enabled = enabled, onClick = { menu = true },
                    modifier = Modifier.semantics { contentDescription = "Task and project actions" }) {
                    Text("⋮", style = MaterialTheme.typography.titleLarge)
                }
                DropdownMenu(menu, { menu = false }) {
                    DropdownMenuItem(text = { Text("Details") }, onClick = { menu = false; details() })
                    recurrence?.let { run ->
                        DropdownMenuItem(text = { Text(if (note.series != null) "Recurring task" else "New recurring task…") },
                            onClick = { menu = false; run() })
                    }
                    if (inline && note.series == null) {
                        DropdownMenuItem(text = { Text("Move to project…") }, onClick = { menu = false; move() })
                        DropdownMenuItem(text = { Text("Standalone task") }, onClick = { menu = false; edit("project", null) })
                    }
                    if (inline) DropdownMenuItem(text = { Text("Open task") }, onClick = { menu = false; expand() })
                }
            }
        }
        if (hint) TextButton(onClick = start, enabled = enabled) {
            Text(if (note.kind == "project") "Add project notes…" else "Add task notes…")
        }
    }
}

@Composable
internal fun QuickTask(
    text: String, changed: (String) -> Unit, busy: Boolean, add: () -> Unit,
    requestFocus: Boolean, focused: () -> Unit, hide: () -> Unit,
) {
    val focus = remember { FocusRequester() }
    LaunchedEffect(requestFocus) {
        if (requestFocus) {
            focus.requestFocus()
            focused()
        }
    }
    OutlinedTextField(text, changed, singleLine = true, placeholder = { Text("New task") },
        modifier = Modifier.fillMaxWidth().focusRequester(focus).onPreviewKeyEvent {
            if (it.type != KeyEventType.KeyDown) return@onPreviewKeyEvent false
            when (it.key) {
                Key.Escape -> hide()
                Key.Enter, Key.NumPadEnter -> if (!busy) add()
                else -> return@onPreviewKeyEvent false
            }
            true
        }, keyboardOptions = KeyboardOptions(imeAction = ImeAction.Next),
        keyboardActions = KeyboardActions(onNext = { if (!busy) add() }),
        trailingIcon = { TextButton(enabled = text.isNotBlank() && !busy, onClick = add) { Text("Add") } })
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
internal fun ProjectRow(
    task: Note, blocking: Note?, busy: Boolean, selected: Boolean, index: Int, count: Int,
    toggle: () -> Unit, open: () -> Unit, rename: () -> Unit, complete: () -> Unit, reorder: (String) -> Unit,
) {
    var menu by remember { mutableStateOf(false) }
    Row(Modifier.fillMaxWidth().padding(vertical = 4.dp), verticalAlignment = Alignment.CenterVertically) {
        Checkbox(task.completed, enabled = !busy && !task.skipped && !(task.series != null && task.completed),
            modifier = Modifier.semantics { contentDescription = "Toggle " + task.displayTitle },
            onCheckedChange = { complete() })
        Column(Modifier.weight(1f).heightIn(min = 48.dp)
            .combinedClickable(onClick = toggle, onDoubleClick = rename, onLongClick = { menu = true })
            .padding(vertical = 6.dp), verticalArrangement = Arrangement.Center) {
            Text(task.displayTitle, maxLines = 2, overflow = TextOverflow.Ellipsis,
                style = MaterialTheme.typography.titleSmall)
            task.summary(blocking).takeIf { it.isNotEmpty() }?.let { Label(it) }
        }
        Box {
            IconButton(onClick = { menu = true }, modifier = Modifier.semantics { contentDescription = "Task actions" }) {
                Text("⋮", style = MaterialTheme.typography.titleLarge)
            }
            DropdownMenu(menu, { menu = false }) {
                fun run(action: () -> Unit) { menu = false; action() }
                DropdownMenuItem(text = { Text(if (selected) "Close editor" else "Edit here") }, onClick = { run(toggle) })
                DropdownMenuItem(text = { Text("Rename") }, onClick = { run(rename) })
                DropdownMenuItem(text = { Text("Open task") }, onClick = { run(open) })
                if (count > 1) {
                    DropdownMenuItem(text = { Text("Move up") }, enabled = index > 0 && !busy, onClick = { run { reorder("up") } })
                    DropdownMenuItem(text = { Text("Move down") }, enabled = index + 1 < count && !busy, onClick = { run { reorder("down") } })
                }
            }
        }
    }
}

@Composable
internal fun TitleField(text: TextFieldValue, changed: (TextFieldValue) -> Unit, commit: () -> Unit, cancel: () -> Unit) {
    val focus = remember { FocusRequester() }
    var entered by remember { mutableStateOf(false) }
    LaunchedEffect(Unit) { focus.requestFocus() }
    OutlinedTextField(text, changed, singleLine = true, label = { Text("Title") },
        modifier = Modifier.fillMaxWidth().focusRequester(focus).onFocusChanged {
            if (it.isFocused) entered = true else if (entered) { entered = false; commit() }
        }.onPreviewKeyEvent {
            if (it.key == Key.Escape && it.type == KeyEventType.KeyDown) {
                entered = false
                cancel()
                true
            } else false
        },
        keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done),
        keyboardActions = KeyboardActions(onDone = { commit() }),
        trailingIcon = { TextButton(onClick = { entered = false; cancel() }) { Text("Cancel") } })
}

internal fun visibleProjectTasks(notes: List<Note>, showCompleted: Boolean): List<Note> =
    if (showCompleted) notes else notes.filterNot { it.completed }
