package systems.thoughtfull.commonplace

import android.content.ClipData
import android.content.ClipboardManager
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.listSaver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import java.io.File
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.withContext
import kotlin.math.roundToInt

@Composable
internal fun PdfReader(
    library: Library, note: Note, generation: Long, highlight: String?, open: (String) -> Unit, modifier: Modifier,
) {
    val context = LocalContext.current
    val action = rememberAction()
    var source by remember { mutableStateOf<File?>(null) }
    var count by remember { mutableIntStateOf(0) }
    var page by rememberSaveable { mutableIntStateOf(1) }
    var view by rememberSaveable(stateSaver = listSaver(
        save = { listOf(it.top, it.left, it.zoom) },
        restore = { PdfView(it[0] as Int, it[1] as Int, it[2] as Float) },
    )) { mutableStateOf(PdfView()) }
    var initialized by rememberSaveable { mutableStateOf(false) }
    var marks by remember { mutableStateOf<List<Note>>(emptyList()) }
    var active by rememberSaveable { mutableStateOf<String?>(null) }
    var jumpRequest by remember { mutableIntStateOf(0) }
    var editingQuote by remember { mutableStateOf(false) }
    var pause by remember { mutableIntStateOf(0) }
    LifecycleEventEffect(Lifecycle.Event.ON_PAUSE) { pause++ }
    var showIndex by remember { mutableStateOf(false) }
    var jump by remember { mutableStateOf(false) }
    var pending by remember { mutableStateOf<PageSelection?>(null) }
    var frameSize by remember { mutableStateOf(IntSize.Zero) }
    var retry by remember { mutableIntStateOf(0) }
    fun go(number: Int, mark: Note? = null) {
        page = number.coerceIn(1, count)
        val top = ((mark?.highlight?.boxes?.minOfOrNull { it.top } ?: 0) - 60_000).coerceAtLeast(0)
        view = if (mark == null) view.copy(top = top) else PdfView(top = top)
        active = mark?.id
        pending = null
        jumpRequest++
    }
    LaunchedEffect(retry) {
        try {
            val local = library.openFile(note.id, localOnly = true)
            count = local.pdfPageCount()
            marks = library.pdfHighlights(note)
            if (initialized) {
                page = page.coerceIn(1, count)
            } else {
                val selected = marks.find { it.id == highlight && (it.highlight?.page ?: 0) in 1..count }
                if (selected != null) go(requireNotNull(selected.highlight).page, selected)
                else {
                    val saved = library.pdfPosition(note)
                    go(saved.page)
                    view = PdfView(top = saved.top)
                    if (highlight != null) action.error = "This highlight is unavailable on this device."
                }
                initialized = true
            }
            source = local
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            action.error = if (e is SecurityException) "Open this protected PDF in another viewer."
                else e.message ?: "Unable to read this PDF."
        }
    }

    Column(modifier) {
        val local = source
        if (local == null) {
            if (action.error == null) LinearProgressIndicator(Modifier.fillMaxWidth())
            else {
                Label(action.error.orEmpty())
                ClassicButton("Retry") { action.error = null; retry++ }
            }
            return@Column
        }
        LaunchedEffect(generation) {
            try {
                marks = library.pdfHighlights(note).filter { (it.highlight?.page ?: 0) in 1..count }
                if (active != null && marks.none { it.id == active }) active = null
            } catch (e: CancellationException) {
                throw e
            } catch (e: IllegalStateException) {
                action.error = e.message
            }
        }
        LaunchedEffect(local, pause) {
            var saved: PdfPosition? = null
            suspend fun save(position: PdfPosition) {
                if (saved == position) return
                try {
                    saved = library.pdfPosition(note, position)
                } catch (e: CancellationException) {
                    throw e
                } catch (e: IllegalStateException) {
                    action.error = e.message
                }
            }
            try {
                snapshotFlow { PdfPosition(page, view.top) }.collectLatest {
                    delay(30_000)
                    save(it)
                }
            } finally {
                // Switching to notes on a phone removes this pane immediately.
                withContext(NonCancellable) { save(PdfPosition(page, view.top)) }
            }
        }
        fun zoom(factor: Float) {
            val width = frameSize.width.toFloat()
            if (width <= 0f) return
            view = view.transform(width, factor)
            jumpRequest++
        }
        fun copy(label: String, value: String) {
            context.getSystemService(ClipboardManager::class.java)?.setPrimaryClip(ClipData.newPlainText(label, value))
        }
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.SpaceBetween) {
            IconButton(onClick = { go(page - 1) }, enabled = page > 1 && !action.busy,
                modifier = Modifier.semantics { contentDescription = "Previous page" }) { Text("‹", style = MaterialTheme.typography.titleLarge) }
            TextButton(onClick = { jump = true }, enabled = !action.busy) { Text("$page / $count") }
            IconButton(onClick = { go(page + 1) }, enabled = page < count && !action.busy,
                modifier = Modifier.semantics { contentDescription = "Next page" }) { Text("›", style = MaterialTheme.typography.titleLarge) }
            IconButton(onClick = { zoom(1 / 1.5f) }, enabled = view.zoom > 1f,
                modifier = Modifier.semantics { contentDescription = "Zoom out" }) { Text("−") }
            Label("${(view.zoom * 100).roundToInt()}%", Modifier.clickable { zoom(1f / view.zoom) }
                .semantics { contentDescription = "Fit page width" }.padding(vertical = 12.dp))
            IconButton(onClick = { zoom(1.5f) }, enabled = view.zoom < 5f,
                modifier = Modifier.semantics { contentDescription = "Zoom in" }) { Text("+") }
        }
        val current = marks.find { it.id == active }
        PdfFlow(local, count, page, view, jumpRequest, marks, active, pending,
            Modifier.fillMaxWidth().weight(1f).onSizeChanged { frameSize = it },
            update = { number, next -> page = number; view = next },
            tap = { active = it; pending = null },
            select = { number, x1, y1, x2, y2 ->
                action {
                    active = null
                    pending = PageSelection(number, local.pdfSelection(number, x1, y1, x2, y2))
                }
            })
        ActionStatus(action)
        val selected = pending
        if (selected != null) {
            val quote = selected.selection.quote
            if (quote.isNotBlank()) Text(quote, maxLines = 2, overflow = TextOverflow.Ellipsis,
                style = MaterialTheme.typography.bodySmall)
            FlowRow(verticalArrangement = Arrangement.Center) {
                ClassicButton("Highlight", filled = true, enabled = !action.busy) {
                    action {
                        val result = library.saveHighlight(note, selected.page, selected.selection)
                        marks = (marks.filterNot { it.id == result.id } + result).sortedBy { it.highlight?.page }
                        active = result.id
                        pending = null
                    }
                }
                if (quote.isNotBlank()) TextButton(onClick = { copy("PDF text", quote) }) { Text("Copy text") }
                else TextButton(onClick = { editingQuote = true }) { Text("Add quote") }
                TextButton(onClick = { pending = null }) { Text("Clear") }
            }
            if (editingQuote) {
                var text by remember { mutableStateOf(quote) }
                AlertDialog(onDismissRequest = { editingQuote = false }, title = { Text("Quote · Page ${selected.page}") },
                    text = { OutlinedTextField(text, { text = it }, minLines = 2, maxLines = 6) },
                    confirmButton = { TextButton(onClick = {
                        pending = selected.copy(selection = selected.selection.copy(quote = text.trim()))
                        editingQuote = false
                    }) { Text("Done") } },
                    dismissButton = { TextButton(onClick = { editingQuote = false }) { Text("Cancel") } })
            }
        } else if (current != null) {
            Text(current.displayTitle, maxLines = 2, overflow = TextOverflow.Ellipsis,
                modifier = Modifier.padding(top = 5.dp), style = MaterialTheme.typography.bodySmall)
            FlowRow {
                TextButton(onClick = { open(current.id) }) { Text("Open note") }
                TextButton(onClick = { copy("PDF highlight", "[[" + requireNotNull(current.highlight).target(current.id) + "]]") }) {
                    Text("Copy link")
                }
                TextButton(onClick = { active = null }) { Text("Close") }
            }
        } else {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Label(if (supportsPdfSelection) "Double-tap a word or hold and drag to select."
                    else "Hold and drag to select an area.", Modifier.weight(1f))
                TextButton(onClick = { showIndex = true }, enabled = marks.isNotEmpty() && !action.busy) {
                    Text("Highlights · ${marks.size}")
                }
            }
        }
        if (showIndex) AlertDialog(onDismissRequest = { showIndex = false }, title = { Text("Highlights") },
            text = {
                LazyColumn {
                    items(marks, key = { it.id }) { mark ->
                        val number = requireNotNull(mark.highlight).page
                        Column(Modifier.fillMaxWidth().clickable { go(number, mark); showIndex = false }
                            .padding(vertical = 8.dp)) {
                            Label("Page $number")
                            Text(mark.displayTitle, maxLines = 3, overflow = TextOverflow.Ellipsis)
                        }
                    }
                }
            }, confirmButton = { TextButton(onClick = { showIndex = false }) { Text("Done") } })
        if (jump) {
            var input by remember { mutableStateOf("") }
            val number = input.toIntOrNull()?.takeIf { it in 1..count }
            AlertDialog(onDismissRequest = { jump = false }, title = { Text("Go to page") },
                text = { OutlinedTextField(input, { input = it }, singleLine = true, label = { Text("1 – $count") },
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number)) },
                confirmButton = { TextButton(onClick = { go(requireNotNull(number)); jump = false },
                    enabled = number != null) { Text("Go") } },
                dismissButton = { TextButton(onClick = { jump = false }) { Text("Cancel") } })
        }
    }
}
