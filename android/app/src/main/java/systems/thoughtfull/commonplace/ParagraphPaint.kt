package systems.thoughtfull.commonplace

import androidx.compose.material3.ColorScheme
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TransformedText
import androidx.compose.ui.unit.dp
import systems.thoughtfull.commonplace.core.WritingIndent

// GTK paints the paragraph background separately from the glyphs. This
// covers blank code rows and leaves inline code backgrounds at font height.
internal fun DrawScope.paintParagraphs(
    rows: List<WritingIndent>, layout: TextLayoutResult, view: TransformedText,
    colors: ColorScheme, em: Float,
) {
    val rule = 2.dp.toPx()
    var previousDepth = 0
    var previousEnd = -1
    for (row in rows) {
        val start = view.offsetMapping.originalToTransformed(row.start)
        val end = view.offsetMapping.originalToTransformed(row.end)
        val first = layout.getLineForOffset(start)
        val last = layout.getLineForOffset((end - 1).coerceAtLeast(start))
        val top = layout.getLineTop(first)
        val bottom = layout.getLineBottom(last)
        val left = row.padding * .6f * em
        if (row.shaded) {
            val x = left + row.depth * 1.25f * em
            drawRect(colors.surfaceVariant, Offset(x, top), Size((size.width - x).coerceAtLeast(0f), bottom - top))
        }
        // Join bars across blank and wrapped lines. When nesting increases,
        // only the new level needs clearance below the preceding descenders.
        for (level in 0 until row.depth) {
            val continued = previousEnd == row.start && previousDepth > level
            val y = if (continued) top else (top + em / 5).coerceAtMost(bottom)
            val x = left + (level * 1.25f + .25f) * em
            drawRect(colors.outlineVariant, Offset(x, y), Size(rule, bottom - y))
        }
        previousDepth = row.depth
        previousEnd = row.end
    }
}

internal fun TextRange.coversPreview(start: Int, end: Int): Boolean =
    !collapsed && min <= start && max >= end
