package systems.thoughtfull.commonplace

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.key.*
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp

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
                        if (draft == null || draft == originalBody) {
                            originalBody = loaded.body
                            version = loaded.version
                            draft = loaded.body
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
            if (id == null || body == null || (decision == "skip" && body == originalBody)) {
                if (stop) done() else if (id != null) advance("skip")
                return
            }
            action {
                library.triage(id, version, body, decision)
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
            if (ids != null && id != null) Label("${index + 1} of ${ids.size}")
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
                    LinearProgressIndicator(
                        progress = { (index + 1f) / ids.size }, modifier = Modifier.fillMaxWidth(),
                    )
                    val source = draft.orEmpty()
                    val title = source.substringBefore('\n')
                    val body = source.substringAfter('\n', "")
                    val colors = MaterialTheme.colorScheme
                    fun edit(title: String, body: String) {
                        draft = if (body.isNotEmpty() || '\n' in originalBody) "$title\n$body" else title
                    }
                    val processKey = Modifier.onPreviewKeyEvent { event ->
                        if (!action.busy && event.type == KeyEventType.KeyDown && event.key == Key.Enter &&
                            event.isCtrlPressed && !event.isShiftPressed && !event.isAltPressed && !event.isMetaPressed
                        ) {
                            apply("keep")
                            true
                        } else false
                    }
                    Label("Inbox  ·  " + status.spaceName(current.space))
                    BasicTextField(title, { edit(it.replace('\n', ' '), body) },
                        Modifier.fillMaxWidth().then(processKey).semantics { contentDescription = "Note title" },
                        enabled = !action.busy, maxLines = 3,
                        textStyle = MaterialTheme.typography.headlineSmall.copy(color = colors.onSurface, fontWeight = FontWeight.Bold),
                        cursorBrush = SolidColor(colors.primary))
                    OutlinedTextField(body, { edit(title, it) },
                        Modifier.fillMaxWidth().height(180.dp).then(processKey).semantics { contentDescription = "Note body" },
                        enabled = !action.busy, shape = RoundedCornerShape(8.dp),
                        colors = OutlinedTextFieldDefaults.colors(
                            unfocusedContainerColor = colors.surfaceContainerLowest,
                            focusedContainerColor = colors.surfaceContainerLowest,
                            unfocusedBorderColor = colors.outlineVariant,
                        ),
                        placeholder = { Text("Markdown") },
                    )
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
                val memo = current?.kind == "memo"
                FlowRow(
                    Modifier.fillMaxWidth().padding(top = 4.dp),
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                    itemVerticalAlignment = Alignment.CenterVertically,
                ) {
                    when {
                        complete -> ClassicButton("Done", filled = true, onClick = done)
                        current == null -> TextButton(onClick = { advance("skip") }) { Text("Skip") }
                        else -> {
                            TextButton(enabled = !action.busy, onClick = { apply("skip") }) { Text("Skip") }
                            if (memo) ClassicButton("Make task", enabled = !action.busy) { apply("task") }
                            if (memo || (current.kind == "task" && current.series == null)) {
                                ClassicButton("Make project", enabled = !action.busy) { apply("project") }
                            }
                            TextButton(enabled = !action.busy, onClick = { apply("trash") },
                                colors = ButtonDefaults.textButtonColors(contentColor = MaterialTheme.colorScheme.error)) {
                                Text("Trash")
                            }
                            ClassicButton(if (memo) "Keep memo" else "Process", filled = true, enabled = !action.busy) {
                                apply("keep")
                            }
                        }
                    }
                }
            }
        }
    }
}
