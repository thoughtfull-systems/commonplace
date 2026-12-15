package systems.thoughtfull.commonplace

import kotlinx.coroutines.runBlocking
import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

class LibraryTest {
    @get:Rule val data = TemporaryFolder()

    @Test fun shareSubjectAndBody() {
        assertEquals("Title\n\nText", sharedText("Title", "Text"))
        assertEquals("Title\nText", sharedText("Title", "Title\nText"))
        assertEquals("Title", sharedText("Title", null))
        assertEquals("🚲", sharedText(null, "🚲"))
    }

    @Test fun offlineCaptureEditAndProcess() = runBlocking {
        Library(data.newFolder()).use { app ->
            val personal = app.status().captureSpace
            val work = app.call("create_space", "name" to "Work").getString("id")
            app.call("default", "space" to work)
            val memo = app.capture("# Work log\n\nΔ")
            assertEquals(work, memo.space)
            assertEquals("Work log", memo.title)
            assertTrue(memo.inbox)
            assertTrue(app.list("inbox", personal, "").isEmpty())
            assertEquals(memo, app.list("inbox", work, "").single())
            val edited = app.edit(memo.id, "# Work log\n\nDraft 🚲", memo.version)
            assertEquals(edited, app.get(memo.id))
            assertEquals(edited, app.list(text = "Draft").single())
            val stale = runCatching { app.edit(memo.id, "stale", memo.version) }
            assertTrue(stale.isFailure)
            assertEquals(edited, app.get(memo.id))
            app.process(memo.id, false)
            assertTrue(app.list("inbox", null, "").isEmpty())
            assertFalse(app.get(memo.id).inbox)
            app.process(memo.id, true)
            assertEquals(memo.uri, app.list("inbox", null, "").single().uri)
        }
    }
}
