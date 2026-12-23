package systems.thoughtfull.commonplace

import android.annotation.SuppressLint
import android.app.PendingIntent
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.service.quicksettings.Tile
import android.service.quicksettings.TileService
import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.layout.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.unit.dp
import androidx.core.content.IntentCompat

class CaptureActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        val library = (application as Commonplace).library
        val file = if (intent.action == Intent.ACTION_SEND) {
            IntentCompat.getParcelableExtra(intent, Intent.EXTRA_STREAM, Uri::class.java)
                ?: intent.clipData?.takeIf { it.itemCount == 1 }?.getItemAt(0)?.uri?.takeIf { it.scheme == "content" }
        } else null
        val seed = if (intent.action == Intent.ACTION_SEND) {
            sharedText(intent.getStringExtra(Intent.EXTRA_SUBJECT), intent.getCharSequenceExtra(Intent.EXTRA_TEXT)?.toString())
        } else ""
        setContent {
            Page {
                var body by rememberSaveable { mutableStateOf(seed) }
                var destination by remember { mutableStateOf("Device default") }
                var filename by remember { mutableStateOf("Attachment") }
                var confirm by rememberSaveable { mutableStateOf(false) }
                val save = rememberAction()
                val load = rememberAction()
                val focus = remember { FocusRequester() }
                val keyboard = LocalSoftwareKeyboardController.current
                LaunchedEffect(Unit) {
                    if (file == null) {
                        focus.requestFocus()
                        keyboard?.show()
                    }
                    load {
                        library.status().let { destination = it.spaceName(it.captureSpace) }
                        if (file != null) filename = displayFilename(file)
                    }
                }
                fun close() {
                    if (save.busy) return
                    if (body.isNotBlank() && body != seed) confirm = true else finish()
                }
                BackHandler { close() }
                Heading(if (file == null) "Quick capture" else "Import file") {
                    TextButton(onClick = ::close) { Text("Cancel") }
                }
                ActionStatus(load)
                ActionStatus(save)
                if (file != null) Text(filename, Modifier.padding(horizontal = 18.dp, vertical = 8.dp), maxLines = 2)
                OutlinedTextField(
                    body, { body = it },
                    Modifier.weight(1f).fillMaxWidth().padding(horizontal = 18.dp).focusRequester(focus),
                    readOnly = save.busy,
                    placeholder = { Text(if (file == null) "What’s on your mind?" else "Optional title and Markdown") },
                )
                Row(Modifier.fillMaxWidth().padding(18.dp), verticalAlignment = Alignment.CenterVertically) {
                    Label(if (file == null) "$destination  /  Inbox" else "$destination  /  Memos", Modifier.weight(1f))
                    Button(
                        enabled = (file != null || body.isNotBlank()) && !save.busy,
                        onClick = {
                            save {
                                if (file == null) library.capture(body)
                                else library.importUri(this@CaptureActivity, file, body, intent.type)
                                finish()
                            }
                        },
                    ) { Text(if (file == null) "Save memo" else "Save file") }
                }
                if (confirm) AlertDialog(
                    onDismissRequest = { confirm = false },
                    title = { Text("Discard this draft?") },
                    confirmButton = { TextButton(onClick = { finish() }) { Text("Discard") } },
                    dismissButton = { TextButton(onClick = { confirm = false }) { Text("Keep writing") } },
                )
            }
        }
    }
}

fun sharedText(subject: String?, text: String?): String {
    if (subject.isNullOrBlank() || text?.startsWith(subject) == true) return text.orEmpty()
    return if (text.isNullOrBlank()) subject else "$subject\n\n$text"
}

class CaptureTile : TileService() {
    override fun onStartListening() {
        super.onStartListening()
        qsTile?.apply {
            state = Tile.STATE_INACTIVE
            updateTile()
        }
    }

    override fun onClick() {
        super.onClick()
        if (isLocked) unlockAndRun { openCapture() } else openCapture()
    }

    @SuppressLint("StartActivityAndCollapseDeprecated")
    @Suppress("DEPRECATION")
    private fun openCapture() {
        val intent = Intent(this, CaptureActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        if (Build.VERSION.SDK_INT >= 34) {
            startActivityAndCollapse(PendingIntent.getActivity(this, 0, intent, PendingIntent.FLAG_IMMUTABLE))
        } else {
            startActivityAndCollapse(intent)
        }
    }
}
