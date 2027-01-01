package systems.thoughtfull.commonplace

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.text.TextRange
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.input.key.*
import androidx.compose.ui.platform.*
import androidx.compose.ui.semantics.*
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.*
import androidx.compose.ui.window.Popup
import androidx.compose.ui.window.PopupPositionProvider
import androidx.compose.ui.window.PopupProperties

internal data class LinkRequest(val start: Int, val source: String) {
    val query get() = if (source == "[[") "" else source.removeSurrounding("[[", "]]")
    companion object {
        fun from(value: TextFieldValue, token: String?): LinkRequest {
            val range = value.selection
            if (token == null) return LinkRequest(range.min, value.text.substring(range.min, range.max))
            val before = range.max - token.length
            val start = if (before >= 0 && value.text.startsWith(token, before)) before else (range.min - 2).coerceAtLeast(0)
            return LinkRequest(start, token)
        }
    }
}

internal class CaretPopup(private val caret: IntRect, private val margin: Int) : PopupPositionProvider {
    override fun calculatePosition(
        anchorBounds: IntRect, windowSize: IntSize, layoutDirection: LayoutDirection, popupContentSize: IntSize,
    ): IntOffset {
        val left = if (layoutDirection == LayoutDirection.Ltr) caret.left else caret.right - popupContentSize.width
        val x = anchorBounds.left + left
        val below = anchorBounds.top + caret.bottom + margin
        val above = anchorBounds.top + caret.top - popupContentSize.height - margin
        val bottom = windowSize.height - popupContentSize.height - margin
        val y = if (below <= bottom || above < margin && below < windowSize.height / 2) below else above
        return IntOffset(x.coerceIn(margin, (windowSize.width - popupContentSize.width - margin).coerceAtLeast(margin)),
            y.coerceIn(margin, bottom.coerceAtLeast(margin)))
    }
}

// -1 is the create row. A null list is a pending query, not an empty result.
internal fun linkSelection(query: String, hits: List<Note>?, choice: Int?): Int {
    if (hits == null) return 0
    if (query.isNotBlank() && (choice == -1 || hits.isEmpty())) return -1
    return choice?.takeIf { it in hits.indices } ?: 0
}

internal suspend fun Library.createLinkTarget(source: Note, query: String): Note {
    val title = query.trim()
    require(title.isNotEmpty()) { "Enter a title" }
    return create("memo", "# $title", space = source.space)
}

@Composable
internal fun LinkPopup(
    library: Library, status: Status, note: Note, request: LinkRequest, caret: IntRect,
    cancel: () -> Unit, choose: (Note) -> Unit,
) {
    val search = remember { FocusRequester() }
    var input by rememberSaveable(stateSaver = TextFieldValue.Saver) {
        val initial = request.query
        val start = if (request.source.startsWith("[[")) initial.length else 0
        mutableStateOf(TextFieldValue(initial, TextRange(start, initial.length)))
    }
    val query = input.text.trim()
    val create = rememberAction()
    var rows by remember(query, status.generation) { mutableStateOf<List<Note>?>(null) }
    var error by remember(query, status.generation) { mutableStateOf<String?>(null) }
    var submitted by remember(query) { mutableStateOf(false) }
    var choice by remember(query) { mutableStateOf<Int?>(null) }
    val selected = linkSelection(query, rows, choice)
    val busy = create.busy
    fun createTarget() {
        if (query.isNotEmpty() && !create.busy) {
            create { choose(library.createLinkTarget(note, query)) }
        }
    }
    fun dismiss() { if (!create.busy) cancel() }
    LaunchedEffect(query, status.generation) {
        try {
            if (query.isNotBlank()) delay(100)
            rows = library.list(text = query, linkPicker = true)
                .filterNot { it.id == note.id || it.trashed }.take(20)
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            error = e.message ?: "Search failed"
        }
    }
    // Enter before the search finishes applies only to this query. The
    // Create row comes first visually, but an existing match wins by default.
    LaunchedEffect(submitted, rows, error) {
        if (!submitted || create.busy) return@LaunchedEffect
        if (error != null) {
            submitted = false
            return@LaunchedEffect
        }
        val matches = rows ?: return@LaunchedEffect
        submitted = false
        if (selected == -1) createTarget() else matches.getOrNull(selected)?.let(choose)
    }
    val margin = with(LocalDensity.current) { 6.dp.roundToPx() }
    val window = LocalWindowInfo.current.containerSize
    val width = with(LocalDensity.current) { (window.width.toDp() - 20.dp).coerceIn(180.dp, 396.dp) }
    val height = with(LocalDensity.current) { (window.height.toDp() * 0.43f).coerceIn(156.dp, 362.dp) }
    val keyboard = LocalSoftwareKeyboardController.current
    Popup(
        popupPositionProvider = remember(caret, margin) { CaretPopup(caret, margin) },
        onDismissRequest = ::dismiss, properties = PopupProperties(focusable = true),
    ) {
        val scroll = rememberLazyListState()
        val first = if (query.isBlank()) 0 else -1
        val last = (rows?.size ?: 0) - 1
        val keys = Modifier.onPreviewKeyEvent { e ->
            if (e.type != KeyEventType.KeyDown) return@onPreviewKeyEvent false
            when (e.key) {
                Key.Escape -> dismiss()
                Key.Enter, Key.NumPadEnter -> if (!busy) submitted = true
                Key.DirectionUp, Key.DirectionDown -> if (first <= last && !busy) {
                    val step = if (e.key == Key.DirectionUp) -1 else 1
                    choice = (selected + step).coerceIn(first, last)
                }
                else -> return@onPreviewKeyEvent false
            }
            true
        }
        Surface(Modifier.width(width).heightIn(max = height).then(keys),
            shape = MaterialTheme.shapes.large, tonalElevation = 3.dp, shadowElevation = 7.dp) {
            Column(Modifier.padding(10.dp)) {
                OutlinedTextField(input, { input = it }, Modifier.fillMaxWidth().focusRequester(search),
                    singleLine = true, placeholder = { Text("Search by title or text") }, enabled = !busy,
                    keyboardOptions = KeyboardOptions(imeAction = ImeAction.Go),
                    keyboardActions = KeyboardActions(onGo = { submitted = true }))
                (error ?: create.error)?.let { Text(it, color = MaterialTheme.colorScheme.error) }
                if (rows == null && error == null || busy) LinearProgressIndicator(Modifier.fillMaxWidth())
                val hits = rows
                LazyColumn(state = scroll) {
                    if (query.isNotBlank()) item(key = "create") {
                        LinkRow("Create note “" + query + "”", null, selected == -1, !busy,
                            ::createTarget, status.spaceName(note.space))
                    }
                    if (hits != null) itemsIndexed(hits, key = { _, note -> note.id }) { index, note ->
                        LinkRow(note.displayTitle, note, selected == index, !busy, { choose(note) }, status.spaceName(note.space))
                    }
                }
            }
        }
        LaunchedEffect(Unit) {
            search.requestFocus()
            keyboard?.show()
        }
        LaunchedEffect(query, selected, rows) {
            if (selected in first..last) {
                val index = selected - first
                if (index == 0 || scroll.layoutInfo.visibleItemsInfo.none { it.index == index }) scroll.scrollToItem(index)
            }
        }
    }
}

@Composable
private fun LinkRow(
    title: String, note: Note?, active: Boolean, enabled: Boolean, choose: () -> Unit, space: String,
) {
    Row(Modifier.fillMaxWidth().background(if (active) MaterialTheme.colorScheme.secondaryContainer
        else androidx.compose.ui.graphics.Color.Transparent, MaterialTheme.shapes.medium)
        .semantics { selected = active }.clickable(enabled = enabled, onClick = choose).padding(10.dp),
        verticalAlignment = Alignment.CenterVertically) {
        Column(Modifier.weight(1f)) {
            Text(title, maxLines = 1, overflow = TextOverflow.Ellipsis,
                fontStyle = if (note?.archived == true) FontStyle.Italic else FontStyle.Normal,
                color = MaterialTheme.colorScheme.onSurface.copy(alpha = if (note?.archived == true) 0.6f else 1f))
            Label(space + if (note?.archived == true) "  ·  Archived" else "")
        }
        if (note != null) {
            Surface(shape = MaterialTheme.shapes.small, color = MaterialTheme.colorScheme.surfaceVariant) {
                Text(note.kind.caption(), Modifier.padding(horizontal = 6.dp, vertical = 2.dp),
                    style = MaterialTheme.typography.labelSmall)
            }
            if (note.series != null || note.kind == "series") {
                Text("↻", Modifier.padding(start = 6.dp).semantics { contentDescription = "Recurring task" })
            }
        }
    }
}
