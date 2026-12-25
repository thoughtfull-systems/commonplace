package systems.thoughtfull.commonplace

import kotlinx.coroutines.runBlocking
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

class PdfTest {
    @get:Rule val data = TemporaryFolder()

    @Test fun routesRetainOnlyHighlightAnchors() {
        assertEquals(NoteTarget("id", "mark"), noteTarget("commonplace:note/id#highlight-mark"))
        assertEquals(NoteTarget("id", "mark"), noteTarget("id#highlight-mark"))
        assertEquals(NoteTarget("id", null), noteTarget("id#other"))
        assertEquals(NoteTarget("id", null), noteTarget("id#highlight-"))
        assertEquals(NoteTarget("id", null), noteTarget("id"))
    }

    @Test fun selectionGeometryFollowsPageAcrossZoomAndPan() {
        val area = requireNotNull(PdfBox.from(750_000, 400_000, 120_000, 190_000))
        assertEquals(PdfBox(120_000, 190_000, 750_000, 400_000), area)
        assertNull(PdfBox.from(120, 200, 120, 900))
        assertEquals(PdfBox(0, 50, PAGE_SCALE, 170), PdfBox.from(-100, 50, PAGE_SCALE + 70, 170))
        val original = PdfView(top = 285_000)
        val zoomed = original.transform(400f, 2f)
        assertEquals(original.pageX(200f, 400f), zoomed.pageX(200f, 400f))
        assertTrue(area.contains(zoomed.pageX(200f, 400f), zoomed.top))
        assertEquals(228f, pixels(zoomed.top, 800f), .01f)
        assertEquals(456f, pixels(zoomed.top, 1600f), .01f)
        val clamped = zoomed.transform(400f, 1f, -8000f)
        assertEquals(PAGE_SCALE, clamped.pageX(400f, 400f))
        assertEquals(original, clamped.transform(400f, .5f))
        assertEquals(0, normalized(10f, 0f))
        assertEquals(pdfRasterWidth(1080, 1f), pdfRasterWidth(1080, 1.01f))
        assertTrue(pdfRasterWidth(1080, 2f) > pdfRasterWidth(1080, 1f))
        assertEquals(3072, pdfRasterWidth(1920, 5f))
    }

    @Test fun highlightRoundTripAndReadingPosition() = runBlocking {
        val root = data.newFolder()
        val source = data.newFile("Pages.pdf").apply { writeText("%PDF-1.4\n") }
        val position = PdfPosition(4, 520_300)
        val selection = PdfSelection("Some text", listOf(PdfBox(11, 22, 33, 44), PdfBox(55, 66, 77, 88)))
        val pdf = Library(root).use { library ->
            val file = library.importFile(source, mime = "application/pdf")
            assertEquals(PdfPosition(1, 0), library.pdfPosition(file))
            assertEquals(position, library.pdfPosition(file, position))
            assertFalse(library.pdfNotesVisible(file))
            assertTrue(library.pdfNotesVisible(file, true))
            assertEquals(position, library.pdfPosition(file))
            val note = library.saveHighlight(file, position.page, selection)
            val highlight = requireNotNull(note.highlight)
            assertEquals(file.space, note.space)
            assertEquals(file.id, highlight.source)
            assertEquals(file.attachment?.blob, highlight.blob)
            assertEquals(selection.quote, highlight.quote)
            assertEquals(selection.boxes, highlight.boxes)
            val link = "commonplace:note/" + highlight.target(note.id)
            assertEquals(NoteTarget(file.id, note.id), noteTarget(link))
            assertEquals(highlight.target(note.id), note.destination(file.id))
            assertEquals(file.id + "#other", note.destination(file.id + "#other"))
            assertEquals("elsewhere", note.destination("elsewhere"))
            assertTrue(note.body.contains("[[" + highlight.target(note.id) + "|Show in PDF"))
            assertEquals(note.id, library.pdfHighlights(file).single().id)
            assertEquals(note.id, library.queue(JSONObject().put("kind", "highlight")).single().id)
            val area = library.saveHighlight(file, 1, PdfSelection("", listOf(PdfBox(1, 2, 100, 200))))
            assertEquals("", area.highlight?.quote)
            assertEquals(file.version, library.get(file.id).version)
            file
        }
        Library(root).use { library ->
            assertEquals(position, library.pdfPosition(pdf))
            assertTrue(library.pdfNotesVisible(pdf))
            assertEquals(listOf(1, 4), library.pdfHighlights(pdf).map { it.highlight?.page })
        }
    }
}
