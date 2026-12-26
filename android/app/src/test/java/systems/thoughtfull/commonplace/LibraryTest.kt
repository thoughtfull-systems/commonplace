package systems.thoughtfull.commonplace

import kotlinx.coroutines.runBlocking
import org.json.JSONObject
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

    @Test fun providerFilenamesAreLabels() {
        assertEquals("Attachment", displayFilename(null))
        assertEquals("Attachment", displayFilename(".."))
        assertEquals("Résumé.pdf", displayFilename("../../folder\\\nRésumé.pdf"))
    }

    @Test fun syncWorkerWaitsForFullCopiesButLeavesOnDemandFilesRemote() {
        val peer = Peer("laptop", 100, "", attachmentMode = "full")
        fun space(remote: Peer) = Space("home", "Home", listOf(remote), total = 1)
        assertFalse(space(peer).caughtUp(100))
        val pending = peer.copy(attachmentsSynced = 101)
        assertFalse(space(pending).caughtUp(100))
        val covered = space(pending.copy(attachmentsComplete = true))
        assertTrue(covered.caughtUp(100))
        assertFalse(covered.copy(attachmentMode = "full").caughtUp(100))
        assertTrue(covered.copy(attachmentMode = "full", available = 1).caughtUp(100))
    }

    @Test fun importTriageAndReviewFileOffline() = runBlocking {
        val library = data.newFolder()
        val bytes = ByteArray(128 * 1024 + 1) { it.toByte() }
        val file = data.newFile().apply { writeBytes(bytes) }
        val id = Library(library).use { app ->
            val work = app.call("create_space", "name" to "Work").getString("id")
            app.call("default", "space" to work)
            app.attachmentMode(work, "on-demand")
            val note = app.importFile(file, "Reading.pdf", "application/pdf")
            assertTrue(file.delete())
            assertEquals(work, note.space)
            assertEquals("file", note.kind)
            assertEquals("Reading.pdf", note.body)
            assertFalse(note.inbox)
            assertTrue(app.list("inbox").isEmpty())
            assertEquals(note, app.list(kind = "file", inInbox = false).single())
            val attachment = requireNotNull(note.attachment)
            assertEquals("Reading.pdf", attachment.name)
            assertEquals("application/pdf", attachment.mime)
            assertEquals(bytes.size.toLong(), attachment.size)
            assertTrue(attachment.available)
            val filter = JSONObject().put("kind", "file")
            assertEquals(note.id, app.queue(filter).single().id)
            app.process(note.id, inbox = true)
            assertTrue(app.queue(filter).isEmpty())
            val processed = app.triage(note.id, note.version, "# Read this\nNotes", "keep")
            assertEquals("Read this", processed.title)
            assertEquals(attachment, processed.attachment)
            assertEquals(note.id, app.list(kinds = listOf("memo", "file"), inInbox = false).single().id)
            assertEquals(note.id, app.queue(filter).single().id)
            note.id
        }
        Library(library).use { app ->
            val work = app.status().spaces.single { it.name == "Work" }
            assertEquals("on-demand", work.attachmentMode)
            assertEquals(1, work.total)
            assertEquals(1, work.available)
            assertArrayEquals(bytes, app.openFile(id).readBytes())
        }
    }

    @Test fun memoWithEmbeddedPhotoOpensForReading() = runBlocking {
        Library(data.newFolder()).use { app ->
            val photo = app.importFile(data.newFile("cup.png"), mime = "image/png")
            val embed = "![[${photo.id}]]"
            val note = app.create("memo", "Photo\n\n$embed\n")
            assertTrue(note.opensInPreview)
            assertEquals("\n$embed\n", note.previewSource(note.body))
            assertEquals(embed, note.previewSource(embed))
            assertFalse(app.create("memo", "Photo\n[[${photo.id}]]").opensInPreview)
            assertFalse(app.create("memo", "Example\n`$embed`").opensInPreview)
        }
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
