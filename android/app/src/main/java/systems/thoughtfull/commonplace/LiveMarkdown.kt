package systems.thoughtfull.commonplace

import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.scrollBy
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.waitForUpOrCancellation
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.relocation.BringIntoViewRequester
import androidx.compose.foundation.relocation.bringIntoViewRequester
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntRect
import androidx.compose.ui.unit.roundToIntRect
import kotlin.math.roundToInt
import kotlinx.coroutines.delay
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.input.key.*
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.PointerType
import androidx.compose.ui.input.pointer.isCtrlPressed
import androidx.compose.ui.input.pointer.isMetaPressed
import androidx.compose.ui.input.pointer.isPrimaryPressed
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.*
import androidx.compose.ui.text.font.*
import androidx.compose.ui.text.input.*
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.style.TextIndent
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import systems.thoughtfull.commonplace.core.*

internal fun Look.span(colors: ColorScheme): SpanStyle = when (this) {
    is Look.Heading -> SpanStyle(fontWeight = FontWeight.Bold, fontSize = when (v1.toInt()) {
        1 -> 1.55.em
        2 -> 1.35.em
        else -> 1.15.em
    })
    Look.Emphasis -> SpanStyle(fontStyle = FontStyle.Italic)
    Look.Strong -> SpanStyle(fontWeight = FontWeight.Bold)
    Look.Strikethrough -> SpanStyle(textDecoration = TextDecoration.LineThrough)
    Look.Completed -> SpanStyle(color = colors.onSurfaceVariant, textDecoration = TextDecoration.LineThrough)
    Look.Underline -> SpanStyle(textDecoration = TextDecoration.Underline)
    Look.Highlight -> SpanStyle(background = colors.tertiaryContainer, color = colors.onTertiaryContainer)
    Look.Code -> SpanStyle(fontFamily = FontFamily.Monospace, background = colors.surfaceVariant)
    Look.Monospace -> SpanStyle(fontFamily = FontFamily.Monospace)
    Look.Link -> SpanStyle(color = colors.primary, textDecoration = TextDecoration.Underline)
    Look.Quote -> SpanStyle(color = colors.onSurfaceVariant, fontStyle = FontStyle.Italic)
    Look.Syntax -> SpanStyle(color = colors.onSurface.copy(alpha = 0.55f))
    Look.Error -> SpanStyle(color = colors.error)
}

// Compose works in UTF-16. Keep both maps monotone through hidden punctuation, emoji and
// titles longer than their source. Each hit inside a generated title still identifies its link.
internal fun WritingView.render(
    source: String,
    colors: ColorScheme,
    tableLines: Map<Int, Int> = emptyMap(),
    previews: List<LivePreview> = emptyList(),
    blankWidth: Float = 1f,
    lineHeight: Int = 1,
    workTitle: Boolean = false,
    prefixWidthEm: (AnnotatedString) -> Float,
): TransformedText {
    val forward = IntArray(source.length + 1)
    // Primitive arrays keep touch offsets cheap without boxing every UTF-16
    // unit. A note with projected labels may expand beyond its source length.
    var backward = IntArray(source.length + 1)
    var mapped = 0
    fun map(at: Int) {
        if (mapped == backward.size) backward = backward.copyOf(mapped + mapped / 2 + 16)
        backward[mapped++] = at
    }
    val content = AnnotatedString.Builder()
    var at = 0
    fun append(end: Int) {
        val base = content.length
        for (i in at until end) {
            forward[i] = base + i - at
            map(i)
        }
        if (end > at) content.append(source, at, end)
        at = end
    }
    val grids = tables.associateBy { it.start }
    val slots = previews.associateBy { it.source.start }
    val edits = if (tables.isEmpty() && previews.isEmpty()) changes else {
        val gridsOnly = tables.map { table ->
            val count = tableLines[table.start] ?: 2
            Substitution(table.start, table.end, "\n".repeat(count - 1) + "\u200b", emptyList(), false)
        }
        val pictures = previews.map { preview ->
            val item = preview.source
            val literal = if (preview.showSource) source.substring(item.start, item.end) else ""
            val label = preview.label(literal)
            Substitution(item.start, item.end, label, emptyList(), false)
        }
        (changes.filterNot { edit ->
            previews.any { it.source.start < edit.end && edit.start < it.source.end }
        } + gridsOnly + pictures).sortedBy { it.start }
    }
    for (change in edits) {
        if (change.start < at || change.end > source.length || change.end <= change.start) continue
        append(change.start)
        val base = content.length
        val count = change.end - at
        val grid = grids[at]
        val preview = slots[at]
        val drawing = preview?.source
        val expanded = preview?.showSource == true
        val before = preview?.sourceOffset ?: 0
        for (i in 0 until count) {
            forward[at + i] = base + if (expanded) before + i else (i.toLong() * change.label.length / count).toInt()
        }
        for (i in change.label.indices) {
            // Movement through a preview enters the nearest editable source line.
            map(when {
                expanded -> at + (i - before).coerceIn(0, count)
                drawing != null -> if (i < change.label.length / 2 || preview?.inline == true) drawing.cursor else drawing.lastLine
                grid != null -> if (i < change.label.length / 2) grid.cursor else grid.lastLine
                else -> at + (i.toLong() * count / change.label.length).toInt()
            })
        }
        content.append(change.label)
        if (preview != null && preview.inline) {
            content.addStyle(preview.shape(blankWidth, lineHeight), base, base + 1)
            if (preview.editingImage) {
                content.addStyle(SpanStyle(fontFamily = FontFamily.Monospace, color = colors.onSurfaceVariant),
                    base + before, base + before + count)
                if (preview.extra > 0) content.addStyle(SpanStyle(
                    color = Color.Transparent,
                    textGeometricTransform = androidx.compose.ui.text.style.TextGeometricTransform(scaleX = preview.extra / blankWidth),
                ), content.length - 1, content.length)
            }
        }
        for (run in change.styles) content.addStyle(run.look.span(colors), base + run.start, base + run.end)
        if (change.task) {
            content.addStyle(SpanStyle(color = colors.primary, fontSize = 1.2.em), base, content.length)
            content.addStringAnnotation("task", at.toString(), base, content.length)
        }
        at = change.end
    }
    append(source.length)
    forward[at] = content.length
    map(at)
    for (run in styles) {
        val start = forward[run.start]
        val end = forward[run.end]
        if (start < end) {
            content.addStyle(run.look.span(colors), start, end)
            if (run.look == Look.Link) content.addStringAnnotation("link", run.start.toString(), start, end)
        }
    }
    if (workTitle) {
        val end = forward[source.indexOf('\n').let { if (it < 0) source.length else it }]
        if (end > 0) content.addStyle(Look.Heading(1u).span(colors), 0, end)
    }
    if (indents.any { it.prefixEnd > it.start || it.padding > 0 || it.depth > 0 }) {
        // Measure the visible marker with the same spans as the field. A checkbox,
        // for example, can be a different width from both its source and a bullet.
        val styled = content.toAnnotatedString()
        for (line in indents) {
            if (line.prefixEnd == line.start && line.padding == 0 && line.depth == 0) continue
            val start = forward[line.start]
            val end = forward[line.end]
            if (start >= end) continue
            val prefix = forward[line.prefixEnd]
            val hanging = if (prefix > start) prefixWidthEm(styled.subSequence(start, prefix)) else 0f
            val left = line.padding * 0.6f + line.depth * 1.25f
            content.addStyle(ParagraphStyle(textIndent = TextIndent(left.em, (left + hanging).em)), start, end)
        }
    }
    return TransformedText(content.toAnnotatedString(), SourceOffsets(forward, backward, mapped))
}

internal fun WritingResult.field() = TextFieldValue(source, TextRange(anchor, head))
internal fun WritingSelection.field(source: String) = TextFieldValue(source, TextRange(anchor, head))

// Prefer the selection when a character repeats its neighbor. Autocorrect can also replace
// an earlier word or an entire composing span.
internal fun WritingSession.accept(before: TextFieldValue, next: TextFieldValue): WritingResult {
    val old = before.text
    val new = next.text
    val a = before.selection.min
    val b = before.selection.max
    val inserted = new.length - old.length + b - a
    val typing = inserted >= 0 && new.regionMatches(0, old, 0, a) &&
        new.regionMatches(a + inserted, old, b, old.length - b)
    if (typing && next.composition == null) {
        val typed = new.substring(a, a + inserted)
        // Some keyboards commit the previous word and send its punctuation
        // together. Only the new delimiter is structural, never the preedit.
        if (before.composition == null || typed == "\n" || typed == "[" || typed == "[[") {
            return input(a, b, typed, true)
        }
    }
    var start = 0
    while (start < minOf(old.length, new.length) && old[start] == new[start]) start++
    if (start in old.indices && old[start].isLowSurrogate()) start--
    var end = old.length
    var limit = new.length
    while (end > start && limit > start && old[end - 1] == new[limit - 1]) {
        end--
        limit--
    }
    if (end in old.indices && old[end].isLowSurrogate()) {
        end++
        limit++
    }
    val replacement = new.substring(start, limit)
    if (before.composition != null && next.composition == null && next.selection.collapsed &&
        next.selection.end == limit && end == before.selection.end && replacement.endsWith('\n') &&
        replacement.count { it == '\n' } == 1 && '\n' !in old.substring(start, end)
    ) {
        // Autocorrect and Enter can arrive in a single replacement. Commit
        // the correction literally, then run the normal list/quote command.
        val corrected = input(start, end, replacement.dropLast(1), false)
        return input(corrected.head, corrected.head, "\n", true)
    }
    return input(start, end, replacement, false)
}

// GTK extends from the stationary end. Android allows dragging either
// handle, and the range must retain the direction originally supplied by the IME.
internal fun WritingSession.adjustHandles(previous: TextRange, next: TextRange): TextRange? {
    if (next.collapsed || previous == next) return null
    return when {
        next.start == previous.start -> dragSelection(next.start, next.end)?.let { TextRange(it.anchor, it.head) }
        next.end == previous.end -> dragSelection(next.end, next.start)?.let { TextRange(it.head, it.anchor) }
        else -> null
    }
}

private val navigationKeys = setOf(
    WritingKey.LEFT, WritingKey.RIGHT, WritingKey.WORD_LEFT, WritingKey.WORD_RIGHT,
    WritingKey.START, WritingKey.END,
)

internal fun TransformedText.rowEdge(layout: TextLayoutResult, head: Int, end: Boolean): Int {
    val row = layout.getLineForOffset(offsetMapping.originalToTransformed(head))
    val edge = if (end) layout.getLineEnd(row, visibleEnd = true) else layout.getLineStart(row)
    return offsetMapping.transformedToOriginal(edge)
}

// The same preferred x survives short lines and repeated Shift+Down. A
// collapsed table or drawing has only one editable entry point on each side.
internal fun TransformedText.verticalTarget(
    layout: TextLayoutResult, head: Int, preferred: Double?, down: Boolean, count: Int,
    grids: List<LiveTable>, previews: List<LivePreview>,
): Pair<Int, Double> {
    fun shown(at: Int) = offsetMapping.originalToTransformed(at)
    fun line(at: Int) = layout.getLineForOffset(shown(at))
    val x = preferred ?: layout.getCursorRect(shown(head)).left.toDouble()
    var row = line(head) + if (down) count else -count
    // Skip the non-editable ribbon in both directions.
    if (row in 0 until layout.lineCount) {
        val start = layout.getLineStart(row)
        val actual = line(offsetMapping.transformedToOriginal(start))
        if (actual > row) {
            if (down) row = actual
            else while (row >= 0 && line(offsetMapping.transformedToOriginal(layout.getLineStart(row))) == actual) row--
        }
    }
    if (row < 0) return 0 to x
    if (row >= layout.lineCount) return offsetMapping.transformedToOriginal(text.length) to x
    for (grid in grids) {
        val first = line(grid.source.start)
        if (row in first until first + grid.lines)
            return (if (down) grid.source.cursor else grid.source.lastLine) to x
    }
    for (preview in previews) {
        val item = preview.source
        if (!item.block || item.revealed) continue
        val first = line(item.start) + if (preview.startsOnNewLine) 1 else 0
        if (row in first until first + preview.lines)
            return (if (down) item.cursor else item.lastLine) to x
    }
    val y = (layout.getLineTop(row) + layout.getLineBottom(row)) / 2
    val offset = layout.getOffsetForPosition(androidx.compose.ui.geometry.Offset(x.toFloat(), y))
    val edge = offset.coerceIn(layout.getLineStart(row), layout.getLineEnd(row, visibleEnd = true))
    return offsetMapping.transformedToOriginal(edge) to x
}

// The work controls occupy display space only. Always derive the gap from the
// original projection. Reusing a previously padded paragraph would move every
// list row down another ribbon height on each keystroke.
internal fun TransformedText.withWorkGap(source: String, rows: Int): TransformedText {
    val end = taskBodyStart(source)
    if (rows <= 0 || end == source.length) return this
    val at = offsetMapping.originalToTransformed(end + 1)
    if (at == 0 || text[at - 1] != '\n') return this
    val displayed = buildAnnotatedString {
        append(text.subSequence(0, at))
        append("\n".repeat(rows))
        append(text.subSequence(at, text.length))
    }
    val mapping = offsetMapping
    return TransformedText(displayed, object : OffsetMapping {
        override fun originalToTransformed(offset: Int): Int {
            val shown = mapping.originalToTransformed(offset)
            return if (shown < at) shown else shown + rows
        }

        override fun transformedToOriginal(offset: Int): Int =
            mapping.transformedToOriginal(offset - (offset - at).coerceIn(0, rows))
    })
}

// Keyboard and touch commands use the same session, including in an inline
// task. The tool strip stays within reach when the note is several screens tall.
internal class MarkdownField(
    val document: EditorDraft, val session: WritingSession, val spellingState: State<Spelling>, val locked: Boolean,
) {
    val spelling by spellingState
    val focus = FocusRequester()
    var focused by mutableStateOf(false)
    var link by mutableStateOf<LinkRequest?>(null)

    fun pick(token: String? = null) {
        link = LinkRequest.from(document.value, token)
    }

    fun apply(result: WritingResult) {
        document.value = result.field()
        result.picker?.let(::pick)
    }

    fun key(action: WritingKey, extend: Boolean = false, at: Int = -1): Boolean {
        if (locked && action !in navigationKeys) return false
        if (action in navigationKeys) {
            val selection = session.navigate(action, extend) ?: return false
            document.value = selection.field(document.value.text)
            return true
        }
        val response = session.command(action, extend, at, "", "") ?: return false
        apply(response)
        return true
    }
}

@Composable
internal fun rememberMarkdownField(
    document: EditorDraft, library: Library, generation: Long, note: Note,
): MarkdownField {
    val session = rememberWritingSession(document)
    val spelling = rememberUpdatedState(rememberSpelling(library, note, document.value, generation, note.trashed))
    return remember(session, note.trashed) { MarkdownField(document, session, spelling, note.trashed) }
}

@Composable
internal fun LiveMarkdown(
    field: MarkdownField,
    library: Library,
    status: Status,
    note: Note,
    pageScroll: LazyListState,
    follow: (String) -> Unit,
    controls: (@Composable (Boolean, () -> Unit) -> Unit)? = null,
    closeInline: (() -> Unit)? = null,
    workDetails: (() -> Unit)? = null,
) {
    val session = field.session
    val value = field.document.value
    val generation = status.generation
    val locked = field.locked
    val spelling = field.spelling
    var focused by field::focused
    DisposableEffect(field) {
        onDispose { field.focused = false; field.link = null }
    }
    var titles by remember(session) { mutableStateOf(emptyMap<String, Note>()) }
    LaunchedEffect(session, value.text, generation) {
        if (!value.text.contains("[[") && !value.text.contains("commonplace:note/")) {
            titles = emptyMap()
        } else {
            delay(120)
            val ids = session.targets()
            titles = library.resolve(ids).filterValues { !it.trashed }
        }
    }
    var layout by remember(session) { mutableStateOf<TextLayoutResult?>(null) }
    val context = androidx.compose.ui.platform.LocalContext.current
    val colors = MaterialTheme.colorScheme
    val titled = remember(session, titles) {
        session.titles(titles.mapValues { it.value.body.substringBefore('\n') },
            titles.values.filter { it.archived }.map { it.id })
        session
    }
    val style = MaterialTheme.typography.bodyLarge.copy(color = colors.onSurface, fontFamily = FontFamily.Serif)
    val measurer = rememberTextMeasurer()
    val pad = with(LocalDensity.current) { 6.dp.roundToPx() }
    val emPx = with(LocalDensity.current) { style.fontSize.toPx() }
    val focus = field.focus
    val reveal = remember { BringIntoViewRequester() }
    val keyboard = LocalSoftwareKeyboardController.current
    var resources by remember(session) { mutableIntStateOf(0) }
    val projection = remember(titled, titles, resources, colors, style, note.work) { MarkdownProjection(titled) }
    val display = remember(projection, value.text, value.selection, focused, locked) {
        projection.show(value.selection, focused && !locked, value.text)
    }
    val assets = rememberLiveAssets(session, library, display, titles, generation) { resources++ }
    val density = LocalDensity.current.density
    val open by rememberUpdatedState(follow)
    fun update(next: TextFieldValue) { field.document.value = next }
    fun apply(result: WritingResult) = field.apply(result)
    fun key(action: WritingKey, extend: Boolean = false, at: Int = -1) = field.key(action, extend, at)
    fun next(input: TextFieldValue) {
        // An IME can deliver several changes before Compose draws the next frame.
        // Diff each against the last accepted edit, just like the native session.
        val current = field.document.value
        if (input.text == current.text) {
            val selection = input.selection
            if (current.composition != null && input.composition == null && selection.collapsed &&
                selection == current.selection && selection.end >= 2 && current.composition?.end == selection.end &&
                input.text.startsWith("[[", selection.end - 2)
            ) {
                // finishComposingText can commit both brackets with no text delta.
                update(input)
                field.pick("[[")
                return
            }
            if (input.composition == null && current.composition == null && !selection.collapsed) {
                session.adjustHandles(current.selection, selection)?.let {
                    update(input.copy(selection = it))
                    return
                }
            }
            update(input)
            return
        }
        if (locked) return
        val result = session.accept(current, input)
        if (input.text == result.source) {
            update(input)
            result.picker?.let(field::pick)
        } else apply(result)
    }
    val clipboard = rememberEditorClipboard(session, value, library, note, locked, ::apply)
    val offer = controls != null && offerNotes(value, focused)
    var controlsHeight by remember { mutableIntStateOf(0) }
    BoxWithConstraints(Modifier.fillMaxWidth().classicPanel().padding(horizontal = 16.dp, vertical = 12.dp)) {
        val width = constraints.maxWidth
        val blank = remember(style, measurer) { measurer.measure(AnnotatedString(" "), style) }
        val lineHeight = blank.size.height.coerceAtLeast(1)
        val insets = remember(display.drawings, display.tables, display.indents, display.changes, emPx, style, measurer) {
            display.previewInsets(emPx) { measurer.measure(AnnotatedString(it), style, softWrap = false).size.width }
        }
        val previews = remember(display.drawings, assets, width, style, colors, measurer, density, insets) {
            measurePreviews(display.drawings, assets, width, emPx, density, lineHeight, measurer, style, colors,
                value.text, insets, blank.firstBaseline)
        }
        val tablePictures = remember(session) { TablePictures() }
        val grids = remember(tablePictures, display.tables, width, style, measurer, pad, assets, colors, insets) {
            val pictures = tablePictures.resolve(display.tables, assets)
            display.tables.map { table ->
                LiveTable(table, width, pad, lineHeight, style, measurer, pictures,
                    emPx, density, colors, insets[table.start] ?: 0)
            }
        }
        val workTitle = note.kind == "task" || note.kind == "project"
        val rawView = remember(display, grids, previews, value.text, colors, style, measurer, emPx, blank, lineHeight, workTitle) {
            projection.layout(value.text, workTitle) {
                display.render(value.text, colors, grids.associate { it.source.start to it.lines },
                    previews, blank.getHorizontalPosition(1, true).coerceAtLeast(1f), lineHeight, workTitle) { prefix ->
                    val row = measurer.measure(prefix, style = style, softWrap = false)
                    row.getHorizontalPosition(prefix.length, usePrimaryDirection = true) / emPx
                }
            }
        }
        val gap = if (controls == null) 0 else (controlsHeight + lineHeight - 1) / lineHeight
        val view = remember(rawView, value.text, gap) { rawView.withWorkGap(value.text, gap) }
        val full = remember(view, spelling.marks, colors.error) { view.underline(spelling.marks, colors.error) }
        val paragraphs = rememberParagraphs(full.text, measurer, style, width)
        val viewport = paragraphs.window(pageScroll, note.id)
        // CursorAnchorInfo asks for the bounding box of *every* composing
        // character. Never collapse an active IME span into a padding edge.
        val composing = value.composition
        val activeWindow = if (composing == null || viewport == null || paragraphs == null) viewport else {
            val start = full.offsetMapping.originalToTransformed(composing.min)
            val end = full.offsetMapping.originalToTransformed(composing.max)
            if (start >= viewport.start && end <= viewport.end) viewport
            else paragraphs.visible(paragraphs.topOf(start), paragraphs.topOf(end) + 1)
        }
        // Keep a tall rendered object whole: cropping through its spacer
        // rows would change both its painted origin and the tap target.
        val window = remember(activeWindow, full, paragraphs, grids, previews) {
            if (activeWindow == null || paragraphs == null || (grids.isEmpty() && previews.isEmpty())) activeWindow
            else {
                var start = activeWindow.start
                var end = activeWindow.end
                fun include(from: Int, to: Int) {
                    val first = full.offsetMapping.originalToTransformed(from)
                    val last = full.offsetMapping.originalToTransformed(to)
                    if (first <= end && last > start) {
                        start = minOf(start, first)
                        end = maxOf(end, last)
                    }
                }
                for (grid in grids) include(grid.source.start, grid.source.end)
                for (preview in previews) include(preview.source.start, preview.source.end)
                if (start == activeWindow.start && end == activeWindow.end) activeWindow
                else paragraphs.visible(paragraphs.topOf(start), paragraphs.topOf(end) + 1)
            }
        }
        val marked = remember(full, window) { window?.crop(full) ?: full }
        val leading = window?.top ?: 0
        val trailing = window?.bottom ?: 0
        val pixels = LocalDensity.current
        fun visible(source: Int) = window == null || full.offsetMapping.originalToTransformed(source) in window.start..window.end
        val visibleGrids = remember(grids, window, full) { grids.filter { visible(it.source.start) } }
        val visiblePreviews = remember(previews, window, full) { previews.filter { visible(it.source.start) } }
        val decorations = remember(display.indents, full, window) {
            display.indents.filter { (it.depth > 0 || it.shaded) && visible(it.start) }
        }
        val latest by rememberUpdatedState(marked)
        val currentGrids by rememberUpdatedState(visibleGrids)
        val latestPreviews by rememberUpdatedState(visiblePreviews)
        // A late image or diagram must not move the line held at the top of
        // the viewport. Only the item crossing that edge can move the page.
        val prior = remember(session, value.text, window?.start) { arrayOfNulls<Pair<TextLayoutResult, TransformedText>>(1) }
        val result = layout?.takeIf { it.layoutInput.text == marked.text }
        val cursor = result?.takeIf { visible(value.selection.end) }
            ?.getCursorRect(marked.offsetMapping.originalToTransformed(value.selection.end))
        // A jump (search, Ctrl+End, Undo) may land outside the shaped text.
        // Manual scrolling must never chase a stationary selection.
        LaunchedEffect(value.selection, focused, value.text) {
            if (focused && paragraphs != null && viewport != null &&
                full.offsetMapping.originalToTransformed(value.selection.end) !in viewport.start..viewport.end) {
                val info = pageScroll.layoutInfo
                val item = info.visibleItemsInfo.firstOrNull { it.key == note.id || it.key == "editor/" + note.id }
                if (item != null) {
                    val y = paragraphs.topOf(full.offsetMapping.originalToTransformed(value.selection.end))
                    pageScroll.scrollBy((y + item.offset - info.viewportStartOffset).toFloat())
                }
            }
        }
        val separator = taskBodyStart(value.text)
        val top = if (leading > 0) -controlsHeight else result?.let {
            val titleEnd = marked.offsetMapping.originalToTransformed(separator)
            it.getLineBottom(it.getLineForOffset(titleEnd)).roundToInt()
        } ?: lineHeight
        val height = if (controls != null) with(LocalDensity.current) { (top + controlsHeight).toDp() } else 96.dp
        LaunchedEffect(focused, cursor, field.link) {
            if (focused && cursor != null && field.link == null) {
                reveal.bringIntoView(cursor.inflate(lineHeight * 0.65f))
            }
        }
        CompositionLocalProvider(androidx.compose.ui.platform.LocalTextToolbar provides clipboard) {
            BasicTextField(
                value, ::next,
                Modifier.fillMaxWidth()
                    .padding(top = with(pixels) { leading.toDp() }, bottom = with(pixels) { trailing.toDp() })
                    .heightIn(min = height)
                    .bringIntoViewRequester(reveal)
                    .focusRequester(focus)
                    .onFocusChanged { focused = it.isFocused }
                    .drawWithContent {
                        val result = layout?.takeIf { it.layoutInput.text == marked.text }
                        if (result != null) paintParagraphs(decorations, result, marked, colors, emPx)
                        drawContent()
                        if (result != null) {
                            for (grid in visibleGrids) grid.paint(this, colors, grid.top(result, marked))
                            for (preview in visiblePreviews) {
                                val bounds = preview.bounds(result, marked)
                                preview.paint(this, bounds, colors)
                                if (value.selection.coversPreview(preview.source.start, preview.source.end)) {
                                    drawRect(colors.primary.copy(alpha = .28f), bounds.topLeft, bounds.size)
                                }
                            }
                        }
                    }
                    .pointerInput(session, locked) {
                        var lastClick = 0L
                        var clicks = 0
                        var lastPosition = androidx.compose.ui.geometry.Offset.Zero
                        awaitEachGesture {
                            val down = awaitFirstDown(pass = PointerEventPass.Initial)
                            val result = layout ?: return@awaitEachGesture
                            val text = result.layoutInput.text
                            if (text != latest.text) return@awaitEachGesture
                            if (down.type == PointerType.Mouse && currentEvent.buttons.isPrimaryPressed) {
                                val modifiers = currentEvent.keyboardModifiers
                                val offset = result.getOffsetForPosition(down.position)
                                val origin = latest.offsetMapping.transformedToOriginal(offset)
                                if (!locked && (modifiers.isCtrlPressed || modifiers.isMetaPressed) &&
                                    session.linkAt(origin) != null) {
                                    down.consume()
                                    focus.requestFocus()
                                    update(field.document.value.copy(selection = TextRange(origin), composition = null))
                                    return@awaitEachGesture
                                }
                                val repeat = down.uptimeMillis - lastClick <= viewConfiguration.doubleTapTimeoutMillis &&
                                    (down.position - lastPosition).getDistance() < viewConfiguration.touchSlop
                                clicks = if (repeat) clicks % 3 + 1 else 1
                                lastClick = down.uptimeMillis
                                lastPosition = down.position
                                if (!locked && clicks > 1 && latestPreviews.none { it.bounds(result, latest).contains(down.position) } &&
                                    currentGrids.none { it.hit(down.position, it.top(result, latest)) != null } &&
                                    text.getStringAnnotations("task", offset, offset + 1).isEmpty() &&
                                    text.getStringAnnotations("link", offset, offset + 1).isEmpty()) {
                                    // Keep the press-time geometry when crossing hidden syntax.
                                    val mapping = latest.offsetMapping
                                    fun extend(to: Int) {
                                        val range = session.selectRun(origin, to, clicks == 3)
                                        update(range.field(field.document.value.text))
                                    }
                                    down.consume()
                                    focus.requestFocus()
                                    extend(origin)
                                    while (true) {
                                        val event = awaitPointerEvent(PointerEventPass.Initial)
                                        val point = event.changes.firstOrNull { it.id == down.id } ?: break
                                        point.consume()
                                        if (!point.pressed) break
                                        extend(mapping.transformedToOriginal(result.getOffsetForPosition(point.position)))
                                    }
                                    return@awaitEachGesture
                                }
                            }
                            for (preview in latestPreviews) {
                                val bounds = preview.bounds(result, latest)
                                if (!bounds.contains(down.position)) continue
                                val up = withTimeoutOrNull(viewConfiguration.longPressTimeoutMillis) {
                                    waitForUpOrCancellation(pass = PointerEventPass.Initial)
                                } ?: return@awaitEachGesture
                                up.consume()
                                val id = preview.imageId
                                when {
                                    id != null && (locked || preview.asset.image == null || preview.source.revealed) -> open(id)
                                    !locked -> {
                                        val at = preview.source.cursor
                                        focus.requestFocus()
                                        update(field.document.value.copy(selection = TextRange(at), composition = null))
                                        keyboard?.show()
                                    }
                                }
                                return@awaitEachGesture
                            }
                            if (!locked) for (grid in currentGrids) {
                                val cell = grid.hit(down.position, grid.top(result, latest)) ?: continue
                                val up = waitForUpOrCancellation(pass = PointerEventPass.Initial)
                                    ?: return@awaitEachGesture
                                session.selectCell(grid.source.start, cell.path)?.let {
                                    up.consume()
                                    focus.requestFocus()
                                    apply(it)
                                    keyboard?.show()
                                }
                                return@awaitEachGesture
                            }
                            val edge = result.getOffsetForPosition(down.position)
                            val hit = listOf(edge, edge - 1).firstOrNull {
                                it in text.indices && result.getBoundingBox(it).contains(down.position)
                            } ?: return@awaitEachGesture
                            val task = text.getStringAnnotations("task", hit, hit + 1).firstOrNull()?.item
                            val link = text.getStringAnnotations("link", hit, hit + 1).firstOrNull()?.item
                            if (task == null && link == null) return@awaitEachGesture
                            // Allow a long press to reach native selection handles for source editing.
                            val up = withTimeoutOrNull(viewConfiguration.longPressTimeoutMillis) {
                                waitForUpOrCancellation(pass = PointerEventPass.Initial)
                            } ?: return@awaitEachGesture
                            if (task != null && key(WritingKey.TOGGLE, at = task.toInt())) up.consume()
                            else if (link != null) session.linkAt(link.toInt())?.let {
                                up.consume()
                                open(it)
                            }
                        }
                    }
                    .onPreviewKeyEvent { e ->
                        if (e.type != KeyEventType.KeyDown || value.composition != null) return@onPreviewKeyEvent false
                        if (e.key == Key.Escape && closeInline != null && field.link == null) {
                            closeInline()
                            return@onPreviewKeyEvent true
                        }
                        val ctrl = e.isCtrlPressed || e.isMetaPressed
                        when {
                            ctrl && e.key == Key.C || ctrl && e.key == Key.Insert -> return@onPreviewKeyEvent clipboard.copy(false)
                            ctrl && e.key == Key.X || e.isShiftPressed && e.key == Key.Delete -> return@onPreviewKeyEvent clipboard.copy(true)
                            ctrl && e.key == Key.V || e.isShiftPressed && e.key == Key.Insert -> return@onPreviewKeyEvent clipboard.paste()
                        }
                        if (e.isAltPressed && (ctrl || e.isShiftPressed)) return@onPreviewKeyEvent false
                        val cmd = when {
                            ctrl && e.key == Key.D && !locked && workDetails != null -> {
                                workDetails()
                                return@onPreviewKeyEvent true
                            }
                            ctrl && e.key == Key.K && !locked -> {
                                field.pick()
                                return@onPreviewKeyEvent true
                            }
                            ctrl && e.key == Key.O -> {
                                session.linkAt(value.selection.end)?.let(open) ?: return@onPreviewKeyEvent false
                                return@onPreviewKeyEvent true
                            }
                            ctrl && e.key == Key.Z -> if (e.isShiftPressed) WritingKey.REDO else WritingKey.UNDO
                            ctrl && e.key == Key.Y -> WritingKey.REDO
                            ctrl && e.key == Key.Enter -> if (e.isShiftPressed) WritingKey.MOVE_UP else WritingKey.MOVE_DOWN
                            e.isAltPressed && e.key == Key.DirectionUp -> WritingKey.MOVE_UP
                            e.isAltPressed && e.key == Key.DirectionDown -> WritingKey.MOVE_DOWN
                            ctrl && e.key == Key.DirectionLeft -> WritingKey.WORD_LEFT
                            ctrl && e.key == Key.DirectionRight -> WritingKey.WORD_RIGHT
                            ctrl && e.key == Key.Backspace -> WritingKey.DELETE_WORD_LEFT
                            ctrl && e.key == Key.Delete -> WritingKey.DELETE_WORD_RIGHT
                            ctrl && e.key == Key.MoveHome -> WritingKey.START
                            ctrl && e.key == Key.MoveEnd -> WritingKey.END
                            ctrl || e.isAltPressed -> return@onPreviewKeyEvent false
                            e.key == Key.MoveHome || e.key == Key.MoveEnd -> {
                                val result = layout ?: return@onPreviewKeyEvent false
                                if (result.layoutInput.text != marked.text) return@onPreviewKeyEvent false
                                val offset = marked.rowEdge(result, value.selection.end, e.key == Key.MoveEnd)
                                val anchor = if (e.isShiftPressed) value.selection.start else offset
                                update(value.copy(selection = TextRange(anchor, offset)))
                                return@onPreviewKeyEvent true
                            }
                            e.key == Key.DirectionDown || e.key == Key.DirectionUp ||
                                e.key == Key.PageDown || e.key == Key.PageUp -> {
                                val result = layout ?: return@onPreviewKeyEvent false
                                if (result.layoutInput.text != marked.text || locked) return@onPreviewKeyEvent false
                                val head = value.selection.end
                                val down = e.key == Key.DirectionDown || e.key == Key.PageDown
                                val page = e.key == Key.PageDown || e.key == Key.PageUp
                                val count = if (page) (pageScroll.layoutInfo.viewportSize.height / lineHeight - 1).coerceAtLeast(1) else 1
                                val (to, goal) = marked.verticalTarget(result, head, session.verticalGoal(),
                                    down, count, visibleGrids, visiblePreviews)
                                update(session.verticalMove(to, goal, e.isShiftPressed).field(value.text))
                                return@onPreviewKeyEvent true
                            }
                            e.key == Key.Tab -> if (e.isShiftPressed) WritingKey.OUTDENT else WritingKey.INDENT
                            e.key == Key.Enter -> if (e.isShiftPressed) WritingKey.CONTINUE else WritingKey.ENTER
                            e.key == Key.Backspace -> WritingKey.BACKSPACE
                            e.key == Key.Delete -> WritingKey.FORWARD_DELETE
                            e.key == Key.DirectionLeft -> WritingKey.LEFT
                            e.key == Key.DirectionRight -> WritingKey.RIGHT
                            else -> return@onPreviewKeyEvent false
                        }
                        key(cmd, e.isShiftPressed)
                    },
                readOnly = locked,
                textStyle = style,
                visualTransformation = remember(marked) { VisualTransformation { raw ->
                    if (raw.text == value.text) marked else TransformedText(raw, OffsetMapping.Identity)
                } },
                onTextLayout = { measured ->
                    val old = prior[0]
                    if (measured.layoutInput.text == marked.text) {
                        if (old != null && old.first.layoutInput.text != marked.text && !pageScroll.isScrollInProgress &&
                            (display.drawings.isNotEmpty() || previews.isNotEmpty() || grids.isNotEmpty())) {
                            val info = pageScroll.layoutInfo
                            val item = info.visibleItemsInfo.firstOrNull {
                                it.key == note.id || it.key == "editor/" + note.id
                            }
                            if (item != null && item.offset + leading < info.viewportStartOffset) {
                                val row = old.first.getLineForVerticalPosition((info.viewportStartOffset - item.offset - leading).toFloat())
                                val anchor = if (focused) value.selection.end else
                                    old.second.offsetMapping.transformedToOriginal(old.first.getLineStart(row))
                                val delta = previewScrollDelta(old.first, old.second, measured, marked, anchor)
                                if (delta != 0) pageScroll.dispatchRawDelta(delta.toFloat())
                            }
                        }
                        prior[0] = measured to marked
                    }
                    layout = measured
                },
                cursorBrush = SolidColor(colors.primary),
            )
        }
        if (value.text.isEmpty() && !focused) {
            Text(if (note.work) "Title" else "Start writing…", color = colors.onSurfaceVariant)
        }
        if (controls != null && leading == 0) {
            Box(Modifier.fillMaxWidth().offset { IntOffset(0, top) }.onSizeChanged { controlsHeight = it.height }) {
                controls(offer) {
                    update(session.startNotes(field.document.value))
                    focus.requestFocus()
                    keyboard?.show()
                }
            }
        }
        field.link?.let { request ->
            fun restore() {
                field.link = null
                focus.requestFocus()
                keyboard?.show()
            }
            LinkPopup(library, status, note, request,
                cursor?.translate(0f, leading.toFloat())?.roundToIntRect() ?: IntRect.Zero, ::restore) { target ->
                val linked = session.command(WritingKey.LINK, false, request.start, target.id, request.source)
                if (linked != null) {
                    titles = titles + (target.id to target)
                    apply(linked)
                } else {
                    android.widget.Toast.makeText(context, "The selected text changed", android.widget.Toast.LENGTH_SHORT).show()
                }
                restore()
            }
        }
    }
}

@Composable
internal fun MarkdownTools(field: MarkdownField) {
    with(field) {
        val current = document.value
        fun update(edit: TextFieldValue) { document.value = edit }
        Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState())) {
            SpellingMenu(spelling, session, field::apply)
            for ((name, cmd) in listOf("Outdent" to WritingKey.OUTDENT, "Indent" to WritingKey.INDENT,
                "↑" to WritingKey.MOVE_UP, "↓" to WritingKey.MOVE_DOWN, "Undo" to WritingKey.UNDO,
                "Redo" to WritingKey.REDO, "Continue" to WritingKey.CONTINUE)) {
                TextButton(onClick = { key(cmd) }) { Text(name) }
            }
            for ((name, mark) in listOf("Bold" to "**", "Italic" to "*", "Code" to "\u0060", "Quote" to ">")) {
                TextButton(onClick = {
                    val range = current.selection
                    if (mark == ">" && range.collapsed) apply(session.input(range.start, range.end, "> ", false))
                    else if (range.collapsed) {
                        val caret = range.start + mark.length
                        val edit = session.input(range.start, range.end, mark + mark, false)
                        update(TextFieldValue(edit.source, TextRange(caret)))
                    } else {
                        var rangeToWrap = range
                        repeat(mark.length) {
                            val result = session.input(rangeToWrap.min, rangeToWrap.max, mark.take(1), true)
                            rangeToWrap = TextRange(result.anchor, result.head)
                            apply(result)
                        }
                    }
                }) { Text(name) }
            }
            TextButton(onClick = { pick() }) { Text("Link") }
        }
    }
}
