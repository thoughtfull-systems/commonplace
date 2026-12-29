package systems.thoughtfull.commonplace

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay
import org.json.JSONArray
import org.json.JSONObject

private fun JSONObject.enabledSpaces(): Set<String> {
    val ids = getJSONArray("spaces")
    return List(ids.length()) { ids.getString(it) }.toSet()
}

@Composable
fun ChatPanel(library: Library, status: Status, current: String?, open: (String) -> Unit, close: () -> Unit) {
    Dialog(onDismissRequest = close, properties = DialogProperties(usePlatformDefaultWidth = false)) {
        Box(Modifier.fillMaxSize(), contentAlignment = Alignment.CenterEnd) {
            Surface(Modifier.widthIn(max = 440.dp).fillMaxWidth().fillMaxHeight()) {
                Column(Modifier.safeDrawingPadding().imePadding()) {
                    Conversation(library, status, current, open, close)
                }
            }
        }
    }
}

@Composable
private fun ColumnScope.Conversation(
    library: Library, status: Status, current: String?, open: (String) -> Unit, close: () -> Unit,
) {
    var snapshot by remember { mutableStateOf<JSONObject?>(null) }
    var partial by remember { mutableStateOf("") }
    var refresh by remember { mutableIntStateOf(0) }
    var dialog by remember { mutableStateOf("") }
    val action = rememberAction()
    var message by rememberSaveable { mutableStateOf("") }
    LaunchedEffect(refresh) {
        try {
            val initial = library.call("chat_state")
            snapshot = initial
            partial = initial.getJSONArray("turns").let { it.optJSONObject(it.length() - 1)?.getString("answer").orEmpty() }
            if (initial.getBoolean("busy")) {
                while (true) {
                    delay(180)
                    val update = library.call("chat_state", "progress" to true)
                    if (!update.has("partial")) {
                        snapshot = update
                        break
                    }
                    partial = update.getString("partial")
                }
            }
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            action.error = e.message ?: "Chat unavailable"
        }
    }
    val state = snapshot
    if (state == null) {
        Heading("Chat") { TextButton(onClick = close) { Text("Close") } }
        ActionStatus(action)
        return
    }
    val settings = state.getJSONObject("settings")
    val spaces = settings.enabledSpaces()
    val title = state.optString("title")
    val turns = state.objects("turns") { it }
    val busy = state.getBoolean("busy")
    val configured = state.getBoolean("configured")
    fun run(op: String, vararg fields: Pair<String, Any?>) = action {
        library.call(op, *fields)
        if (op == "chat_send") message = ""
        dialog = ""
        refresh++
    }

    if (dialog == "settings") {
        BackHandler { dialog = "" }
        ChatSettings(library, status, state, action, cancel = { dialog = "" }) { args ->
            run("chat_configure", *args)
        }
        return
    }
    ClassicChrome {
        Text("Chat", Modifier.weight(1f), style = MaterialTheme.typography.titleMedium)
        if (turns.isNotEmpty()) {
            TextButton(enabled = !busy, onClick = { dialog = "new" }) { Text("New") }
            TextButton(enabled = !busy, onClick = { dialog = "save" }) { Text("Save") }
        }
        TextButton(enabled = !busy, onClick = { dialog = "settings" }) { Text("Settings") }
        TextButton(onClick = close) { Text("Close") }
    }
    if (title.isNotBlank()) {
        Text(title, Modifier.fillMaxWidth().padding(horizontal = 14.dp, vertical = 6.dp),
            style = MaterialTheme.typography.titleLarge, maxLines = 2, overflow = TextOverflow.Ellipsis)
    }
    val access = (listOf("Web") + status.spaces.filter { it.id in spaces }.map { it.name }).joinToString()
    Label(settings.getString("model") + "  ·  " + access)
    ActionStatus(action)
    state.text("problem")?.let { Text(it, color = MaterialTheme.colorScheme.error) }
    val list = rememberLazyListState()
    LaunchedEffect(turns.size, busy, partial.length) {
        if (turns.isNotEmpty() && (!list.canScrollForward || list.layoutInfo.visibleItemsInfo.lastOrNull()?.index == turns.lastIndex))
            list.scrollToItem(turns.size)
    }
    LazyColumn(Modifier.weight(1f).fillMaxWidth(), state = list, contentPadding = PaddingValues(14.dp),
        verticalArrangement = Arrangement.spacedBy(14.dp)) {
        if (turns.isEmpty()) item {
            Text(if (configured) "Ask a question" else "Connect to OpenAI", style = MaterialTheme.typography.titleLarge)
            Spacer(Modifier.height(8.dp))
            Text(if (!configured) "Enter your API key and choose which spaces Chat can search in Settings."
                else if (spaces.isEmpty()) "Ask about current events or search the web. Enable spaces in Settings to include notes."
                else "Ask about your notes or search the web. Tap a numbered source to check the answer.")
        }
        items(turns.size) { index ->
            val turn = turns[index]
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                SelectionContainer { Text(turn.getString("question"), Modifier.fillMaxWidth().classicPanel().padding(12.dp)) }
                Label(turn.getString("model"))
                val reply = if (busy && index == turns.lastIndex) partial else turn.getString("answer")
                if (reply.isNotEmpty()) ChatReply(library, reply)
                else if (busy && index == turns.lastIndex) Label("Working…")
                turn.text("error")?.let {
                    Text(it, color = MaterialTheme.colorScheme.error)
                    if (index == turns.lastIndex && !busy) TextButton(onClick = { run("chat_retry") }) { Text("Retry") }
                }
                for (source in turn.objects("sources") { it }) key(index, source.getInt("number")) {
                    Citation(source, open)
                }
            }
        }
        item { Spacer(Modifier.height(2.dp)) }
    }
    HorizontalDivider()
    if (busy) LinearProgressIndicator(Modifier.fillMaxWidth())
    Row(Modifier.fillMaxWidth().padding(10.dp), verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        OutlinedTextField(message, { message = it }, Modifier.weight(1f), maxLines = 4,
            placeholder = { Text("Ask Commonplace") })
        when {
            busy -> ClassicButton("Stop", enabled = !action.busy) { run("chat_stop") }
            !configured -> ClassicButton("Set up", filled = true) { dialog = "settings" }
            else -> ClassicButton("Send", filled = true, enabled = message.isNotBlank() && !action.busy) {
                run("chat_send", "question" to message, "current" to current)
            }
        }
    }
    if (dialog == "new") AlertDialog(
        onDismissRequest = { dialog = "" }, title = { Text("Start a new chat?") },
        text = { Text("This clears the conversation on this device. Saved memos stay in your library.") },
        confirmButton = { TextButton(onClick = { run("chat_new") }) { Text("New chat") } },
        dismissButton = { TextButton(onClick = { dialog = "" }) { Text("Cancel") } })
    if (dialog == "save") AlertDialog(
        onDismissRequest = { dialog = "" }, title = { Text("Save chat as a memo") },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState())) {
                Text(title, style = MaterialTheme.typography.titleMedium)
                Spacer(Modifier.height(8.dp))
                Text("Choose a space to sync a copy of the conversation and source links.")
                ActionStatus(action)
                for (space in status.spaces) TextButton(enabled = !action.busy, onClick = {
                    action { open(library.call("chat_save", "space" to space.id).getString("id")) }
                }) { Text(space.name) }
            }
        },
        confirmButton = { TextButton(onClick = { dialog = "" }) { Text("Cancel") } })
}

@Composable
private fun Citation(source: JSONObject, open: (String) -> Unit) {
    var expanded by remember { mutableStateOf(false) }
    val uri = LocalUriHandler.current
    val url = source.text("url")
    if (url != null) {
        Column(Modifier.fillMaxWidth().classicPanel().clickable { uri.openUri(url) }.padding(10.dp)) {
            Text("[" + source.getInt("number") + "]  " + source.getString("title"),
                color = MaterialTheme.colorScheme.primary, maxLines = 2, overflow = TextOverflow.Ellipsis)
            Label(source.getString("domain"))
        }
        return
    }
    Column(Modifier.fillMaxWidth().classicPanel().padding(horizontal = 10.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            val page = source.optInt("page").takeIf { it > 0 }?.let { " · p. " + it }.orEmpty()
            Text("[" + source.getInt("number") + "]  " + source.getString("title") + page,
                Modifier.weight(1f).clickable { open(source.getString("id")) }.padding(vertical = 12.dp),
                color = MaterialTheme.colorScheme.primary, maxLines = 2, overflow = TextOverflow.Ellipsis)
            TextButton(onClick = { expanded = !expanded }) { Text(if (expanded) "Hide" else "Excerpt") }
        }
        if (expanded) {
            SelectionContainer { Text(source.getString("excerpt"), Modifier.padding(bottom = 10.dp),
                style = MaterialTheme.typography.bodySmall) }
            source.text("jump")?.let { jump -> TextButton(onClick = { uri.openUri(jump) }) { Text("Watch from here") } }
        }
    }
}

@Composable
private fun ChatCheck(title: String, checked: Boolean, toggle: (Boolean) -> Unit) {
    Row(Modifier.fillMaxWidth().clickable { toggle(!checked) }, verticalAlignment = Alignment.CenterVertically) {
        Checkbox(checked, onCheckedChange = toggle)
        Text(title, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}

@Composable
private fun ColumnScope.ChatSettings(
    library: Library, status: Status, state: JSONObject, action: Action, cancel: () -> Unit,
    save: (Array<Pair<String, Any?>>) -> Unit,
) {
    val settings = state.getJSONObject("settings")
    var model by remember { mutableStateOf(settings.getString("model")) }
    val initialModels = remember(state) {
        val ids = state.getJSONArray("models")
        List(ids.length()) { ids.getString(it) }
    }
    var models by remember { mutableStateOf(initialModels) }
    var feedback by remember { mutableStateOf<String?>(null) }
    val test = rememberAction()
    var key by remember { mutableStateOf("") }
    var clear by remember { mutableStateOf(false) }
    var spaces by remember { mutableStateOf(settings.enabledSpaces()) }
    var instructions by remember { mutableStateOf(settings.text("instructions")) }
    var title by remember { mutableStateOf(state.text("instructions-title")) }
    var picking by remember { mutableStateOf(false) }
    ClassicChrome {
        TextButton(onClick = cancel) { Text("Cancel") }
        Text("Chat settings", Modifier.weight(1f), style = MaterialTheme.typography.titleMedium)
        ClassicButton("Save", filled = true, enabled = !action.busy && !test.busy) {
            save(arrayOf("model" to model, "spaces" to JSONArray(spaces.toList()), "instructions" to instructions,
                "key" to if (clear) "" else key.ifBlank { null }))
        }
    }
    ActionStatus(action)
    Column(Modifier.weight(1f).verticalScroll(rememberScrollState()).padding(16.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp)) {
        Text("OpenAI receives your messages, instructions and passages from enabled spaces. Chat can also send standalone public queries to OpenAI web search. The key and chat history are stored on this device.")
        val configured = state.getBoolean("configured")
        fun resetTest() {
            feedback = null
            test.error = null
            models = (listOf(model) + initialModels).distinct()
        }
        OutlinedTextField(key, { key = it; resetTest() }, Modifier.fillMaxWidth(),
            enabled = !clear && !test.busy, singleLine = true,
            label = { Text(if (configured) "Replace OpenAI API key" else "OpenAI API key") },
            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password),
            visualTransformation = PasswordVisualTransformation())
        if (configured) ChatCheck("Remove saved key", clear) {
            if (!test.busy) { clear = it; resetTest() }
        }
        if (!clear) {
            ClassicButton(if (configured && key.isBlank()) "Test saved key" else "Test API key",
                enabled = !test.busy && !action.busy && (configured || key.isNotBlank())) {
                test {
                    feedback = null
                    val response = library.call("chat_test_key", "key" to key.ifBlank { null })
                    val ids = response.getJSONArray("models")
                    val available = List(ids.length()) { ids.getString(it) }
                    if (available.isNotEmpty()) {
                        models = available
                        if (model !in models) model = models.first()
                        feedback = "Key accepted. Choose a model and save."
                    } else {
                        feedback = "Key accepted. OpenAI listed no matching chat models. Showing preset choices."
                    }
                }
            }
            ActionStatus(test)
            feedback?.let { Text(it, style = MaterialTheme.typography.bodySmall) }
        }
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text("Model", Modifier.weight(1f))
            Choice(model, models) { model = it }
        }
        HorizontalDivider()
        Text("Search and read notes", style = MaterialTheme.typography.titleMedium)
        if (state.getJSONArray("turns").length() > 0) Label("Start a new chat before changing spaces or instructions.")
        for (space in status.spaces) ChatCheck(space.name, space.id in spaces) {
            spaces = if (it) spaces + space.id else spaces - space.id
        }
        Text("Instructions", style = MaterialTheme.typography.titleMedium)
        TextButton(onClick = { picking = true }) { Text(title ?: "Choose a note…") }
        if (instructions != null) TextButton(onClick = { instructions = null; title = null }) { Text("Clear instructions") }
    }
    if (picking) NotePicker(library, status, "Instruction note", "", cancel = { picking = false }) {
        instructions = it.id
        title = it.displayTitle
        picking = false
    }
}
