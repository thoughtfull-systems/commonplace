package systems.thoughtfull.commonplace

import android.content.Intent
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
