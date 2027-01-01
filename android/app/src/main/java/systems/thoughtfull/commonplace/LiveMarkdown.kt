package systems.thoughtfull.commonplace

import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.waitForUpOrCancellation
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.input.key.*
import androidx.compose.ui.input.pointer.PointerEventPass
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

private fun Look.span(colors: ColorScheme): SpanStyle = when (this) {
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
    val backward = ArrayList<Int>(source.length + 1)
    val content = AnnotatedString.Builder()
    var at = 0
    fun append(end: Int) {
        val base = content.length
        for (i in at until end) {
            forward[i] = base + i - at
            backward.add(i)
        }
        content.append(source.substring(at, end))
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
            val label = if (preview.below) literal + preview.prefix + preview.slot
                else preview.slot + preview.suffix + literal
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
        val before = if (expanded && preview?.below == false) preview.slot.length + preview.suffix.length else 0
        for (i in 0 until count) {
            forward[at + i] = base + if (expanded) before + i else (i.toLong() * change.label.length / count).toInt()
        }
        for (i in change.label.indices) {
            // Movement through a preview enters the nearest editable source line.
            backward.add(when {
                expanded -> at + (i - before).coerceIn(0, count)
                drawing != null -> if (i < change.label.length / 2 || preview?.inline == true) drawing.cursor else drawing.lastLine
                grid != null -> if (i < change.label.length / 2) grid.cursor else grid.lastLine
                else -> at + (i.toLong() * count / change.label.length).toInt()
            })
        }
        content.append(change.label)
        if (preview != null && preview.inline) {
            content.addStyle(preview.shape(blankWidth, lineHeight), base, base + 1)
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
    backward.add(at)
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
    if (indents.isNotEmpty()) {
        // Measure the visible marker with the same spans as the field. A checkbox,
        // for example, can be a different width from both its source and a bullet.
        val styled = content.toAnnotatedString()
        for (line in indents) {
            val start = forward[line.start]
            val end = forward[line.end]
            if (start >= end) continue
            val prefix = forward[line.prefixEnd]
            val hanging = if (prefix > start) prefixWidthEm(styled.subSequence(start, prefix)) else 0f
            val left = line.padding * 0.6f + line.depth * 1.25f
            content.addStyle(ParagraphStyle(textIndent = TextIndent(left.em, (left + hanging).em)), start, end)
        }
    }
    return TransformedText(content.toAnnotatedString(), object : OffsetMapping {
        override fun originalToTransformed(offset: Int) = forward[offset.coerceIn(forward.indices)]
        override fun transformedToOriginal(offset: Int) = backward[offset.coerceIn(backward.indices)]
    })
}

internal fun WritingResult.field() = TextFieldValue(source, TextRange(anchor, head))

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
    if (typing && next.composition == null && before.composition == null) {
        return input(a, b, new.substring(a, a + inserted), true)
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
    return input(start, end, new.substring(start, limit), false)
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
    val row = line(head) + if (down) count else -count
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
        val first = line(item.start)
        if (row in first until first + preview.lines)
            return (if (down) item.cursor else item.lastLine) to x
    }
    val y = (layout.getLineTop(row) + layout.getLineBottom(row)) / 2
    val offset = layout.getOffsetForPosition(androidx.compose.ui.geometry.Offset(x.toFloat(), y))
    val edge = offset.coerceIn(layout.getLineStart(row), layout.getLineEnd(row, visibleEnd = true))
    return offsetMapping.transformedToOriginal(edge) to x
}

@Composable
internal fun LiveMarkdown(
    session: WritingSession,
    value: TextFieldValue,
    titles: Map<String, Note>,
    locked: Boolean,
    library: Library,
    generation: Long,
    note: Note,
    changed: (TextFieldValue) -> Unit,
    pick: (String?) -> Unit,
    follow: (String) -> Unit,
) {
    var focused by remember { mutableStateOf(false) }
    var layout by remember { mutableStateOf<TextLayoutResult?>(null) }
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
    val focus = remember { FocusRequester() }
    val keyboard = LocalSoftwareKeyboardController.current
    var resources by remember(session) { mutableIntStateOf(0) }
    val display = remember(titled, value.text, value.selection, titles, focused, locked, resources) {
        titled.show(value.selection.start, value.selection.end, focused && !locked)
    }
    val assets = rememberLiveAssets(session, library, display, titles, generation) { resources++ }
    val scroll = rememberScrollState()
    val density = LocalDensity.current.density
    val current by rememberUpdatedState(value)
    val open by rememberUpdatedState(follow)
    val update by rememberUpdatedState(changed)
    val picker by rememberUpdatedState(pick)
    fun apply(result: WritingResult) {
        update(result.field())
        result.picker?.let(picker)
    }
    fun key(action: WritingKey, extend: Boolean = false, at: Int = -1): Boolean {
        if (locked && action !in navigationKeys) return false
        val response = session.command(action, extend, at, "", "") ?: return false
        apply(response)
        return true
    }
    fun next(input: TextFieldValue) {
        if (input.text == current.text) {
            val selection = input.selection
            if (input.composition == null && current.composition == null &&
                !selection.collapsed && selection.start == current.selection.start &&
                selection.end != current.selection.end
            ) {
                session.dragSelection(selection.start, selection.end)?.let {
                    update(input.copy(selection = TextRange(it.anchor, it.head)))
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
            result.picker?.let(picker)
        } else apply(result)
    }
    val clipboard = rememberEditorClipboard(session, value, library, note, locked, ::apply)
    val spelling = rememberSpelling(library, note, value, generation, locked)
    BoxWithConstraints(Modifier.fillMaxWidth().classicPanel().heightIn(min = 125.dp, max = 420.dp)
        .verticalScroll(scroll).padding(12.dp)) {
        val width = constraints.maxWidth
        val blank = remember(style, measurer) { measurer.measure(AnnotatedString(" "), style) }
        val lineHeight = blank.size.height.coerceAtLeast(1)
        val previews = remember(display.drawings, assets, width, style, colors, measurer, density) {
            measurePreviews(display.drawings, assets, width, emPx, density, lineHeight, measurer, style, colors)
        }
        val grids = remember(display.tables, width, style, measurer, pad, assets) {
            if (display.tables.isEmpty()) emptyList() else {
                display.tables.map { LiveTable(it, width, pad, lineHeight, style, measurer, assets, emPx, density) }
            }
        }
        val workTitle = note.kind == "task" || note.kind == "project"
        val view = remember(display, grids, previews, value.text, colors, style, measurer, emPx, blank, lineHeight, workTitle) {
            display.render(value.text, colors, grids.associate { it.source.start to it.lines },
                previews, blank.size.width.coerceAtLeast(1).toFloat(), lineHeight, workTitle) { prefix ->
                val row = measurer.measure(prefix, style = style, softWrap = false)
                row.getHorizontalPosition(prefix.length, usePrimaryDirection = true) / emPx
            }
        }
        val marked = remember(view, spelling.marks, colors.error) { view.underline(spelling.marks, colors.error) }
        val latest by rememberUpdatedState(marked)
        val currentGrids by rememberUpdatedState(grids)
        val latestPreviews by rememberUpdatedState(previews)
        // The scroll container belongs to this field. Rebase against a source
        // position, even when the text field has no focus and the note is being read.
        val prior = remember(session, value.text) { arrayOfNulls<Pair<TextLayoutResult, TransformedText>>(1) }
        CompositionLocalProvider(androidx.compose.ui.platform.LocalTextToolbar provides clipboard) {
            BasicTextField(
                value, ::next,
                Modifier.fillMaxWidth().heightIn(min = 112.dp)
                    .focusRequester(focus)
                    .onFocusChanged { focused = it.isFocused }
                    .drawWithContent {
                        drawContent()
                        val result = layout
                        if (result != null && result.layoutInput.text == marked.text) {
                            for (grid in grids) grid.paint(this, colors, grid.top(result, view))
                            for (preview in previews) preview.paint(this, preview.bounds(result, view), colors)
                        }
                    }
                    .pointerInput(session, locked) {
                        awaitEachGesture {
                            val down = awaitFirstDown(pass = PointerEventPass.Initial)
                            val result = layout ?: return@awaitEachGesture
                            val text = result.layoutInput.text
                            if (text != latest.text) return@awaitEachGesture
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
                                        update(current.copy(selection = TextRange(at), composition = null))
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
                        val ctrl = e.isCtrlPressed || e.isMetaPressed
                        when {
                            ctrl && e.key == Key.C || ctrl && e.key == Key.Insert -> return@onPreviewKeyEvent clipboard.copy(false)
                            ctrl && e.key == Key.X || e.isShiftPressed && e.key == Key.Delete -> return@onPreviewKeyEvent clipboard.copy(true)
                            ctrl && e.key == Key.V || e.isShiftPressed && e.key == Key.Insert -> return@onPreviewKeyEvent clipboard.paste()
                        }
                        if (e.isAltPressed && (ctrl || e.isShiftPressed)) return@onPreviewKeyEvent false
                        val cmd = when {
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
                                val count = if (page) (scroll.viewportSize / lineHeight - 1).coerceAtLeast(1) else 1
                                val (to, goal) = marked.verticalTarget(result, head, session.verticalGoal(),
                                    down, count, grids, previews)
                                apply(session.verticalMove(to, goal, e.isShiftPressed))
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
                onTextLayout = { result ->
                    val old = prior[0]
                    if (old != null && old.first.layoutInput.text != marked.text &&
                        result.layoutInput.text == marked.text && !scroll.isScrollInProgress &&
                        (display.drawings.isNotEmpty() || previews.isNotEmpty())) {
                        val start = old.first.getLineForVerticalPosition(scroll.value.toFloat())
                        val offset = if (focused) value.selection.end else
                            old.second.offsetMapping.transformedToOriginal(old.first.getLineStart(start))
                        if (offset <= value.text.length) {
                            val delta = previewScrollDelta(old.first, old.second, result, view, offset)
                            if (delta != 0) scroll.dispatchRawDelta(delta.toFloat())
                        }
                    }
                    prior[0] = result to marked
                    layout = result
                },
                cursorBrush = SolidColor(colors.primary),
            )
        }
        if (value.text.isEmpty()) Text("Title and Markdown", color = colors.onSurfaceVariant)
    }
    if (focused && !locked) {
        Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState())) {
            SpellingMenu(spelling, session, ::apply)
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
            TextButton(onClick = { picker(null) }) { Text("Link") }
        }
    }
}
