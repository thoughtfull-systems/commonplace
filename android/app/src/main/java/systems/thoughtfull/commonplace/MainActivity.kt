package systems.thoughtfull.commonplace

import android.content.Intent
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.compose.setContent
import androidx.activity.result.contract.ActivityResultContracts
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import java.time.LocalDate
import java.time.format.DateTimeFormatter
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

    var mode by rememberSaveable { mutableStateOf(if (prompt == null) "Memos" else "Journals") }
    var hub by rememberSaveable { mutableStateOf("") }
    var find by rememberSaveable { mutableStateOf(false) }
    var inboxReview by rememberSaveable { mutableStateOf(false) }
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
    var chat by rememberSaveable { mutableStateOf(false) }
    if (chat) ChatPanel(library, state, note?.let { noteTarget(it).id },
        open = { chat = false; if (it != note) history = history + it },
        close = { chat = false })
    val sessions = rememberSaveableStateHolder()
    // Closing a clean note removes its editor session. A title waiting in
    // quick entry still belongs to that project when it is opened again.
    val taskDrafts = rememberSaveable { hashMapOf<String, String>() }
    BackHandler(enabled = !inboxReview && hub.isNotEmpty()) { hub = "" }
    BackHandler(enabled = !inboxReview && settings) { settings = false }
    when {
        inboxReview -> InboxReview(library, state) { inboxReview = false }
        settings -> Spaces(library, state, invitation, { status = it }) { settings = false }
        note != null -> sessions.SaveableStateProvider("note/$note") {
            val target = noteTarget(note)
            Editor(library, target.id, state, taskDrafts, open = { history = history + it },
                done = { sessions.removeState("note/$note"); history = history.dropLast(1) }, highlight = target.highlight, chat = { chat = true })
        }
        hub == "spaced" -> SpacedReview(library, state, null) { hub = "" }
        hub == "trash" -> {
            Heading("Trash") { TextButton(onClick = { hub = "" }) { Text("Done") } }
            Browser(library, state, "Trash", { history = listOf(it) })
        }
        else -> {
            ClassicChrome {
                val colors = MaterialTheme.colorScheme
                Text("C", Modifier.clip(RoundedCornerShape(7.dp)).background(colors.primary)
                    .padding(horizontal = 8.dp, vertical = 3.dp), color = colors.onPrimary,
                    fontSize = 20.sp, fontFamily = FontFamily.Serif)
                Text("Commonplace", Modifier.weight(1f), maxLines = 1, overflow = TextOverflow.Ellipsis,
                    style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.Bold)
                IconButton(onClick = { find = !find }) {
                    Icon(painterResource(R.drawable.ic_find), "Find", Modifier.size(19.dp))
                }
                ClassicButton("Capture", icon = R.drawable.ic_add) {
                    context.startActivity(Intent(context, CaptureActivity::class.java))
                }
                Choice("More", listOf("Chat", "Spaced review", "Trash", "Spaces & sync"), compact = true) {
                    when (it) {
                        "Chat" -> chat = true
                        "Spaced review" -> hub = "spaced"
                        "Trash" -> hub = "trash"
                        else -> settings = true
                    }
                }
            }
            Column(Modifier.weight(1f)) {
                sessions.SaveableStateProvider(mode) {
                    if (mode == "Journals") {
                        JournalHub(library, state, prompts, { refresh++ }, prompt, { history = listOf(it) }, find)
                    } else {
                        Browser(library, state, mode, { history = listOf(it) }, find, { inboxReview = true })
                    }
                }
            }
            HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)
            Row(Modifier.fillMaxWidth().background(MaterialTheme.colorScheme.surfaceContainer)
                .padding(horizontal = 6.dp, vertical = 3.dp)) {
                val tabs = listOf(
                    "Memos" to R.drawable.ic_memo, "Tasks" to R.drawable.ic_tasks,
                    "Journals" to R.drawable.ic_journals, "Inbox" to R.drawable.ic_inbox,
                )
                for ((tab, drawable) in tabs) {
                    val selected = tab == mode
                    val colors = MaterialTheme.colorScheme
                    Column(Modifier.weight(1f).padding(horizontal = 2.dp).clip(RoundedCornerShape(8.dp))
                        .background(if (selected) colors.primaryContainer else colors.surfaceContainer)
                        .selectable(selected, role = Role.Tab, onClick = {
                            if (tab == "Inbox") inboxReview = true else { mode = tab; find = false }
                        }).heightIn(min = 48.dp).padding(vertical = 3.dp),
                        horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.Center) {
                        Icon(painterResource(drawable), null, Modifier.size(18.dp))
                        Text(if (tab == "Journals" && prompts.isNotEmpty()) "$tab · " + prompts.size else tab,
                            maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.labelSmall)
                    }
                }
            }
        }
    }
}

@Composable
private fun Browser(
    library: Library, status: Status, mode: String, edit: (String) -> Unit,
    find: Boolean = false, openInbox: () -> Unit = {},
) {
    val tasks = mode == "Tasks"
    val trash = mode == "Trash"
    var view by rememberSaveable(mode) { mutableStateOf(if (tasks) "execute" else if (trash) "trash" else "all") }
    var search by rememberSaveable { mutableStateOf("") }
    var create by rememberSaveable { mutableStateOf(false) }
    var space by rememberSaveable { mutableStateOf<String?>(null) }
    var choosing by remember { mutableStateOf(false) }
    var blockers by remember { mutableStateOf(emptyMap<String, Note>()) }
    var notes by remember(view, space) { mutableStateOf<List<Note>?>(null) }
    var failure by remember { mutableStateOf<String?>(null) }
    var retry by remember { mutableIntStateOf(0) }
    val process = rememberAction()
    val context = LocalContext.current
    val importFile = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri != null) process { edit(library.importUri(context, uri).id) }
    }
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

    LaunchedEffect(status.generation, view, scope, search, retry, day) {
        try {
            failure = null
            if (search.isNotBlank()) delay(140)
            val kinds = when {
                !tasks && !trash -> listOf("memo", "article", "file", "highlight")
                view == "series" -> listOf("series")
                tasks && view == "all" -> listOf("task", "project")
                else -> null
            }
            val effectiveView = if (view == "series") "all" else view
            val result = library.list(effectiveView, scope, search, kinds = kinds,
                inInbox = false.takeIf { effectiveView == "all" })
            notes = if (view == "execute") result.sortedBy(::doGroup) else result
            blockers = library.resolve(result.mapNotNull { it.blocker })
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            notes = null
            failure = e.message ?: "Unable to load notes"
        }
    }

    if (create) NewNote(library, status.spaceName(status.captureSpace),
        kinds = if (tasks) listOf("Task", "Project", "Recurring task") else listOf("Memo"),
        cancel = { create = false }) {
        create = false
        edit(it.id)
    }

    if (!trash) {
        Row(Modifier.fillMaxWidth().padding(start = 15.dp, end = 15.dp, top = 16.dp, bottom = 8.dp),
            horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                WorkspaceTitle(mode)
                if (tasks) Label(day.format(DateTimeFormatter.ofPattern("EEEE, MMMM d")))
            }
            if (!tasks) ClassicButton("Import", enabled = !process.busy) { importFile.launch(arrayOf("*/*")) }
            ClassicButton(if (tasks) "New task" else "New memo", filled = !tasks, icon = R.drawable.ic_add) {
                create = true
            }
        }
    }
    if (tasks) {
        Row(Modifier.fillMaxWidth().padding(horizontal = 15.dp, vertical = 4.dp),
            horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
            val toggles = mapOf("execute" to "Do", "plan" to "Plan")
            ClassicSegment(toggles.values.toList(), toggles[view].orEmpty()) { label ->
                view = toggles.entries.first { it.value == label }.key
            }
            val views = linkedMapOf("all" to "All tasks", "series" to "Series", "review" to "GTD review")
            Choice(views[view] ?: "More task views", views.values.toList(), compact = true) { label ->
                view = views.entries.first { it.value == label }.key
            }
            Spacer(Modifier.weight(1f))
            ClassicButton("Inbox review", onClick = openInbox)
        }
    }
    if (find || !tasks || search.isNotBlank() || scope != null) {
        Row(Modifier.fillMaxWidth().padding(horizontal = 15.dp, vertical = 6.dp),
            horizontalArrangement = Arrangement.spacedBy(7.dp), verticalAlignment = Alignment.CenterVertically) {
            OutlinedTextField(search, { search = it }, Modifier.weight(1f), singleLine = true,
                placeholder = { Text(if (tasks || trash) "Find a note" else "Find memos, articles and files") },
                shape = RoundedCornerShape(8.dp),
                colors = OutlinedTextFieldDefaults.colors(
                    unfocusedContainerColor = MaterialTheme.colorScheme.surfaceVariant,
                    unfocusedBorderColor = MaterialTheme.colorScheme.outlineVariant,
                ),
                trailingIcon = if (search.isNotEmpty()) { { TextButton(onClick = { search = "" }) { Text("Clear") } } } else null)
            Box(Modifier.widthIn(max = 114.dp)) {
                TextButton(onClick = { choosing = true }) {
                    Text(scope?.let(status::spaceName) ?: "All spaces", maxLines = 1, overflow = TextOverflow.Ellipsis)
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
        }
    }
    ActionStatus(process)
    failure?.let {
        Failure(it) { retry++ }
        return
    }
    val rows = notes ?: return LinearProgressIndicator(Modifier.fillMaxWidth())
    if (rows.isEmpty()) {
        when {
            search.isNotBlank() -> Empty("No matches", "Try another phrase or space.")
            view == "plan" -> Empty("Nothing to plan", "Projects without a next action and notes you set aside appear here.")
            view == "execute" -> Empty("Nothing actionable", "Check Plan for projects that need a next action.")
            view == "review" -> Empty("Nothing to review", "Check another space or create a task.")
            view == "trash" -> Empty("Trash is empty", "Notes you trash can be restored here.")
            else -> Empty("No notes here", "Capture an idea or try another filter.")
        }
    } else {
        LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(start = 15.dp, end = 15.dp, top = 6.dp, bottom = 14.dp)) {
            itemsIndexed(rows, key = { _, note -> note.id }) { index, note ->
                val section = sectionFor(note, view)
                val first = index == 0 || rows.getOrNull(index - 1)?.let { sectionFor(it, view) } != section
                val last = index == rows.lastIndex || rows.getOrNull(index + 1)?.let { sectionFor(it, view) } != section
                if (first && section != null) {
                    Text(section.caption(), Modifier.padding(top = if (index == 0) 4.dp else 17.dp, bottom = 6.dp),
                        style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.Bold)
                }
                val doTask = view == "execute" && note.kind == "task"
                Row(Modifier.fillMaxWidth().classicPanel(first, last).clickable { edit(note.id) }
                    .heightIn(min = 52.dp).padding(horizontal = 11.dp, vertical = 5.dp),
                    horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                    if (note.work && !note.trashed && (view != "execute" || doTask)) Checkbox(
                        checked = note.completed, enabled = !process.busy && !note.skipped && !(note.series != null && note.completed),
                        onCheckedChange = {
                            if (note.series == null) process { library.update(note.id, "completed" to it); retry++ }
                            else finishing = note
                        },
                    )
                    Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                        Text(note.displayTitle, maxLines = 2, overflow = TextOverflow.Ellipsis,
                            style = MaterialTheme.typography.bodyMedium, fontWeight = FontWeight.SemiBold)
                        val summary = note.summary(blockers[note.blocker])
                        val detail = when {
                            note.article != null -> note.article.byline.ifEmpty { note.article.url }
                            note.highlight != null -> "PDF · Page ${note.highlight.page}  ·  " + status.spaceName(note.space)
                            note.attachment != null -> note.attachment.detail(context) + "  ·  " + note.attachment.name
                            note.kind == "memo" -> note.body.substringAfter('\n', "").lineSequence()
                                .firstOrNull { it.isNotBlank() }?.trim().orEmpty().ifBlank { status.spaceName(note.space) }
                            doTask || summary.isBlank() -> status.spaceName(note.space)
                            else -> summary
                        }
                        Text(detail, maxLines = 1, overflow = TextOverflow.Ellipsis,
                            style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                    val due = note.due?.takeIf { doTask }
                    if (due != null) {
                        val date = LocalDate.parse(due)
                        val soon = date <= day
                        val colors = MaterialTheme.colorScheme
                        Text(if (date == day) "Due today" else "Due " + date.format(workspaceDate),
                            Modifier.clip(RoundedCornerShape(5.dp))
                                .background(if (soon) colors.errorContainer else colors.surfaceContainerLowest)
                                .padding(horizontal = 6.dp, vertical = 3.dp),
                            style = MaterialTheme.typography.labelSmall,
                            color = if (soon) colors.error else colors.onSurfaceVariant)
                    } else if (doTask && note.scheduled != null) {
                        Label(LocalDate.parse(note.scheduled).format(workspaceDate))
                    } else if (note.trashed) {
                        TextButton(enabled = !process.busy, onClick = {
                            process { library.update(note.id, "trashed" to false); retry++ }
                        }) { Text("Restore") }
                    } else {
                        if (note.kind == "memo") Label(timestamp(note.modified).substringBefore(','))
                        if (note.article != null) Label("Article")
                        if (note.attachment != null) Label("File")
                        if (note.highlight != null) Label("Highlight")
                        Label("›")
                    }
                }
            }
        }
    }
}

private val workspaceDate = DateTimeFormatter.ofPattern("MMM d")
private val doSections = listOf("Due & scheduled", "Actionable projects", "Standalone tasks")

private fun doGroup(note: Note): Int = when {
    note.kind == "project" -> 1
    note.scheduled != null || note.due != null -> 0
    else -> 2
}

private fun sectionFor(note: Note, view: String): String? =
    if (view == "execute") doSections[doGroup(note)] else note.section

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
