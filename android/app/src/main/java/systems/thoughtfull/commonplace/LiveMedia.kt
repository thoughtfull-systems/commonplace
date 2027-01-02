package systems.thoughtfull.commonplace

import android.graphics.BitmapFactory
import androidx.compose.material3.ColorScheme
import androidx.compose.runtime.*
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.text.*
import androidx.compose.ui.text.input.TransformedText
import androidx.compose.ui.text.style.TextGeometricTransform
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.em
import systems.thoughtfull.commonplace.core.WritingDrawing
import systems.thoughtfull.commonplace.core.WritingSession
import systems.thoughtfull.commonplace.core.WritingView
import systems.thoughtfull.commonplace.core.renderWritingDrawing
import kotlinx.coroutines.*
import kotlin.math.ceil
import kotlin.math.roundToInt

internal data class LiveAsset(
    val image: ImageBitmap? = null,
    val error: String? = null,
    val blob: String? = null,
) {
    fun fit(width: Int, scale: Float): IntSize {
        val picture = image ?: return IntSize.Zero
        val factor = minOf(scale, width.coerceAtLeast(1).toFloat() / picture.width)
        return IntSize((picture.width * factor).roundToInt().coerceAtLeast(1),
            (picture.height * factor).roundToInt().coerceAtLeast(1))
    }
}

@OptIn(ExperimentalCoroutinesApi::class)
private val renderers = Dispatchers.Default.limitedParallelism(2)

private suspend fun loadAsset(library: Library, key: String, attachment: Attachment?): LiveAsset {
    if (attachment != null) {
        return try {
            val file = library.openFile(key.substringAfter('/'))
            val image = decodedImage(file, 1280)?.asImageBitmap()
            LiveAsset(image, if (image == null) "Image preview unavailable" else null, attachment.blob)
        } catch (cancel: CancellationException) {
            throw cancel
        } catch (_: Exception) {
            LiveAsset(error = "Image unavailable offline", blob = attachment.blob)
        }
    }
    return renderAsset(key)
}

internal fun renderAsset(key: String): LiveAsset {
    val drawing = renderWritingDrawing(key)
    val image = drawing.png.takeIf { it.isNotEmpty() }?.let {
        BitmapFactory.decodeByteArray(it, 0, it.size)?.asImageBitmap()
    }
    return LiveAsset(image, drawing.error ?: if (image == null) "Drawing unavailable" else null)
}

// Recomposition can replace a note or a formula while a worker is decoding.
// Each effect owns its requests. Neither the worker nor a cancelled job uses a closed session.
@Composable
internal fun rememberLiveAssets(
    session: WritingSession,
    library: Library,
    display: WritingView,
    titles: Map<String, Note>,
    generation: Long,
    updated: () -> Unit,
): Map<String, LiveAsset> {
    var assets by remember(session) { mutableStateOf(emptyMap<String, LiveAsset>()) }
    val requests = remember(display.drawings, display.tables) {
        buildSet {
            for (drawing in display.drawings) add(drawing.key)
            for (table in display.tables) for (cell in table.cells) {
                for (part in cell.blocks) part.asset?.let(::add)
            }
        }
    }
    val visible = remember(display.drawings, requests) {
        requests + display.drawings.mapNotNull { it.preview }
    }
    LaunchedEffect(session, requests, visible, titles, generation) {
        assets = assets.filterKeys { it in visible }
        // Bound bitmap storage per note. Each duplicate key shares one bitmap.
        var bytes = assets.values.sumOf { it.image?.let { i -> i.width.toLong() * i.height * 4 } ?: 0L }
        for (key in requests) {
            val file = if (key.startsWith("image/")) {
                val file = titles[key.substringAfter('/')]?.attachment
                if (file == null || !file.mime.startsWith("image/")) {
                    if (assets.containsKey(key)) {
                        session.mediaReady(key, 0u, 0u, null)
                        assets = assets - key
                        updated()
                    }
                    continue
                }
                file
            } else null
            val cached = assets[key]
            if (cached != null && (file == null || (cached.blob == file.blob && cached.image != null))) {
                // Undo can restore a source whose bitmap is still visible as another
                // occurrence's preview, after its Rust metadata has been discarded.
                if (display.drawings.any { it.key == key && it.preview != key && it.error == null }) {
                    val image = cached.image
                    if (session.mediaReady(key, (image?.width ?: 0).toUInt(), (image?.height ?: 0).toUInt(), cached.error)) updated()
                }
                continue
            }
            if (bytes >= 48L * 1024 * 1024) continue
            val asset = withContext(renderers) { loadAsset(library, key, file) }
            ensureActive()
            val image = asset.image
            if (image != null) bytes += image.width.toLong() * image.height * 4
            // Rust keeps the previous preview attached to the occurrence until this point.
            val changed = session.mediaReady(key, (image?.width ?: 0).toUInt(), (image?.height ?: 0).toUInt(), asset.error)
            assets = assets + (key to asset)
            if (changed) updated()
        }
    }
    return assets
}

internal class LivePreview(
    val source: WritingDrawing,
    val asset: LiveAsset,
    val size: IntSize,
    val lines: Int,
    val caption: TextLayoutResult?,
    val inset: Int = 0,
    private val labelWidth: Int = 0,
    private val gap: Int = 0,
    private val baseline: Float = 0f,
    private val spacerWidth: Float? = null,
    private val wideSource: Boolean = false,
    val startsOnNewLine: Boolean = false,
    private val followingText: Boolean = false,
) {
    val imageId = source.key.takeIf { it.startsWith("image/") }?.substringAfter('/')
    val showSource = source.revealed || (caption != null && imageId == null)
    val below = showSource && (source.block || caption != null)
    val inline = !source.block && caption == null
    private val prefix = if (below || startsOnNewLine) "\n" else ""
    val slot = if (inline) "\u00a0" else "\n".repeat(lines - 1) + "\u200b"
    // Keep the source in the native field, on the baseline beneath the image.
    // A tall, one-pixel spacer reserves the picture's ascent. A second, short
    // spacer reserves only the width the editable label does not already occupy.
    val editingImage = inline && showSource
    private val sameRow = editingImage && !wideSource
    val extra = if (sameRow) (size.width - labelWidth - 1).coerceAtLeast(0) else 0
    private val suffix = when {
        followingText -> "\n"
        extra > 0 -> "\u00a0"
        else -> ""
    }
    val sourceOffset = when {
        !showSource || below -> 0
        wideSource -> slot.length + 1
        else -> slot.length
    }

    fun label(raw: String): String = when {
        below -> raw + prefix + slot + suffix
        wideSource -> slot + "\n" + raw
        else -> prefix + slot + raw + suffix
    }

    fun shape(blankWidth: Float, lineHeight: Int): SpanStyle {
        val ascent = baseline.takeIf { it > 0 } ?: lineHeight.toFloat()
        val scale = slotScale(size.height, sameRow, lineHeight, gap, ascent)
        // Android discards the ascent of a run whose advance is exactly zero.
        val advance = if (sameRow) 1f else size.width.toFloat()
        return SpanStyle(
            color = androidx.compose.ui.graphics.Color.Transparent,
            fontSize = scale.em,
            textGeometricTransform = TextGeometricTransform(scaleX = advance / (spacerWidth ?: (blankWidth * scale))),
        )
    }

    fun bounds(layout: TextLayoutResult, view: TransformedText): Rect {
        val offset = view.offsetMapping.originalToTransformed(if (below) source.end else source.start)
        val start = when {
            below -> offset - slot.length - suffix.length
            showSource -> offset - sourceOffset
            else -> offset + prefix.length
        }
        val index = start.coerceIn(0, view.text.lastIndex)
        val line = layout.getLineForOffset(index)
        val x = if (inline) layout.getBoundingBox(index).left else inset.toFloat()
        val y = if (inline) {
            val baseline = layout.getLineBaseline(line)
            val bottom = when {
                sameRow -> baseline - this.baseline - gap
                imageId != null -> baseline
                else -> (layout.getLineBottom(line) + baseline) / 2
            }
            maxOf(layout.getLineTop(line), bottom - size.height)
        } else layout.getLineTop(line) + gap
        return Rect(x, y, x + size.width, y + size.height)
    }

    fun paint(scope: DrawScope, box: Rect, colors: ColorScheme) = with(scope) {
        if (caption != null) drawText(caption, topLeft = box.topLeft)
        else asset.image?.let { image ->
            if (imageId == null && colors.surface.luminance() < .4f) {
                drawRect(androidx.compose.ui.graphics.Color.White, box.topLeft, box.size)
            }
            drawImage(image, dstOffset = IntOffset(box.left.roundToInt(), box.top.roundToInt()), dstSize = this@LivePreview.size)
        }
    }
}

private fun slotScale(height: Int, editing: Boolean, line: Int, gap: Int, ascent: Float): Float {
    val reserve = if (editing) line + gap else 0
    return maxOf(1f, (height + reserve) / ascent)
}

internal fun drawingScale(key: String, emPx: Float, density: Float) = when {
    key.startsWith("image/") -> density
    key.startsWith("diagram/") -> density / 2f
    else -> emPx * .75f / 40f // Rasterized at twice the 20-point renderer em.
}

// Use the same visible list marker and quote inset as the text field. A
// revealed block's preview stays aligned with the first line of its source.
internal fun WritingView.previewInsets(emPx: Float, measure: (String) -> Int): Map<Int, Int> {
    if (drawings.isEmpty() && tables.isEmpty()) return emptyMap()
    val markers = changes.associateBy { it.start }
    fun left(start: Int, indent: Int): Int {
        val index = indents.binarySearchBy(indent) { it.start }.let { if (it < 0) -it - 2 else it }
        val row = indents.getOrNull(index)?.takeIf { indent < it.end } ?: return 0
        val pad = (row.padding * .6f + row.depth * 1.25f) * emPx
        val marker = if (row.prefixEnd > row.start && row.prefixEnd <= start) markers[row.start] else null
        return pad.roundToInt() + (marker?.let { measure(it.label) } ?: 0)
    }
    return buildMap {
        for (item in drawings) put(item.start, left(item.start, item.indent))
        for (table in tables) put(table.start, left(table.start, table.start))
    }
}

internal fun measurePreviews(
    drawings: List<WritingDrawing>,
    assets: Map<String, LiveAsset>,
    width: Int,
    emPx: Float,
    density: Float,
    lineHeight: Int,
    measurer: TextMeasurer,
    style: TextStyle,
    colors: ColorScheme,
    text: String,
    insets: Map<Int, Int>,
    baseline: Float,
): List<LivePreview> = drawings.mapNotNull { source ->
    val asset = assets[source.preview ?: source.key] ?: return@mapNotNull null
    val image = source.key.startsWith("image/")
    val error = source.error ?: asset.error
    if (error != null && image && source.revealed) return@mapNotNull null
    if (source.revealed && !source.block && !image && error == null) return@mapNotNull null
    // GTK leaves failed inline math as literal source. Only blocks get a
    // separately wrapped error below their editable fence.
    if (error != null && !image && !source.block) return@mapNotNull null
    val inset = insets[source.start] ?: 0
    val maxWidth = (width - inset).coerceAtLeast(1)
    val label = error?.let {
        measurer.measure(AnnotatedString(it), style.copy(color = colors.error, fontFamily = FontFamily.Monospace),
            constraints = Constraints(maxWidth = maxWidth))
    }
    val scale = drawingScale(source.key, emPx, density)
    val size = label?.size ?: asset.fit(maxWidth, scale)
    if (size.height <= 0) return@mapNotNull null
    val gap = (density * if (source.block || error != null) 5 else 3).roundToInt()
    val labelWidth = if (image && source.revealed) {
        measurer.measure(AnnotatedString(text.substring(source.start, source.end)),
            style.copy(fontFamily = FontFamily.Monospace), softWrap = false)
            .let { it.getHorizontalPosition(it.layoutInput.text.length, true).roundToInt() }
    } else 0
    val lines = ceil((size.height + 2f * gap) / lineHeight).toInt().coerceAtLeast(1)
    // Android rounds some font metrics at the scaled size. Measuring the
    // actual advance prevents a wide picture from covering the next word.
    val wideSource = labelWidth >= maxWidth
    val spacerWidth = if (!source.block && label == null && (!source.revealed || wideSource)) {
        val reserve = slotScale(size.height, false, lineHeight, gap, baseline)
        val spacer = AnnotatedString("\u00a0", SpanStyle(fontSize = reserve.em))
        measurer.measure(spacer, style, softWrap = false).getHorizontalPosition(1, true).coerceAtLeast(1f)
    } else null
    // Display math can start or end mid-paragraph. Keep adjacent words on
    // their own rows outside the reserved drawing, including after a reveal.
    val block = source.block || label != null
    val startsOnNewLine = block && !source.revealed && error == null &&
        text.substring(text.lastIndexOf('\n', source.start - 1) + 1, source.start)
            .any { !it.isWhitespace() && it != '>' }
    val followingText = block && source.end < text.length && text[source.end] != '\n'
    LivePreview(source, asset, size, lines, label, inset, labelWidth, gap, baseline, spacerWidth,
        wideSource, startsOnNewLine, followingText)
}

// A late load or a source reveal higher up must keep the reader's current text
// in place. Both positions refer to the same UTF-16 offset in the original draft.
internal fun previewScrollDelta(
    prior: TextLayoutResult, before: TransformedText, next: TextLayoutResult, after: TransformedText, at: Int,
): Int {
    fun y(layout: TextLayoutResult, value: TransformedText): Float {
        val offset = value.offsetMapping.originalToTransformed(at)
        return layout.getLineTop(layout.getLineForOffset(offset))
    }
    return (y(next, after) - y(prior, before)).roundToInt()
}
