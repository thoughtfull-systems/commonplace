package systems.thoughtfull.commonplace

import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.runtime.*
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.TextMeasurer
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.input.OffsetMapping
import androidx.compose.ui.text.input.TransformedText
import androidx.compose.ui.unit.Constraints
import kotlin.math.max

internal const val WINDOW_THRESHOLD = 8000

// Like the Linux paragraph layout, break only at hard line boundaries. Keep
// the original field (including composition, selection, clipboard and undo)
// whole. Only its visual transformation is windowed. Independent paragraphs
// before and after the viewport keep their measured heights as outer padding.
internal class ParagraphLayout {
    private var heights = emptyMap<AnnotatedString, Int>()

    fun measure(text: AnnotatedString, measure: (AnnotatedString) -> Int): Paragraphs {
        val next = HashMap<AnnotatedString, Int>()
        val blocks = ArrayList<ParagraphBlock>()
        var start = 0
        var y = 0
        while (true) {
            // A newline belongs to the break between layouts. Including it
            // in either would reserve an extra empty row in every block.
            val split = text.text.indexOf('\n', start + 1100)
            val end = if (split < 0 || text.length - split < 400) text.length else split
            val block = text.subSequence(start, end)
            val height = next.getOrPut(block) { heights[block] ?: measure(block).coerceAtLeast(1) }
            blocks.add(ParagraphBlock(start, end, y, y + height))
            y += height
            if (end == text.length) break
            start = end + 1
        }
        heights = next
        return Paragraphs(blocks)
    }
}

internal data class ParagraphBlock(val start: Int, val end: Int, val top: Int, val bottom: Int)

internal class Paragraphs(val blocks: List<ParagraphBlock>) {
    fun visible(top: Int, bottom: Int): FieldWindow {
        val first = blocks.indexOfFirst { it.bottom > top }.let { if (it < 0) blocks.lastIndex else it }
        val last = blocks.indexOfLast { it.top < bottom }.coerceAtLeast(first)
        // Overscan both edges, including a full page for keyboard navigation.
        val above = blocks[(first - 1).coerceAtLeast(0)]
        val below = blocks[(last + 1).coerceAtMost(blocks.lastIndex)]
        return FieldWindow(above.start, below.end, above.top, blocks.last().bottom - below.bottom)
    }

    fun topOf(offset: Int) = blocks.firstOrNull { it.end >= offset }?.top ?: blocks.last().top
}

internal data class FieldWindow(val start: Int, val end: Int, val top: Int, val bottom: Int) {
    fun crop(full: TransformedText): TransformedText {
        if (start == 0 && end == full.text.length) return full
        val map = full.offsetMapping
        return TransformedText(full.text.subSequence(start, end), object : OffsetMapping {
            override fun originalToTransformed(offset: Int) =
                map.originalToTransformed(offset).coerceIn(start, end) - start

            override fun transformedToOriginal(offset: Int) =
                map.transformedToOriginal(start + offset.coerceIn(0, end - start))
        })
    }
}

@Composable
internal fun rememberParagraphs(
    text: AnnotatedString, measurer: TextMeasurer, style: TextStyle, width: Int,
): Paragraphs? {
    if (text.length < WINDOW_THRESHOLD || width <= 0) return null
    val cache = remember(measurer, width, style) { ParagraphLayout() }
    return remember(cache, text) {
        cache.measure(text) { block ->
            measurer.measure(block, style, constraints = Constraints(maxWidth = width), skipCache = true).size.height
        }
    }
}

@Composable
internal fun Paragraphs?.window(scroll: LazyListState, id: String): FieldWindow? {
    val pages = this ?: return null
    // During a fling the list offset changes every frame, but the paragraphs
    // being shaped should only change when another block enters the viewport.
    return remember(scroll, id, pages) {
        derivedStateOf(structuralEqualityPolicy()) {
            val info = scroll.layoutInfo
            val item = info.visibleItemsInfo.firstOrNull { it.key == id || it.key == "editor/$id" }
            val y = if (item == null) 0 else (info.viewportStartOffset - item.offset).coerceAtLeast(0)
            val height = max(info.viewportSize.height, 1)
            pages.visible(y, y + height)
        }
    }.value
}
