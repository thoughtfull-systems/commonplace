package systems.thoughtfull.commonplace

import androidx.compose.material3.ColorScheme
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.clipRect
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.TextMeasurer
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.drawText
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.TransformedText
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import kotlin.math.ceil
import systems.thoughtfull.commonplace.core.Alignment as CellAlignment
import systems.thoughtfull.commonplace.core.WritingBlock
import systems.thoughtfull.commonplace.core.WritingCell
import systems.thoughtfull.commonplace.core.WritingTable

internal fun WritingBlock.styled(colors: ColorScheme) = buildAnnotatedString {
    append(text)
    for (run in styles) addStyle(run.look.span(colors), run.start, run.end)
}

// Let short columns give space to long ones. The grid stays at its natural
// width when it fits, and shares the remaining room among wrapping columns.
internal fun columnWidths(natural: List<Int>, available: Int): List<Int> {
    val widths = natural.toMutableList()
    var remaining = available
    var count = widths.size
    for (i in natural.indices.sortedBy { natural[it] }) {
        widths[i] = minOf(natural[i], (remaining / count).coerceAtLeast(1))
        remaining -= widths[i]
        count--
    }
    return widths
}

private fun WritingCell.align() = when (alignment) {
    CellAlignment.CENTER -> TextAlign.Center
    CellAlignment.RIGHT -> TextAlign.Right
    else -> TextAlign.Start
}

// Hold the previous cell picture while its replacement is decoding. The
// occurrence (table start, nested cell path, block index) owns this fallback,
// never the requested key. Two formerly different formulas can become equal.
internal class TablePictures {
    private data class Slot(val start: Int, val path: List<Int>, val index: Int)
    private data class Frame(val key: String, val asset: LiveAsset)
    private var ready = emptyMap<Slot, Frame>()

    fun resolve(tables: List<WritingTable>, assets: Map<String, LiveAsset>): Map<WritingBlock, LiveAsset> {
        // Entering a cell exposes the raw table temporarily. Keep the last
        // frame in this editor session until the table is projected again.
        if (tables.isEmpty()) return emptyMap()
        val next = mutableMapOf<Slot, Frame>()
        val pictures = java.util.IdentityHashMap<WritingBlock, LiveAsset>()
        for (table in tables) for (cell in table.cells) {
            for ((index, block) in cell.blocks.withIndex()) {
                val key = block.asset ?: continue
                val slot = Slot(table.start, cell.path, index)
                val asset = assets[key]
                val frame = if (asset != null) {
                    if (asset.image == null) continue // Completed failure: display the new source.
                    Frame(key, asset)
                } else {
                    // Match the renderer kind so inline and display math, and
                    // the larger diagram raster, retain their original scale.
                    ready[slot]?.takeIf { it.key.substringBefore('/') == key.substringBefore('/') } ?: continue
                }
                next[slot] = frame
                pictures[block] = frame.asset
            }
        }
        ready = next
        return pictures
    }
}

// A grid and all its descendants share the same geometry for painting and hit
// testing. Source paths, not the displayed glyphs, identify cells for editing.
internal class LiveTable(
    val source: WritingTable,
    available: Int,
    padding: Int,
    lineHeight: Int,
    pictures: Map<WritingBlock, LiveAsset> = emptyMap(),
    emPx: Float = 1f,
    density: Float = 1f,
    val inset: Int = 0,
    measure: (WritingCell, WritingBlock, Int) -> TextLayoutResult?,
) {
    constructor(
        source: WritingTable, available: Int, padding: Int, lineHeight: Int,
        style: TextStyle, measurer: TextMeasurer, pictures: Map<WritingBlock, LiveAsset>,
        emPx: Float, density: Float, colors: ColorScheme, inset: Int,
    ) : this(source, available, padding, lineHeight, pictures, emPx, density, inset, { cell, block, inner ->
        measurer.measure(
            block.styled(colors),
            style.copy(textAlign = cell.align(), fontWeight = if (cell.header) FontWeight.Bold else style.fontWeight),
            constraints = Constraints.fixedWidth(inner),
        )
    })

    internal class Part(
        val block: WritingBlock, val origin: Offset, val width: Int, val height: Int,
        val text: TextLayoutResult?, val image: LiveAsset?, val nested: Grid?,
        val markers: List<TextLayoutResult?>, val step: Float,
    )
    internal class Cell(val source: WritingCell, val parts: List<Part>, val bounds: Rect)
    internal class Grid(val cells: List<Cell>, val width: Int, val height: Int)
    internal val grid: Grid
    val lines: Int

    init {
        val groups = source.cells.groupBy { it.path.dropLast(2) }
        val gap = padding.coerceAtLeast(1)
        fun layout(key: List<Int>, width: Int): Grid {
            val entries = groups.getValue(key)
            val count = entries.maxOf { it.path.last() } + 1
            val pad = minOf(padding, width / (4 * count))
            val natural = MutableList(count) { minOf(width, 2 * pad + lineHeight) }
            val labels = java.util.IdentityHashMap<WritingBlock, TextLayoutResult>()
            for (cell in entries) for (block in cell.blocks) {
                val column = cell.path.last()
                val inner = (width - 2 * pad).coerceAtLeast(1)
                val image = pictures[block]?.fit(inner, drawingScale(block.asset.orEmpty(), emPx, density))
                val need = when {
                    block.grid != null || block.rule -> width
                    image != null && image.width > 0 -> image.width
                    block.text.isBlank() -> 0
                    else -> {
                        val measured = measure(cell, block, inner)
                        if (measured != null) labels[block] = measured
                        measured?.multiParagraph?.maxIntrinsicWidth?.let { ceil(it).toInt() } ?: inner
                    }
                }
                natural[column] = maxOf(natural[column], need + block.prefixes.size * lineHeight + 2 * pad)
            }
            val widths = columnWidths(natural, width)
            val left = widths.runningFold(0, Int::plus)
            val cells = mutableListOf<Cell>()
            var y = 0
            for (row in entries.groupBy { it.path[it.path.lastIndex - 1] }.values) {
                var height = lineHeight + 2 * pad
                val contents = row.map { cell ->
                    val column = cell.path.last()
                    val inner = (widths[column] - 2 * pad).coerceAtLeast(1)
                    var top = pad
                    val parts = cell.blocks.map { block ->
                        val step = minOf(lineHeight.toFloat(), inner.toFloat() / (block.prefixes.size + 1))
                        val inset = (step * block.prefixes.size).toInt()
                        val room = (inner - inset).coerceAtLeast(1)
                        val markers = block.prefixes.map { marker ->
                            if (marker.isEmpty() || marker == ">") null
                            else measure(cell.copy(alignment = CellAlignment.LEFT), block.copy(text = marker, styles = emptyList()),
                                step.toInt().coerceAtLeast(1))
                        }
                        val child = block.grid?.let { layout(cell.path + it, room) }
                        val picture = pictures[block]
                        val scale = drawingScale(block.asset.orEmpty(), emPx, density)
                        val fit = picture?.fit(room, scale)
                        val text = if (fit != null || block.text.isEmpty()) null else
                            labels[block]?.takeIf { it.size.width == room } ?: measure(cell, block, room)
                        val w = child?.width ?: fit?.width ?: room
                        val h = child?.height ?: fit?.height ?: text?.size?.height ?: lineHeight
                        val shift = when (cell.alignment) {
                            CellAlignment.RIGHT -> room - w
                            CellAlignment.CENTER -> (room - w) / 2
                            else -> 0
                        }
                        val position = Offset((pad + inset + shift).toFloat(), top.toFloat())
                        top += h + gap
                        Part(block, position, w, h, text, picture, child, markers, step)
                    }
                    height = maxOf(height, top - gap + pad)
                    parts
                }
                for ((cell, parts) in row.zip(contents)) {
                    val column = cell.path.last()
                    val box = Rect(left[column].toFloat(), y.toFloat(), left[column + 1].toFloat(), (y + height).toFloat())
                    cells.add(Cell(cell, parts, box))
                }
                y += height
            }
            return Grid(cells, left.last(), y)
        }
        grid = layout(emptyList(), (available - inset).coerceAtLeast(1))
        lines = ceil(grid.height.toFloat() / lineHeight).toInt().coerceAtLeast(1)
    }

    fun top(layout: TextLayoutResult, view: TransformedText): Float {
        val at = view.offsetMapping.originalToTransformed(source.start)
        return layout.getLineTop(layout.getLineForOffset(at))
    }

    private fun visit(grid: Grid, at: Offset, action: (Cell, Offset) -> Unit) {
        for (cell in grid.cells) {
            val corner = at + cell.bounds.topLeft
            action(cell, corner)
            for (part in cell.parts) part.nested?.let { visit(it, corner + part.origin, action) }
        }
    }

    fun hit(point: Offset, top: Float): WritingCell? {
        if (point.y < top || point.y >= top + grid.height) return null
        var selected: WritingCell? = null
        visit(grid, Offset(inset.toFloat(), top)) { cell, corner ->
            if (Rect(corner, cell.bounds.size).contains(point)) selected = cell.source
        }
        return selected
    }

    fun paint(canvas: DrawScope, colors: ColorScheme, top: Float) = with(canvas) {
        val border = Stroke(1.dp.toPx())
        visit(grid, Offset(inset.toFloat(), top)) { cell, corner ->
            if (cell.source.header) drawRect(colors.primary.copy(alpha = .08f), corner, cell.bounds.size)
            drawRect(colors.outlineVariant, corner, cell.bounds.size, style = border)
            clipRect(corner.x, corner.y, corner.x + cell.bounds.width, corner.y + cell.bounds.height) {
                for (part in cell.parts) {
                    val at = corner + part.origin
                    for ((i, prefix) in part.block.prefixes.withIndex()) {
                        val pos = at - Offset(part.step * (part.markers.size - i), 0f)
                        if (prefix == ">") {
                            drawRect(colors.outline, pos, Size(2.dp.toPx(), part.height.toFloat()))
                        } else part.markers[i]?.let { drawText(it, topLeft = pos) }
                    }
                    if (part.block.rule) {
                        val y = at.y + part.height / 2f
                        drawLine(colors.outlineVariant, Offset(at.x, y), Offset(at.x + part.width, y), border.width)
                    }
                    part.text?.let { drawText(it, topLeft = at) }
                    part.image?.image?.let { image ->
                        val size = IntSize(part.width, part.height)
                        if (colors.surface.luminance() < .4f) drawRect(Color.White, at, Size(part.width.toFloat(), part.height.toFloat()))
                        drawImage(image, dstOffset = IntOffset(at.x.toInt(), at.y.toInt()), dstSize = size)
                    }
                }
            }
        }
    }
}
