package systems.thoughtfull.commonplace

import androidx.compose.material3.ColorScheme
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.TextMeasurer
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.drawText
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.TransformedText
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.dp
import systems.thoughtfull.commonplace.core.Alignment as CellAlignment
import systems.thoughtfull.commonplace.core.WritingCell
import systems.thoughtfull.commonplace.core.WritingTable
import kotlin.math.ceil

// The text field owns scrolling, selection and the IME. A rendered table occupies whole
// display lines. Its boxes and hit targets share the exact same measured coordinates.
internal class LiveTable(
    val source: WritingTable,
    available: Int,
    padding: Int,
    lineHeight: Int,
    val assets: Map<String, LiveAsset> = emptyMap(),
    emPx: Float = 1f,
    density: Float = 1f,
    measureLabel: (WritingCell, Int) -> TextLayoutResult?,
) {
    constructor(
        source: WritingTable,
        available: Int,
        padding: Int,
        lineHeight: Int,
        style: TextStyle,
        measurer: TextMeasurer,
        assets: Map<String, LiveAsset>,
        emPx: Float,
        density: Float,
    ) : this(source, available, padding, lineHeight, assets, emPx, density, { cell, inner ->
        val align = when (cell.alignment) {
            CellAlignment.CENTER -> TextAlign.Center
            CellAlignment.RIGHT -> TextAlign.Right
            else -> TextAlign.Start
        }
        measurer.measure(
            AnnotatedString(cell.label),
            style.copy(textAlign = align, fontWeight = if (cell.header) FontWeight.Bold else style.fontWeight),
            constraints = Constraints.fixedWidth(inner),
        )
    })

    private class Cell(val source: WritingCell, val text: TextLayoutResult?, val children: List<Grid>) {
        var picture = IntSize.Zero
        val height get() = text?.size?.height ?: picture.height
        var bounds = Rect.Zero
        var origin = Offset.Zero
    }
    private class Grid(val cells: List<Cell>, val height: Float)
    private val grid: Grid
    val lines: Int

    init {
        // A grid's key ends just before the final row/column pair. A nested grid
        // extends the parent cell's path with its ordinal among sibling tables.
        val groups = source.cells.groupBy { it.path.dropLast(2) }
        fun measure(key: List<Int>, width: Int): Grid {
            val entries = groups.getValue(key)
            val count = entries.maxOf { it.path.last() } + 1
            val cellWidth = width.toFloat() / count
            val pad = minOf(padding, (cellWidth / 4).toInt())
            val inner = (cellWidth.toInt() - 2 * pad).coerceAtLeast(1)
            val cells = entries.map { cell ->
                val children = generateSequence(0) { it + 1 }.map { cell.path + it }
                    .takeWhile { it in groups }.map { measure(it, inner) }.toList()
                val picture = cell.asset?.let { key -> assets[key]?.fit(inner, drawingScale(key, emPx, density)) }
                    ?: IntSize.Zero
                val text = if (picture.height > 0 || cell.label.isEmpty()) null else measureLabel(cell, inner)
                Cell(cell, text, children).also { it.picture = picture }
            }
            var y = 0f
            for (row in cells.groupBy { it.source.path[it.source.path.lastIndex - 1] }.values) {
                val height = row.maxOf { cell ->
                    val textHeight = cell.height
                    maxOf(lineHeight, textHeight + cell.children.sumOf { it.height.toInt() }) + 2 * pad
                }
                for (cell in row) {
                    val x = cell.source.path.last() * cellWidth
                    cell.bounds = Rect(x, y, x + cellWidth, y + height)
                    cell.origin = Offset(x + pad, y + pad)
                }
                y += height
            }
            return Grid(cells, y)
        }
        grid = measure(emptyList(), available)
        lines = ceil(grid.height / lineHeight).toInt().coerceAtLeast(1)
    }

    fun top(layout: TextLayoutResult, view: TransformedText): Float {
        val at = view.offsetMapping.originalToTransformed(source.start)
        return layout.getLineTop(layout.getLineForOffset(at))
    }

    private fun visit(grid: Grid, at: Offset, action: (Cell, Offset) -> Unit) {
        for (cell in grid.cells) {
            action(cell, at)
            var inner = at + cell.origin + Offset(0f, cell.height.toFloat())
            for (child in cell.children) {
                visit(child, inner, action)
                inner += Offset(0f, child.height)
            }
        }
    }

    fun hit(point: Offset, top: Float): WritingCell? {
        if (point.y < top || point.y >= top + grid.height) return null
        var selected: WritingCell? = null
        visit(grid, Offset(0f, top)) { cell, at ->
            if (cell.bounds.contains(point - at)) selected = cell.source
        }
        return selected
    }

    fun paint(canvas: DrawScope, colors: ColorScheme, top: Float) = with(canvas) {
        val border = Stroke(1.dp.toPx())
        visit(grid, Offset(0f, top)) { cell, at ->
            val corner = at + cell.bounds.topLeft
            if (cell.source.header) drawRect(colors.primary.copy(alpha = .08f), corner, cell.bounds.size)
            drawRect(colors.outlineVariant, corner, cell.bounds.size, style = border)
            cell.text?.let { drawText(it, topLeft = at + cell.origin) }
            if (cell.picture.height > 0) cell.source.asset?.let { key ->
                val image = assets[key]?.image ?: return@let
                val position = at + cell.origin
                drawImage(image, dstOffset = IntOffset(position.x.toInt(), position.y.toInt()), dstSize = cell.picture)
            }
        }
    }
}
