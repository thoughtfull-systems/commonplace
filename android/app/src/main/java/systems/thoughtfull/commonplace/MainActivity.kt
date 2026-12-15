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
import androidx.compose.foundation.lazy.items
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
                )
            }
        }
    }
}

@Composable
private fun ColumnScope.LibraryScreen(library: Library, initialNote: String?, invitation: String?) {
    var status by remember { mutableStateOf<Status?>(null) }
    var selected by rememberSaveable { mutableStateOf(initialNote) }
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

    val note = selected
    val sessions = rememberSaveableStateHolder()
    BackHandler(enabled = settings) { settings = false }
    when {
        settings -> Spaces(library, state, invitation, { status = it }) { settings = false }
        note != null -> Editor(library, note, state) { selected = null }
        else -> sessions.SaveableStateProvider("browser") {
            Browser(library, state, { selected = it }, { settings = true })
        }
    }
}

@Composable
private fun Browser(library: Library, status: Status, edit: (String) -> Unit, settings: () -> Unit) {
    val context = LocalContext.current
    var inbox by rememberSaveable { mutableStateOf(true) }
    var space by rememberSaveable { mutableStateOf<String?>(null) }
    var choosing by remember { mutableStateOf(false) }
    var search by rememberSaveable { mutableStateOf("") }
    var notes by remember(inbox, space) { mutableStateOf<List<Memo>?>(null) }
    var failure by remember { mutableStateOf<String?>(null) }
    var retry by remember { mutableIntStateOf(0) }
    var skipped by rememberSaveable(space) { mutableStateOf(listOf<String>()) }
    val process = rememberAction()
    val scope = space?.takeIf { id -> status.spaces.any { it.id == id } }
    val query = if (inbox) "" else search

    LaunchedEffect(status.generation, inbox, scope, query, retry) {
        try {
            failure = null
            if (query.isNotBlank()) delay(140)
            notes = library.list(inbox, scope, query)
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            notes = null
            failure = e.message ?: "Unable to load memos"
        }
    }

    Heading(stringResource(R.string.app_name)) {
        TextButton(onClick = settings) { Text("Spaces & sync") }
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
        CaptureButton { context.startActivity(Intent(context, CaptureActivity::class.java)) }
    }

    PrimaryTabRow(selectedTabIndex = if (inbox) 0 else 1) {
        Tab(selected = inbox, onClick = { inbox = true }, text = { Text("Inbox") })
        Tab(selected = !inbox, onClick = { inbox = false }, text = { Text("All memos") })
    }
    if (!inbox) {
        OutlinedTextField(search, { search = it }, Modifier.fillMaxWidth().padding(16.dp),
            singleLine = true, placeholder = { Text("Search memos") }, shape = RoundedCornerShape(16.dp),
            trailingIcon = { if (search.isNotEmpty()) TextButton(onClick = { search = "" }) { Text("Clear") } })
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
                    Label(status.spaceName(note.space), Modifier.weight(1f))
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
                Spacer(Modifier.height(14.dp))
                Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                    TextButton(enabled = !process.busy, onClick = { skipped += note.id }) { Text("Skip") }
                    TextButton(enabled = !process.busy, onClick = { edit(note.id) }) { Text("Edit") }
                    Spacer(Modifier.weight(1f))
                    Button(enabled = !process.busy, onClick = {
                        process {
                            library.process(note.id, false)
                            notes = rows.filter { it.id != note.id }
                        }
                    }) { Text("Keep memo") }
                }
            }
        }
    } else if (rows.isEmpty()) {
        Empty(if (query.isBlank()) "No memos yet" else "No matches",
            if (query.isBlank()) "Capture an idea to get started." else "Try another phrase or space.")
    } else {
        LazyColumn(Modifier.fillMaxSize()) {
            items(rows, key = { it.id }) { note ->
                Column(Modifier.fillMaxWidth().clickable { edit(note.id) }.padding(horizontal = 20.dp, vertical = 14.dp)) {
                    Label(status.spaceName(note.space) + if (note.inbox) "   /   Inbox" else "")
                    Text(note.title.ifBlank { "Untitled" }, maxLines = 2, overflow = TextOverflow.Ellipsis,
                        style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold)
                    val preview = note.body.substringAfter('\n', "").trim()
                    if (preview.isNotBlank()) Text(preview, maxLines = 2, overflow = TextOverflow.Ellipsis,
                        style = MaterialTheme.typography.bodyMedium)
                    Label(timestamp(note.modified), Modifier.padding(top = 4.dp))
                }
                HorizontalDivider(Modifier.padding(horizontal = 20.dp))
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
