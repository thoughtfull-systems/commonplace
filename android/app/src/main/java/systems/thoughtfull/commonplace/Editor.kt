package systems.thoughtfull.commonplace

import android.content.ClipData
import android.content.ClipboardManager
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.LifecycleEventEffect
import androidx.lifecycle.Lifecycle
import kotlinx.coroutines.delay

@Composable
fun ColumnScope.Editor(library: Library, id: String, status: Status, done: () -> Unit) {
    var note by remember { mutableStateOf<Memo?>(null) }
    var draft by rememberSaveable { mutableStateOf<String?>(null) }
    var baseVersion by rememberSaveable { mutableStateOf<String?>(null) }
    var discard by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    val action = rememberAction()
    val context = LocalContext.current
    LaunchedEffect(status.generation) {
        try {
            val latest = library.get(id)
            if (!action.busy && (draft == null || draft == note?.body)) {
                draft = latest.body
                baseVersion = latest.version
            }
            note = latest
            error = null
        } catch (e: IllegalStateException) {
            error = e.message ?: "Could not load this memo"
        }
    }

    fun save(exit: Boolean, queue: Boolean? = null) {
        val body = draft
        val version = baseVersion
        val changed = body != null && body != note?.body
        if (!changed && queue == null) {
            if (exit) done()
            return
        }
        if (body == null || version == null) return
        action {
            if (changed) {
                val updated = library.edit(id, body, version)
                note = updated
                baseVersion = updated.version
            }
            if (queue != null) library.process(id, queue)
            if (exit) done()
        }
    }

    val dirty = draft != null && draft != note?.body
    LaunchedEffect(draft, action.busy, note, action.error) {
        if (note != null && dirty && !action.busy && action.error == null && !draft.isNullOrBlank()) {
            delay(600)
            save(false)
        }
    }
    LifecycleEventEffect(Lifecycle.Event.ON_PAUSE) {
        if (dirty && !action.busy && action.error == null && !draft.isNullOrBlank()) save(false)
    }
    fun close() {
        if (dirty && (action.error != null || draft.isNullOrBlank() || note == null)) discard = true
        else if (!action.busy) save(true)
    }
    BackHandler { close() }
    Heading("Memo") {
        TextButton(onClick = ::close, enabled = !action.busy) { Text("Done") }
    }
    ActionStatus(action)
    error?.let { Failure(it) { done() } }
    val current = note
    if (current != null && draft != null) {
        Row(Modifier.fillMaxWidth().padding(horizontal = 18.dp), verticalAlignment = Alignment.CenterVertically) {
            Label(status.spaceName(current.space) + if (current.inbox) "  /  Inbox" else "", Modifier.weight(1f))
            Label(if (dirty) "Unsaved changes" else "Saved on device")
        }
        OutlinedTextField(
            draft.orEmpty(), { draft = it }, Modifier.fillMaxWidth().weight(1f).padding(16.dp),
            placeholder = { Text("Write a memo in Markdown") },
        )
        Row(Modifier.fillMaxWidth().padding(horizontal = 14.dp, vertical = 8.dp),
            horizontalArrangement = Arrangement.SpaceBetween) {
            TextButton(onClick = {
                val clipboard = context.getSystemService(ClipboardManager::class.java)
                clipboard?.setPrimaryClip(ClipData.newPlainText("Memo link", current.uri))
            }) { Text("Copy link") }
            if (action.error != null) {
                TextButton(enabled = !action.busy, onClick = {
                    action { library.capture(draft.orEmpty()); done() }
                }) { Text("Save a copy") }
            } else {
                OutlinedButton(enabled = !action.busy && !draft.isNullOrBlank(),
                    onClick = { save(true, !current.inbox) }) {
                    Text(if (current.inbox) "Keep memo" else "Send to Inbox")
                }
            }
        }
    }
    if (discard) AlertDialog(
        onDismissRequest = { discard = false },
        title = { Text("Discard unsaved changes?") },
        confirmButton = { TextButton(onClick = { done() }) { Text("Discard") } },
        dismissButton = { TextButton(onClick = { discard = false }) { Text("Keep editing") } },
    )
}
