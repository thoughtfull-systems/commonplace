package systems.thoughtfull.commonplace

import android.content.Intent
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import java.time.LocalDate
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay

class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        val link = intent.dataString.orEmpty()
        setContent {
            Page {
                LibraryScreen(
                    (application as Commonplace).library,
                    link.takeIf { it.startsWith("commonplace:note/") }?.substringAfter('/'),
                    link.takeIf { it.startsWith("commonplace:join/") },
                    intent.getStringExtra("prompt"),
                )
            }
        }
    }
}

@Composable
private fun ColumnScope.LibraryScreen(library: Library, initialNote: String?, invitation: String?, prompt: String?) {
    var status by remember { mutableStateOf<Status?>(null) }
    var history by rememberSaveable { mutableStateOf(listOfNotNull(initialNote)) }
    var settings by rememberSaveable { mutableStateOf(invitation != null) }
    var failure by remember { mutableStateOf<String?>(null) }
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    val context = LocalContext.current
    androidx.lifecycle.compose.LifecycleResumeEffect(context) {
        val lock = discoveryLock(context)
        onPauseOrDispose { lock?.release() }
    }
    LaunchedEffect(library, lifecycle) {
        lifecycle.repeatOnLifecycle(Lifecycle.State.RESUMED) {
            var starting = true
            while (true) {
                try {
                    status = library.status()
                    if (starting && status?.network == "ready") {
                        library.call("sync")
                        starting = false
                    }
                    failure = null
                } catch (e: CancellationException) {
                    throw e
                } catch (e: Exception) {
                    failure = e.message ?: "Unable to open the library"
                }
                delay(1800)
            }
        }
    }
    failure?.let { Failure(it) { failure = null } }
    val state = status
    if (state == null) {
        LinearProgressIndicator(Modifier.fillMaxWidth())
        return
    }

    var hub by rememberSaveable { mutableStateOf(if (prompt == null) "" else "journals") }
    var reviewSpace by rememberSaveable { mutableStateOf<String?>(null) }
    var prompts by remember { mutableStateOf(emptyList<Prompt>()) }
    var refresh by remember { mutableIntStateOf(0) }
    LaunchedEffect(state.generation, refresh, lifecycle) {
        lifecycle.repeatOnLifecycle(Lifecycle.State.RESUMED) {
            while (true) {
                try {
                    prompts = library.prompts()
                    clearResolved(context, prompts)
                } catch (e: IllegalStateException) { failure = e.message }
                delay(30_000)
            }
        }
    }
    val note = history.lastOrNull()
    val sessions = rememberSaveableStateHolder()
    BackHandler(enabled = hub.isNotEmpty()) { hub = "" }
    BackHandler(enabled = settings) { settings = false }
    when {
        settings -> Spaces(library, state, invitation, { status = it }) { settings = false }
        note != null -> key(note) {
            Editor(library, note, state, open = { history = history + it }, done = { history = history.dropLast(1) })
        }
        hub == "journals" -> sessions.SaveableStateProvider("journals") {
            JournalHub(library, state, prompts, { refresh++ }, prompt, { history = listOf(it) }) { hub = "" }
        }
        hub == "spaced" -> SpacedReview(library, state, reviewSpace) { hub = "" }
        else -> sessions.SaveableStateProvider("browser") {
            Browser(library, state, { history = listOf(it) }, { settings = true }, prompts.size,
                { hub = "journals" }, { reviewSpace = it; hub = "spaced" })
        }
    }
}

@Composable
private fun Browser(library: Library, status: Status, edit: (String) -> Unit, settings: () -> Unit,
                    duePrompts: Int, journals: () -> Unit, spaced: (String?) -> Unit) {
    val context = LocalContext.current
    var view by rememberSaveable { mutableStateOf("inbox") }
    val inbox = view == "inbox"
    var filter by rememberSaveable { mutableStateOf("All notes") }
    var search by rememberSaveable { mutableStateOf("") }
    val query = if (view == "all") search else ""
    val kind = if (view == "all") when (filter) {
        "Memos" -> "memo"
        "Tasks" -> "task"
        "Projects" -> "project"
        "Series" -> "series"
        "Journals" -> "journal"
        "Entries" -> "entry"
        else -> null
    } else null
    val effectiveView = if (view == "all" && filter == "Trash") "trash" else view
    var create by rememberSaveable { mutableStateOf(false) }
    var space by rememberSaveable { mutableStateOf<String?>(null) }
    var choosing by remember { mutableStateOf(false) }
    var blockers by remember { mutableStateOf(emptyMap<String, Note>()) }
    var notes by remember(view, space, filter) { mutableStateOf<List<Note>?>(null) }
    var failure by remember { mutableStateOf<String?>(null) }
    var retry by remember { mutableIntStateOf(0) }
    var skipped by rememberSaveable(space) { mutableStateOf(listOf<String>()) }
    val process = rememberAction()
    var finishing by remember { mutableStateOf<Note?>(null) }
    finishing?.let { task ->
        FinishOccurrence(task, { finishing = null }) { skip, comment ->
            finishing = null
            process { library.finish(task.id, skip, comment); retry++ }
        }
    }
    val scope = space?.takeIf { id -> status.spaces.any { it.id == id } }
    var day by remember { mutableStateOf(LocalDate.now()) }
    LaunchedEffect(Unit) {
        while (true) {
            delay(30_000)
            day = LocalDate.now()
        }
    }

    LaunchedEffect(status.generation, effectiveView, scope, kind, query, retry, day) {
        try {
            failure = null
            if (query.isNotBlank()) delay(140)
            val result = library.list(effectiveView, scope, query, kind)
            notes = result
            blockers = library.resolve(result.mapNotNull { it.blocker })
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            notes = null
            failure = e.message ?: "Unable to load notes"
        }
    }

    if (create) NewNote(library, status.spaceName(status.captureSpace), cancel = { create = false }) {
        create = false
        edit(it.id)
    }

    Heading(stringResource(R.string.app_name)) {
        TextButton(onClick = journals) { Text(if (duePrompts == 0) "Journals" else "Journals · $duePrompts") }
        Choice("More", listOf("Spaced review", "Spaces & sync")) {
            if (it == "Spaced review") spaced(scope) else settings()
        }
    }
    Row(
        Modifier.fillMaxWidth().padding(start = 10.dp, end = 18.dp, bottom = 12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(Modifier.weight(1f)) {
            TextButton(onClick = { choosing = true }) {
                Text(scope?.let(status::spaceName) ?: "All spaces",
                    Modifier.weight(1f, fill = false), maxLines = 1, overflow = TextOverflow.Ellipsis)
                Text("  ▾")
            }
            DropdownMenu(expanded = choosing, onDismissRequest = { choosing = false }) {
                DropdownMenuItem(text = { Text("All spaces") },
                    onClick = { space = null; choosing = false })
                status.spaces.forEach { entry ->
                    DropdownMenuItem(text = { Text(entry.name) },
                        onClick = { space = entry.id; choosing = false })
                }
            }
        }
        TextButton(onClick = { create = true }) { Text("New") }
        CaptureButton { context.startActivity(Intent(context, CaptureActivity::class.java)) }
    }

    val views = listOf("inbox", "execute", "plan", "review", "all")
    PrimaryTabRow(selectedTabIndex = views.indexOf(view)) {
        views.forEach { tab ->
            Tab(selected = view == tab, onClick = { view = tab }) {
                Text(tab.caption(), fontSize = 13.sp, maxLines = 1, modifier = Modifier.padding(vertical = 14.dp))
            }
        }
    }
    if (view == "review") {
        TextButton(onClick = { spaced(scope) }, modifier = Modifier.fillMaxWidth()) {
            Text("Start a spaced review")
        }
    }
    if (view == "all") {
        Row(Modifier.padding(horizontal = 10.dp, vertical = 8.dp), verticalAlignment = Alignment.CenterVertically) {
            Choice(filter, listOf("All notes", "Memos", "Tasks", "Projects", "Series", "Journals", "Entries", "Trash")) { filter = it }
            OutlinedTextField(search, { search = it }, Modifier.weight(1f),
                singleLine = true, placeholder = { Text("Search") }, shape = RoundedCornerShape(16.dp),
                trailingIcon = { if (search.isNotEmpty()) TextButton(onClick = { search = "" }) { Text("Clear") } })
        }
    }
    ActionStatus(process)
    failure?.let {
        Failure(it) { retry++ }
        return
    }
    val rows = notes ?: return LinearProgressIndicator(Modifier.fillMaxWidth())
    if (inbox) {
        val pending = rows.filter { it.id !in skipped }
        val note = pending.lastOrNull()
        if (note == null) {
            if (rows.isEmpty()) {
                Empty("Inbox clear", "Quick captures go to " + status.spaceName(status.captureSpace) + ".")
            } else {
                Empty("End of this pass", "You have skipped " + rows.size + " this time.") {
                    Button(onClick = { skipped = emptyList() }) { Text("Start over") }
                }
            }
        } else {
            Column(Modifier.fillMaxSize().padding(18.dp)) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Label(note.kind.caption() + "  ·  " + status.spaceName(note.space), Modifier.weight(1f))
                    Label("${pending.size} left this pass")
                }
                Spacer(Modifier.height(10.dp))
                Surface(
                    modifier = Modifier.weight(1f).fillMaxWidth(),
                    color = MaterialTheme.colorScheme.surfaceContainerLowest,
                    shape = RoundedCornerShape(20.dp),
                ) {
                    key(note.id) {
                        Column(Modifier.verticalScroll(rememberScrollState()).padding(20.dp)) {
                            Label(timestamp(note.modified))
                            Spacer(Modifier.height(16.dp))
                            Text(note.title.ifBlank { "Untitled" }, fontFamily = FontFamily.Serif,
                                style = MaterialTheme.typography.headlineSmall)
                            note.body.substringAfter('\n', "").trim().takeIf { it.isNotEmpty() }?.let {
                                Spacer(Modifier.height(12.dp))
                                Text(it, style = MaterialTheme.typography.bodyLarge)
                            }
                        }
                    }
                }
                if (note.kind == "memo" || (note.kind == "task" && note.series == null)) {
                    Row(Modifier.fillMaxWidth().padding(top = 8.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        val kinds = if (note.kind == "memo") listOf("task", "project") else listOf("project")
                        kinds.forEach { kind ->
                            OutlinedButton(enabled = !process.busy, modifier = Modifier.weight(1f),
                                onClick = { process { edit(library.convert(note.id, kind).id) } }) {
                                Text(if (kind == "task") "Make task" else "Make project")
                            }
                        }
                    }
                }
                Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                    TextButton(enabled = !process.busy, onClick = { skipped += note.id }) { Text("Skip") }
                    TextButton(enabled = !process.busy, onClick = { edit(note.id) }) { Text("Edit") }
                    Spacer(Modifier.weight(1f))
                    Button(enabled = !process.busy, onClick = {
                        process {
                            library.process(note.id, false)
                            retry++
                        }
                    }) { Text(if (note.kind == "memo") "Keep memo" else "Process") }
                }
            }
        }
    } else if (rows.isEmpty()) {
        when {
            query.isNotBlank() -> Empty("No matches", "Try another phrase or space.")
            view == "plan" -> Empty("Nothing to plan", "Projects without a next action and notes you set aside appear here.")
            view == "execute" -> Empty("Nothing actionable", "Check Plan for projects that need a next action.")
            view == "review" -> Empty("Nothing to review", "Check another space or create a task.")
            effectiveView == "trash" -> Empty("Trash is empty", "Notes you trash can be restored here.")
            else -> Empty("No notes here", "Capture an idea or try another filter.")
        }
    } else {
        LazyColumn(Modifier.fillMaxSize()) {
            itemsIndexed(rows, key = { _, note -> note.id }) { index, note ->
                val section = note.section
                if (section != null && rows.getOrNull(index - 1)?.section != section) {
                    Text(section.caption(), Modifier.fillMaxWidth().padding(start = 18.dp, top = 20.dp, bottom = 6.dp),
                        color = MaterialTheme.colorScheme.primary, style = MaterialTheme.typography.titleMedium)
                }
                Row(Modifier.fillMaxWidth().clickable { edit(note.id) }.padding(horizontal = 12.dp, vertical = 10.dp),
                    verticalAlignment = Alignment.CenterVertically) {
                    if (note.work && !note.trashed) Checkbox(
                        checked = note.completed, enabled = !process.busy && !note.skipped && !(note.series != null && note.completed),
                        onCheckedChange = {
                            if (note.series == null) process { library.update(note.id, "completed" to it); retry++ }
                            else finishing = note
                        },
                    )
                    Column(Modifier.weight(1f).padding(horizontal = 6.dp)) {
                        Label(note.kind.caption() + "  ·  " + status.spaceName(note.space))
                        Text(note.displayTitle, maxLines = 2, overflow = TextOverflow.Ellipsis,
                            style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold)
                        val details = note.summary(blockers[note.blocker])
                        if (details.isNotEmpty()) Text(details, style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.primary)
                        if (view == "all") {
                            val preview = note.body.substringAfter('\n', "").trim()
                            if (preview.isNotBlank()) Text(preview, maxLines = 2, overflow = TextOverflow.Ellipsis,
                                style = MaterialTheme.typography.bodyMedium)
                            Label(timestamp(note.modified), Modifier.padding(top = 4.dp))
                        }
                    }
                    if (note.trashed) TextButton(enabled = !process.busy, onClick = {
                        process { library.update(note.id, "trashed" to false); retry++ }
                    }) { Text("Restore") }
                }
                HorizontalDivider(Modifier.padding(horizontal = 18.dp))
            }
        }
    }
}

@Composable
private fun Empty(title: String, caption: String, actions: @Composable () -> Unit = {}) {
    Column(
        Modifier.fillMaxSize().padding(24.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.Center,
    ) {
        Text(title, fontFamily = FontFamily.Serif, style = MaterialTheme.typography.headlineSmall)
        Spacer(Modifier.height(8.dp))
        Text(caption, color = MaterialTheme.colorScheme.onSurfaceVariant)
        Spacer(Modifier.height(20.dp))
        actions()
    }
}
