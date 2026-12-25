package systems.thoughtfull.commonplace

import org.json.JSONArray
import org.json.JSONObject
import kotlin.math.roundToInt

internal const val PAGE_SCALE = 1_000_000

data class PdfBox(val left: Int, val top: Int, val right: Int, val bottom: Int) {
    fun contains(x: Int, y: Int) = x in left..right && y in top..bottom
    fun array() = JSONArray().put(left).put(top).put(right).put(bottom)

    companion object {
        fun from(x1: Int, y1: Int, x2: Int, y2: Int): PdfBox? {
            val left = minOf(x1, x2).coerceIn(0, PAGE_SCALE)
            val top = minOf(y1, y2).coerceIn(0, PAGE_SCALE)
            val right = maxOf(x1, x2).coerceIn(0, PAGE_SCALE)
            val bottom = maxOf(y1, y2).coerceIn(0, PAGE_SCALE)
            return if (left < right && top < bottom) PdfBox(left, top, right, bottom) else null
        }
    }
}

data class PdfHighlight(
    val source: String, val blob: String, val page: Int, val quote: String, val boxes: List<PdfBox>,
) {
    fun target(id: String) = "$source#highlight-$id"

    companion object {
        fun read(note: JSONObject): PdfHighlight? {
            val source = note.text("pdf-source") ?: return null
            val blob = note.text("pdf-blob") ?: return null
            val boxes = note.optJSONArray("pdf-rectangles") ?: return null
            val rects = List(boxes.length()) { index ->
                val coords = boxes.optJSONArray(index) ?: return@List null
                PdfBox.from(coords.optInt(0), coords.optInt(1), coords.optInt(2), coords.optInt(3))
            }.filterNotNull()
            if (rects.isEmpty()) return null
            return PdfHighlight(source, blob, note.optInt("pdf-page", 1), note.text("pdf-quote").orEmpty(), rects)
        }
    }
}

internal data class NoteTarget(val id: String, val highlight: String?)
internal fun Note.destination(target: String) =
    if (highlight != null && target == highlight.source) highlight.target(id) else target

internal fun noteTarget(value: String): NoteTarget {
    val raw = value.removePrefix("commonplace:note/")
    val fragment = raw.substringAfter('#', "")
    return NoteTarget(raw.substringBefore('#'), fragment.takeIf { it.startsWith("highlight-") }
        ?.removePrefix("highlight-")?.takeIf { it.isNotBlank() })
}

internal data class PdfPosition(val page: Int, val top: Int)
internal data class PdfSelection(val quote: String, val boxes: List<PdfBox>)
internal val Attachment.isPdf: Boolean
    get() = mime.equals("application/pdf", true) || mime.equals("application/x-pdf", true) || name.endsWith(".pdf", true)

internal suspend fun Library.pdfNotesVisible(note: Note, visible: Boolean? = null) =
    call("pdf_position", "id" to note.id, "blob" to requireNotNull(note.attachment).blob,
        "notes-visible" to visible).optBoolean("notes-visible")

internal suspend fun Library.pdfPosition(note: Note, save: PdfPosition? = null): PdfPosition {
    val response = call("pdf_position", "id" to note.id, "blob" to requireNotNull(note.attachment).blob,
        "page" to save?.page, "top" to save?.top)
    return PdfPosition(response.optInt("page", 1), response.optInt("top", 0))
}

internal suspend fun Library.pdfHighlights(note: Note) =
    call("pdf_highlights", "id" to note.id, "blob" to requireNotNull(note.attachment).blob)
        .objects("notes") { it.note() }.filter { it.highlight != null }

internal suspend fun Library.saveHighlight(note: Note, page: Int, selection: PdfSelection) =
    call("pdf_highlight", "id" to note.id, "blob" to requireNotNull(note.attachment).blob,
        "page" to page, "quote" to selection.quote,
        "rectangles" to JSONArray().apply { selection.boxes.forEach { put(it.array()) } }).note()

// Page coordinates remain independent of display density, bitmap resolution and zoom.
internal fun normalized(point: Float, length: Float): Int =
    if (length <= 0f) 0 else ((point / length).coerceIn(0f, 1f) * PAGE_SCALE).roundToInt()

internal fun pixels(point: Int, length: Float): Float = point.toFloat() / PAGE_SCALE * length

// Avoid rasterizing at every intermediate pinch scale.
internal fun pdfRasterWidth(width: Int, zoom: Float) =
    (((width * zoom).roundToInt() + 383) / 384 * 384).coerceIn(768, 3072)

internal data class PdfView(val top: Int = 0, val left: Int = 0, val zoom: Float = 1f) {
    // Vertical motion belongs to the continuous list. Keep the same
    // normalized top edge across zoom levels and width changes.
    fun transform(width: Float, scale: Float, pan: Float = 0f): PdfView {
        val next = (zoom * scale).coerceIn(1f, 5f)
        val center = width / 2f
        val x = (pixels(left, width * zoom) + center) * (next / zoom) - center - pan
        val offset = x.coerceIn(0f, width * next - width)
        return copy(left = normalized(offset, width * next), zoom = next)
    }

    fun pageX(point: Float, width: Float) =
        normalized(point + pixels(left, width * zoom), width * zoom)
}
