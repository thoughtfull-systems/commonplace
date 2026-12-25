package systems.thoughtfull.commonplace

import android.content.Intent
import android.graphics.Color
import android.graphics.Paint
import android.graphics.pdf.PdfDocument
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import kotlinx.coroutines.runBlocking
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import systems.thoughtfull.commonplace.core.Mobile

@RunWith(AndroidJUnit4::class)
class BridgeTest {
    @Test fun renderPdfAndSelectAnArea() = runBlocking {
        val cache = InstrumentationRegistry.getInstrumentation().targetContext.cacheDir
        val source = File.createTempFile("pages", ".pdf", cache)
        try {
            val document = PdfDocument()
            try {
                for (number in 1..2) {
                    val page = document.startPage(PdfDocument.PageInfo.Builder(400, 600, number).create())
                    if (number == 1) {
                        page.canvas.drawText("Reading", 20f, 46f, Paint().apply { textSize = 20f })
                    } else {
                        page.canvas.drawRect(50f, 50f, 350f, 550f, Paint().apply { color = Color.RED })
                    }
                    document.finishPage(page)
                }
                source.outputStream().use { document.writeTo(it) }
            } finally {
                document.close()
            }
            assertEquals(2, source.pdfPageCount())
            val image = source.renderPdf(2)
            assertEquals(Color.RED, image.getPixel(image.width / 2, image.height / 2))
            val area = source.pdfSelection(2, 750_000, 740_000, 120_000, 190_000)
            assertEquals(listOf(PdfBox(120_000, 190_000, 750_000, 740_000)), area.boxes)
            val selected = source.pdfSelection(1, 50_000, 60_000, 225_000, 70_000)
            assertTrue(selected.boxes.isNotEmpty())
        } finally {
            source.delete()
        }
    }

    @Test fun uriRoundTripGrantsReadAccessToACopy() = runBlocking {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val root = File(context.cacheDir, "test-" + java.util.UUID.randomUUID())
        val source = File.createTempFile("original", ".txt", context.cacheDir).apply { writeText("Offline 🚲") }
        try {
            Library(root).use { app ->
                assertEquals("on-demand", app.status().spaces.single().attachmentMode)
                val original = app.importFile(source, "Shared.txt", "text/plain")
                val intent = context.externalFileIntent(app.openFile(original.id),
                    requireNotNull(original.attachment), share = true)
                assertEquals(Intent.ACTION_SEND, intent.action)
                assertEquals(Intent.FLAG_GRANT_READ_URI_PERMISSION, intent.flags)
                val uri = requireNotNull(intent.clipData?.getItemAt(0)?.uri)
                assertEquals("content", uri.scheme)
                source.writeText("Changed")
                val note = app.importUri(context, uri)
                assertEquals("Shared.txt", note.attachment?.name)
                assertEquals("Offline 🚲", app.openFile(note.id).readText())
            }
        } finally {
            source.delete()
            root.deleteRecursively()
        }
    }

    @Test fun nativeCaptureSurvivesReopening() {
        val cache = InstrumentationRegistry.getInstrumentation().targetContext.cacheDir
        val root = File(cache, "test-" + java.util.UUID.randomUUID())
        val id = Mobile(root.path).use {
            JSONObject(it.request("""{"op":"capture","body":"From Android 🚲"}""")).getString("id")
        }
        Mobile(root.path).use {
            val memo = JSONObject(it.request("""{"op":"get","id":"$id"}"""))
            assertTrue(memo.getBoolean("inbox"))
            assertEquals("From Android 🚲", memo.getString("body"))
        }
    }
}
