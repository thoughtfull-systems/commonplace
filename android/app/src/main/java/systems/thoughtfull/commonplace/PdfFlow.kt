package systems.thoughtfull.commonplace

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.gestures.detectDragGesturesAfterLongPress
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.rememberTransformableState
import androidx.compose.foundation.gestures.transformable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import java.io.File
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay
import kotlin.math.abs
import kotlin.math.roundToInt

internal data class PageSelection(val page: Int, val selection: PdfSelection)

@Composable
internal fun PdfFlow(
    source: File, count: Int, page: Int, view: PdfView, jump: Int,
    marks: List<Note>, active: String?, pending: PageSelection?, modifier: Modifier,
    update: (Int, PdfView) -> Unit, tap: (String?) -> Unit,
    select: (Int, Int, Int, Int, Int) -> Unit,
) {
    // Retain only the ratios of pages we have seen. The lazy list owns the
    // visible bitmaps and discards them as they move away from the viewport.
    val ratios = remember(source) { mutableStateMapOf<Int, Float>() }
    val pages = remember(source) { LazyListState(page - 1) }
    val marksByPage = remember(marks) { marks.groupBy { it.highlight?.page } }
    val current by rememberUpdatedState(view)
    val paperSurround = if (MaterialTheme.colorScheme.surface.luminance() > .5f) Color(0xFFD6D7DA) else Color(0xFF1B1C1E)
    BoxWithConstraints(modifier.background(paperSurround).padding(horizontal = 6.dp).clipToBounds()) {
        val width = constraints.maxWidth
        if (width <= 0) return@BoxWithConstraints
        val target = pdfRasterWidth(width, view.zoom)
        // A jump and a pane resize both target a normalized offset. Measure
        // the destination first, without scanning all the preceding pages.
        LaunchedEffect(source, width, jump) {
            val ratio = ratios[page] ?: try {
                source.pdfRatio(page).also { ratios[page] = it }
            } catch (e: CancellationException) {
                throw e
            } catch (_: Exception) {
                1.414f // Keep the rest of the document readable on page errors.
            }
            withFrameNanos { }
            pages.scrollToItem(page - 1, pixels(view.top, width * view.zoom * ratio).roundToInt())
            snapshotFlow {
                val first = pages.layoutInfo.visibleItemsInfo.firstOrNull()
                first?.let { PdfPosition(it.index + 1, normalized(-it.offset.toFloat(), it.size.toFloat())) }
            }.collect { position ->
                if (position != null) update(position.page, current.copy(top = position.top))
            }
        }

        val transform = rememberTransformableState { scale, pan, _ ->
            val w = width.toFloat()
            val next = current.transform(w, scale, pan.x)
            if (next.zoom != current.zoom) {
                val offset = pages.firstVisibleItemScrollOffset * next.zoom / current.zoom
                pages.requestScrollToItem(pages.firstVisibleItemIndex, offset.roundToInt())
            }
            update(pages.firstVisibleItemIndex + 1, next)
        }
        LazyColumn(Modifier.fillMaxSize().transformable(transform, canPan = { delta ->
            current.zoom > 1f && abs(delta.x) > abs(delta.y)
        }), state = pages, verticalArrangement = Arrangement.spacedBy(16.dp)) {
            items(count, key = { it + 1 }) { index ->
                val number = index + 1
                val ratio = ratios[number] ?: 1.414f
                var image by remember { mutableStateOf<ImageBitmap?>(null) }
                var error by remember { mutableStateOf<String?>(null) }
                LaunchedEffect(source, number, target) {
                    try {
                        // Display the existing page while pinch zoom settles.
                        if (image != null) delay(180)
                        val bitmap = source.renderPdf(number, target)
                        if (number !in ratios) ratios[number] = bitmap.height.toFloat() / bitmap.width
                        error = null
                        image = bitmap.asImageBitmap()
                    } catch (e: CancellationException) {
                        throw e
                    } catch (e: Exception) {
                        if (image == null) error = e.message ?: "Unable to display page $number."
                    }
                }
                Box(Modifier.fillMaxWidth().aspectRatio(1f / (view.zoom * ratio))
                    .shadow(2.dp, clip = false).background(Color.White).border(1.dp, Color(0x44222630)).clipToBounds(),
                    contentAlignment = Alignment.Center) {
                    val ready = image
                    when {
                        error != null -> Label(error.orEmpty())
                        ready == null -> LinearProgressIndicator(Modifier.fillMaxWidth(.42f))
                        else -> PdfCanvas(ready, number, view, marksByPage[number].orEmpty(), active,
                            pending?.takeIf { it.page == number }?.selection, tap, select)
                    }
                }
            }
        }
    }
}

@Composable
private fun PdfCanvas(
    image: ImageBitmap, page: Int, view: PdfView, marks: List<Note>, active: String?,
    pending: PdfSelection?, tap: (String?) -> Unit, select: (Int, Int, Int, Int, Int) -> Unit,
) {
    val latest by rememberUpdatedState(view)
    val choose by rememberUpdatedState(select)
    var start by remember { mutableStateOf(Offset.Zero) }
    var end by remember { mutableStateOf(Offset.Zero) }
    fun selectRange(size: IntSize, a: Offset, b: Offset) {
        choose(page, latest.pageX(a.x, size.width.toFloat()), normalized(a.y, size.height.toFloat()),
            latest.pageX(b.x, size.width.toFloat()), normalized(b.y, size.height.toFloat()))
    }
    val gestures = Modifier.pointerInput(page) {
        detectDragGesturesAfterLongPress(
            onDragStart = { start = it; end = it },
            onDrag = { change, _ -> end = change.position; change.consume() },
            onDragCancel = { end = start },
            onDragEnd = {
                selectRange(size, start, end)
                end = start
            })
    }.pointerInput(page, marks) {
        detectTapGestures(
            onDoubleTap = { selectRange(size, it, it) },
            onTap = {
                val x = latest.pageX(it.x, size.width.toFloat())
                val y = normalized(it.y, size.height.toFloat())
                tap(marks.lastOrNull { it.highlight?.boxes?.any { box -> box.contains(x, y) } == true }?.id)
            })
    }
    Canvas(Modifier.fillMaxSize().then(gestures).semantics { contentDescription = "PDF page $page" }) {
        val width = size.width * view.zoom
        val left = pixels(view.left, width)
        drawImage(image, dstOffset = IntOffset(-left.roundToInt(), 0),
            dstSize = IntSize(width.roundToInt(), size.height.roundToInt()))
        fun overlay(box: PdfBox, color: Color, selected: Boolean = false) {
            val origin = Offset(pixels(box.left, width) - left, pixels(box.top, size.height))
            val extent = Size(pixels(box.right - box.left, width), pixels(box.bottom - box.top, size.height))
            drawRect(color, origin, extent)
            if (selected) drawRect(Color(0xFF995110), origin, extent, style = Stroke(1.dp.toPx()))
        }
        for (mark in marks) {
            val selected = mark.id == active
            for (box in mark.highlight?.boxes.orEmpty()) {
                overlay(box, if (selected) Color(0x77FF9E35) else Color(0x66FFDA32), selected)
            }
        }
        pending?.boxes?.forEach { overlay(it, Color(0x6680ADFF)) }
        if (end != start) {
            drawRect(Color(0x6680ADFF), Offset(minOf(start.x, end.x), minOf(start.y, end.y)),
                Size(abs(end.x - start.x), abs(end.y - start.y)))
        }
    }
}
