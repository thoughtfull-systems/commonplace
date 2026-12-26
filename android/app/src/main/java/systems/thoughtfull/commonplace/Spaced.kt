package systems.thoughtfull.commonplace

import android.os.SystemClock
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay
import org.json.JSONObject

@Composable
fun ColumnScope.SpacedReview(library: Library, status: Status, initialSpace: String?, done: () -> Unit) {
    var filters by remember { mutableStateOf(emptyList<JSONObject>()) }
    var saved by rememberSaveable { mutableStateOf<String?>(null) }
    var query by rememberSaveable { mutableStateOf("") }
    var kind by rememberSaveable { mutableStateOf("Any kind") }
    var space by rememberSaveable { mutableStateOf(initialSpace) }
    var project by rememberSaveable { mutableStateOf<String?>(null) }
    var link by rememberSaveable { mutableStateOf<String?>(null) }
    var refs by remember { mutableStateOf(emptyMap<String, Note>()) }
    var picker by rememberSaveable { mutableStateOf<String?>(null) }
    var includeDated by rememberSaveable { mutableStateOf(false) }
    var name by rememberSaveable { mutableStateOf("") }
    var refresh by remember { mutableIntStateOf(0) }
    var queue by rememberSaveable { mutableStateOf<List<String>?>(null) }
    var lastResult by rememberSaveable { mutableStateOf<String?>(null) }
    val action = rememberAction()

    fun criteria() = JSONObject().apply {
        if (query.isNotBlank()) put("query", query.trim())
        if (kind != "Any kind") put("kind", kind.lowercase())
        space?.let { put("space", it) }
        project?.let { put("project", it) }
        link?.let { put("linked-from", it) }
        put("include-dated", includeDated)
    }
    fun load(filter: JSONObject) {
        query = filter.text("query").orEmpty()
        kind = filter.text("kind")?.caption() ?: "Any kind"
        space = filter.text("space")
        project = filter.text("project")
        link = filter.text("linked-from")
        includeDated = filter.optBoolean("include-dated")
    }
    LaunchedEffect(refresh) {
        try { filters = library.call("filters").rows("filters") }
        catch (e: IllegalStateException) { action.error = e.message }
    }
    LaunchedEffect(project, link, status.generation) { refs = library.resolve(listOfNotNull(project, link)) }
    val session = queue
    if (session != null) {
        ReviewSession(library, session) { result -> queue = null; lastResult = result }
        return
    }
    Heading("Spaced review") { TextButton(onClick = done) { Text("Done") } }
    ActionStatus(action)
    Column(Modifier.weight(1f).verticalScroll(rememberScrollState()).padding(horizontal = 18.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp)) {
        lastResult?.let { Text(it, color = MaterialTheme.colorScheme.primary) }
        Text("Review due notes and new arrivals, oldest first.", style = MaterialTheme.typography.bodyMedium)
        if (filters.isNotEmpty()) {
            Label("Saved on this device")
            filters.forEach { row ->
                val key = row.getString("name")
                Row(verticalAlignment = Alignment.CenterVertically) {
                    FilterChip(selected = saved == key, modifier = Modifier.weight(1f), onClick = {
                        saved = key
                        load(row.getJSONObject("filter"))
                    }, label = { Text(key, maxLines = 1, overflow = TextOverflow.Ellipsis) })
                    TextButton(onClick = { action {
                        library.call("delete_filter", "name" to key)
                        if (saved == key) saved = null
                        refresh++
                    } }) { Text("Remove") }
                }
            }
            HorizontalDivider()
        }
        OutlinedTextField(query, { query = it; saved = null }, Modifier.fillMaxWidth(), singleLine = true,
            label = { Text("Search text") })
        Row(verticalAlignment = Alignment.CenterVertically) {
            Choice(kind, listOf("Any kind", "Memo", "Article", "File", "Highlight", "Task", "Project", "Series", "Journal", "Entry")) {
                kind = it
                saved = null
            }
            Spacer(Modifier.weight(1f))
            val names = status.spaces.associate { it.name + " · " + it.id.take(6) to it.id }
            Choice(space?.let(status::spaceName) ?: "All spaces", listOf("All spaces") + names.keys) {
                space = names[it]
                saved = null
            }
        }
        for (target in listOf("Project", "Linked from")) {
            val id = if (target == "Project") project else link
            Row(verticalAlignment = Alignment.CenterVertically) {
                TextButton(onClick = { picker = target }, modifier = Modifier.weight(1f)) {
                    Text("$target  ·  " + (refs[id]?.displayTitle ?: id ?: "Choose"),
                        maxLines = 2, overflow = TextOverflow.Ellipsis)
                }
                if (id != null) TextButton(onClick = {
                    if (target == "Project") project = null else link = null
                    saved = null
                }) { Text("Clear") }
            }
        }
        Row(verticalAlignment = Alignment.CenterVertically) {
            Checkbox(includeDated, onCheckedChange = { includeDated = it; saved = null })
            Text("Include dated and recurring tasks")
        }
        Row(verticalAlignment = Alignment.CenterVertically) {
            OutlinedTextField(name, { name = it }, Modifier.weight(1f), singleLine = true,
                label = { Text("Filter name") })
            TextButton(enabled = name.isNotBlank() && !action.busy, onClick = { action {
                val key = name.trim()
                library.call("save_filter", "name" to key, "filter" to criteria())
                name = ""
                saved = key
                refresh++
            } }) { Text("Save filter") }
        }
    }
    Button(enabled = !action.busy, modifier = Modifier.fillMaxWidth().padding(16.dp), onClick = {
        action {
            val notes = if (saved == null) library.queue(criteria()) else library.queue(saved = saved)
            if (notes.isEmpty()) lastResult = "Nothing due for this filter."
            else queue = notes.map { it.id + "|" + it.reviewDate.orEmpty() }
        }
    }) { Text("Start review") }
    picker?.let { target ->
        NotePicker(library, status, target, "", if (target == "Project") "project" else null,
            cancel = { picker = null }) {
            if (target == "Project") project = it.id else link = it.id
            saved = null
            picker = null
        }
    }
}

@Composable
private fun ReviewSession(library: Library, queue: List<String>, done: (String) -> Unit) {
    val start = rememberSaveable { SystemClock.elapsedRealtime() }
    var index by rememberSaveable { mutableIntStateOf(0) }
    var count by rememberSaveable { mutableIntStateOf(0) }
    var writing by rememberSaveable { mutableStateOf(true) }
    var time by remember { mutableStateOf("0:00") }
    var feedback by rememberSaveable { mutableStateOf("") }
    LaunchedEffect(Unit) {
        while (true) {
            val seconds = (SystemClock.elapsedRealtime() - start) / 1000
            time = "${seconds / 60}:" + (seconds % 60).toString().padStart(2, '0')
            delay(1000)
        }
    }
    fun finish() = done("Reviewed $count of ${queue.size} in $time.")
    val entry = queue.getOrNull(index) ?: return
    val id = entry.substringBefore('|')
    key(id) {
        var note by remember { mutableStateOf<Note?>(null) }
        var draft by rememberSaveable { mutableStateOf("") }
        var version by rememberSaveable { mutableStateOf<String?>(null) }
        val action = rememberAction()
        LaunchedEffect(id) {
            try {
                note = library.get(id)
                if (version == null) {
                    draft = note!!.body
                    version = note!!.version
                }
            } catch (e: IllegalStateException) { action.error = e.message }
        }
        fun advance(response: String?) {
            action {
                if (note != null && draft != note?.body) {
                    check(draft.isNotBlank()) { "The note cannot be blank." }
                    val edited = library.edit(id, draft, checkNotNull(version))
                    note = edited
                    version = edited.version
                }
                if (response == null) {
                    finish()
                    return@action
                }
                feedback = when (response) {
                    "skip" -> "Skipped for this session."
                    "suspend" -> {
                        library.weekly("suspend", "id" to id, "suspended" to true)
                        "Suspended until resumed."
                    }
                    else -> {
                        val rated = library.rate(id, if (writing) "writing" else "learning", response)
                        count++
                        "Previous note due " + rated.reviewOn.orEmpty()
                    }
                }
                if (index == queue.lastIndex) finish() else index++
            }
        }
        BackHandler { if (!action.busy) advance(null) }
        Heading("${index + 1} of ${queue.size}") {
            Text(time)
            TextButton(enabled = !action.busy, onClick = { advance(null) }) { Text("Stop") }
        }
        LinearProgressIndicator(progress = { index.toFloat() / queue.size }, modifier = Modifier.fillMaxWidth())
        ActionStatus(action)
        Column(Modifier.fillMaxSize().padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Label("Due " + entry.substringAfter('|'), Modifier.weight(1f))
                Choice(if (writing) "Writing" else "Learning", listOf("Writing", "Learning")) { writing = it == "Writing" }
                TextButton(enabled = !action.busy && note != null, onClick = { advance("suspend") }) { Text("Suspend") }
            }
            if (feedback.isNotEmpty()) Label(feedback)
            note?.let { FilePanel(library, it, compact = true) }
            OutlinedTextField(draft, { draft = it }, Modifier.weight(1f).fillMaxWidth(), enabled = note != null,
                readOnly = action.busy, label = { Text(note?.kind?.caption() ?: "Unavailable") })
            if (action.error != null && note != null && draft != note?.body) {
                Row {
                    TextButton(onClick = { draft = note!!.body; action.error = null }) { Text("Discard draft") }
                    TextButton(enabled = draft.isNotBlank(), onClick = {
                        action { library.capture(draft); finish() }
                    }) { Text("Save copy in Inbox") }
                }
            }
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                val labels = if (writing) listOf("Fruitful", "Skip", "Unfruitful") else listOf("Easy", "Skip", "Hard")
                labels.forEach { label ->
                    val enabled = !action.busy && (note != null || label == "Skip")
                    if (label == "Skip") TextButton(enabled = enabled, onClick = { advance("skip") }) { Text(label) }
                    else Button(enabled = enabled, onClick = { advance(label.lowercase()) },
                        contentPadding = PaddingValues(horizontal = 14.dp)) { Text(label) }
                }
            }
        }
    }
}

@Composable
fun ReviewHistory(library: Library, note: Note, done: () -> Unit) {
    var events by remember { mutableStateOf<List<JSONObject>?>(null) }
    var error by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(note.id) {
        try { events = library.weekly("history", "id" to note.id).rows("history") }
        catch (e: IllegalStateException) { error = e.message }
    }
    AlertDialog(onDismissRequest = done, title = { Text("Review history") },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState())) {
                Label(if (note.suspended) "Suspended" else "Next review  ·  " + (note.reviewOn ?: "New"))
                error?.let { Text(it) }
                if (events?.isEmpty() == true) Text("No ratings yet.")
                events.orEmpty().sortedByDescending { it.optLong("reviewed-at") }.forEach { event ->
                    HorizontalDivider(Modifier.padding(vertical = 10.dp))
                    Text(event.optString("reviewed-on") + "  ·  " + event.optString("response").caption())
                    Label(event.optString("mode").caption() + "  ·  Next " + event.optString("review-on"))
                }
            }
        }, confirmButton = { TextButton(onClick = done) { Text("Done") } })
}
