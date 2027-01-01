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
        (display.drawings.map { it.key } + display.tables.flatMap { grid -> grid.cells.mapNotNull { it.asset } }).distinct()
    }
    val visible = remember(display.drawings, requests) {
        requests.toSet() + display.drawings.mapNotNull { it.preview }
    }
    LaunchedEffect(session, requests, titles, generation) {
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
            session.mediaReady(key, (image?.width ?: 0).toUInt(), (image?.height ?: 0).toUInt(), asset.error)
            assets = assets + (key to asset)
            updated()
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
) {
    val imageId = source.key.takeIf { it.startsWith("image/") }?.substringAfter('/')
    val showSource = source.revealed || (caption != null && imageId == null)
    val below = showSource && (source.block || caption != null)
    val inline = !source.block && caption == null
    val prefix = if (below) "\n" else ""
    val slot = if (inline) "\u00a0" else "\n".repeat(lines - 1) + "\u200b"
    val suffix = if (source.revealed && inline) "\n" else ""

    // Keep a real space in the layout so text on both sides wraps naturally.
    // Horizontal scaling changes the advance without changing the line's font metrics.
    fun shape(blankWidth: Float, lineHeight: Int): SpanStyle {
        val scale = maxOf(1f, size.height.toFloat() / lineHeight)
        return SpanStyle(
            color = androidx.compose.ui.graphics.Color.Transparent,
            fontSize = scale.em,
            textGeometricTransform = TextGeometricTransform(scaleX = size.width / (blankWidth * scale)),
        )
    }

    fun bounds(layout: TextLayoutResult, view: TransformedText): Rect {
        val offset = view.offsetMapping.originalToTransformed(if (below) source.end else source.start)
        val index = (offset - when {
            below -> slot.length
            showSource -> slot.length + suffix.length
            else -> 0
        }).coerceIn(0, view.text.lastIndex)
        val line = layout.getLineForOffset(index)
        val x = if (inline) layout.getBoundingBox(index).left else layout.getLineLeft(line)
        val y = if (inline) {
            val baseline = layout.getLineBaseline(line)
            val bottom = if (imageId != null) baseline else (layout.getLineBottom(line) + baseline) / 2
            maxOf(layout.getLineTop(line), bottom - size.height)
        } else layout.getLineTop(line)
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

internal fun drawingScale(key: String, emPx: Float, density: Float) = when {
    key.startsWith("image/") -> density
    key.startsWith("diagram/") -> density / 2f
    else -> emPx * .75f / 40f // Rasterized at twice the 20-point renderer em.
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
): List<LivePreview> = drawings.mapNotNull { source ->
    val asset = assets[source.preview ?: source.key] ?: return@mapNotNull null
    val image = source.key.startsWith("image/")
    val error = source.error ?: asset.error
    if (error != null && image && source.revealed) return@mapNotNull null
    if (source.revealed && !source.block && !image && error == null) return@mapNotNull null
    val maxWidth = (width - 2 * emPx).toInt().coerceAtLeast(1)
    val label = error?.let {
        measurer.measure(AnnotatedString(it), style.copy(color = colors.error),
            constraints = androidx.compose.ui.unit.Constraints(maxWidth = maxWidth))
    }
    val scale = drawingScale(source.key, emPx, density)
    val size = label?.size ?: asset.fit(maxWidth, scale)
    if (size.height <= 0) return@mapNotNull null
    LivePreview(source, asset, size, ceil(size.height.toFloat() / lineHeight).toInt().coerceAtLeast(2), label)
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
