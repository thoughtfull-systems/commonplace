package systems.thoughtfull.commonplace

import java.io.File
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.delay
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Assume.assumeTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

/**
 * Optional cross-client smoke test. The Android repository talks to the real generated
 * UniFFI bridge on the host, with two temporary libraries. No attached phone is used.
 */
class BridgeSyncTest {
    @get:Rule val data = TemporaryFolder()

    private val program = System.getenv("COMMONPLACE_TEST_CLI").orEmpty()
    private val directory by lazy { data.newFolder("linux") }
    private fun command(vararg args: String) = ProcessBuilder(program, *args)
        .apply {
            environment()["COMMONPLACE_HOME"] = directory.absolutePath
            environment().remove("COMMONPLACE_PORT")
            environment().remove("DISPLAY")
            environment().remove("WAYLAND_DISPLAY")
        }

    private fun cli(vararg args: String): JSONObject {
        val process = command("--json", *args).redirectErrorStream(true).start()
        val result = process.inputStream.bufferedReader().readText()
        check(process.waitFor() == 0) { result }
        return JSONObject(result)
    }

    private suspend fun await(predicate: suspend () -> Boolean) {
        withTimeout(45_000) {
            while (!predicate()) delay(200)
        }
    }

    private suspend fun serve(block: suspend () -> Unit) {
        val instance = command("serve").inheritIO().start()
        try {
            await {
                check(instance.isAlive) { "Linux server exited during startup" }
                File(directory, "instance.sock").exists()
            }
            await { cli("status").optString("network") == "ready" }
            block()
        } finally {
            // Shut down cleanly so the socket disappears before a subsequent start.
            runCatching { cli("stop") }
            if (!instance.waitFor(5, TimeUnit.SECONDS)) instance.destroyForcibly().waitFor()
        }
    }

    private fun paired(test: suspend (Library) -> Unit) = runBlocking {
        assumeTrue("Set COMMONPLACE_TEST_CLI to enable Linux peer tests", program.isNotEmpty())
        Library(data.newFolder("android")).use { phone ->
            await { phone.status().network == "ready" }
            serve {
                val ticket = cli("invite").getString("ticket")
                val joined = phone.call("join", "ticket" to ticket)
                assertEquals(joined.getString("id"), phone.status().captureSpace)
            }
            test(phone)
        }
    }

    @Test fun disconnectedCaptureAndLinuxEdit() = paired { phone ->
        val memo = phone.capture("Offline capture ↑")
        assertTrue(memo.inbox)
        serve {
            cli("sync")
            phone.call("sync")
            await { cli("inbox").getJSONArray("notes").optJSONObject(0)?.getString("id") == memo.id }
            val change = "Linux CLI edit ↓"
            val edited = cli("edit", memo.id, "--expected", memo.version, change)
            await { phone.get(memo.id).version == edited.getString("version") }
            assertEquals(change, phone.get(memo.id).body)
        }
    }

    @Test fun fetchOnlyOnOpenThenSyncFullCopies() = paired { phone ->
        val space = phone.status().captureSpace
        phone.attachmentMode(space, "on-demand")
        val source = data.newFile("notes.pdf").apply { writeBytes(ByteArray(300_001) { it.toByte() }) }
        serve {
            val id = cli("import", source.absolutePath).getString("id")
            phone.call("sync")
            await { phone.list(kind = "file", inInbox = false).any { it.id == id } }
            assertFalse(requireNotNull(phone.get(id).attachment).available)
            assertTrue(runCatching { phone.openFile(id, localOnly = true) }.isFailure)
            assertArrayEquals(source.readBytes(), phone.openFile(id).readBytes())
            assertTrue(requireNotNull(phone.get(id).attachment).available)
            source.appendText("New revision")
            val other = cli("import", source.absolutePath).getString("id")
            phone.attachmentMode(space, "full")
            phone.call("sync")
            await { phone.list(kind = "file", inInbox = false).any { it.id == other && it.attachment?.available == true } }
            assertArrayEquals(source.readBytes(), phone.openFile(other).readBytes())
            assertEquals(2, phone.status().spaces.single().available)
        }
    }

    private fun webClip(message: JSONObject): JSONObject {
        val host = command("firefox-host").start()
        val bytes = message.toString().toByteArray()
        host.outputStream.use {
            it.write(java.nio.ByteBuffer.allocate(4).order(java.nio.ByteOrder.nativeOrder()).putInt(bytes.size).array())
            it.write(bytes)
        }
        val reply = JSONObject(host.inputStream.readBytes().drop(4).toByteArray().decodeToString())
        assertEquals(0, host.waitFor())
        assertTrue(reply.toString(), reply.getBoolean("ok"))
        return reply.getJSONObject("clip")
    }

    @Test fun webPdfOpensOnDemandWithItsSource() = paired { phone ->
        phone.attachmentMode(phone.status().captureSpace, "on-demand")
        val source = "https://example.org/download?id=40#page=2"
        val pdf = "%PDF-1.4\n%%EOF\n".toByteArray()
        serve {
            val message = JSONObject().put("type", "import-web-clip")
                .put("clip", JSONObject().put("title", "Field guide").put("url", source))
                .put("pdf", java.util.Base64.getEncoder().encodeToString(pdf))
            val id = webClip(message).getString("note")
            phone.call("sync")
            await { phone.list(kind = "file").any { it.id == id } }
            val note = phone.get(id)
            assertFalse(note.inbox)
            assertFalse(note.opensInPreview)
            val file = requireNotNull(note.attachment)
            assertEquals(source, file.sourceUrl)
            assertEquals("Field guide.pdf", file.name)
            assertEquals("application/pdf", file.mime)
            assertFalse(file.available)
            assertArrayEquals(pdf, phone.openFile(id).readBytes())
        }
    }

    @Test fun transcriptSearchAndPlaybackLinksSurviveSync() = paired { phone ->
        val source = "https://www.youtube.com/watch?v=Fall_4-21Am&list=other"
        val target = "https://www.youtube.com/watch?v=Fall_4-21Am&t=3723"
        serve {
            val message = JSONObject().put("type", "import-web-clip")
                .put("clip", JSONObject().put("title", "Winter planting").put("url", source)
                    .put("body", JSONArray().put("## Transcript\n\n[1:02:03]($target) · Photoperiod affects the winter harvest.")))
                .put("images", JSONArray())
            val id = webClip(message).getString("note")
            phone.call("sync")
            await { phone.list(text = "Photoperiod").any { it.id == id } }
            val note = phone.get(id)
            assertTrue(note.opensInPreview)
            assertEquals(source, note.article?.url)
            val html = MarkdownHtml(phone.call("markdown", "body" to note.body)).body()
            assertTrue(html, html.contains("""<a href="https://www.youtube.com/watch?v=Fall_4-21Am&amp;t=3723">1:02:03</a>"""))
        }
    }

    @Test fun articleImagesSyncAndRenderOnDemand() = paired { phone ->
        phone.attachmentMode(phone.status().captureSpace, "on-demand")
        val png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII="
        serve {
            val message = JSONObject().put("type", "import-web-clip")
                .put("clip", JSONObject().put("title", "Morning reading")
                    .put("url", "https://example.org/reading")
                    .put("authors", JSONArray().put("Alex Gray"))
                    .put("body", JSONArray().put("Intro\n\n").put(JSONObject().put("image", 0).put("alt", "Coffee"))))
                .put("images", JSONArray().put(JSONObject().put("data", png)))
            val saved = webClip(message)
            val id = saved.getString("note")
            val image = saved.getJSONArray("images").getString(0)
            phone.call("sync")
            await { phone.list(kind = "article").any { it.id == id } }
            val note = phone.get(id)
            assertFalse(note.inbox)
            assertEquals("Alex Gray", note.article?.byline)
            assertEquals(listOf(image), note.links)
            assertTrue(phone.list(kind = "file").isEmpty())
            assertEquals(id, phone.get(image).owner)
            assertFalse(requireNotNull(phone.get(image).attachment).available)
            val page = MarkdownHtml(phone.call("markdown", "body" to note.body))
            val html = page.body()
            assertTrue(html, html.contains("commonplace-image://attachment/$image"))
            assertEquals(image, page.imageId("commonplace-image://attachment/$image"))
            assertNull(page.imageId("https://example.org/reading"))
            assertArrayEquals(java.util.Base64.getDecoder().decode(png), phone.openFile(image).readBytes())
            phone.call("promote_image", "id" to image)
            await { cli("list", "--kind", "file").getJSONArray("notes").length() == 1 }
        }
    }

    @Test fun offlineAndroidImportReplicatesToLinux() = paired { phone ->
        val space = phone.status().captureSpace
        phone.attachmentMode(space, "on-demand")
        val source = data.newFile("capture.txt").apply { writeBytes(ByteArray(200_001) { (it % 7).toByte() }) }
        val file = phone.importFile(source, "capture.txt", "text/plain")
        assertFalse(file.inbox)
        assertTrue(requireNotNull(file.attachment).available)
        assertEquals(1, phone.status().spaces.single().unconfirmed)
        serve {
            phone.call("sync")
            cli("sync")
            await {
                cli("list", "--kind", "file").getJSONArray("notes").optJSONObject(0)?.let {
                    it.getString("id") == file.id && it.optBoolean("file-available") && !it.optBoolean("inbox")
                } == true
            }
            val opened = cli("open-file", file.id).getString("path")
            assertArrayEquals(source.readBytes(), File(opened).readBytes())
            await { phone.status().spaces.single().unconfirmed == 0 }
        }
    }

    @Test fun readingPositionAndNotesPaneSyncWithoutChangingTheBody() = runBlocking {
        assumeTrue("Set COMMONPLACE_TEST_CLI to enable peer tests", program.isNotEmpty())
        Library(data.newFolder("first")).use { first ->
            Library(data.newFolder("second")).use { second ->
                await { first.status().network == "ready" && second.status().network == "ready" }
                val invitation = first.call("invite", "space" to first.status().captureSpace)
                second.call("join", "ticket" to invitation.getString("ticket"))
                val source = data.newFile("reading.pdf").apply { writeText("%PDF-1.4\n") }
                val pdf = first.importFile(source, mime = "application/pdf")
                val position = PdfPosition(7, 617_000)
                first.pdfPosition(pdf, position)
                first.pdfNotesVisible(pdf, true)
                first.call("sync")
                await { second.list(kind = "file").any { it.id == pdf.id } }
                await { second.pdfPosition(pdf) == position && second.pdfNotesVisible(pdf) }
                val next = PdfPosition(14, 321_000)
                second.pdfPosition(pdf, next)
                second.call("sync")
                await { first.pdfPosition(pdf) == next }
                assertTrue(first.pdfNotesVisible(pdf))
                assertEquals(pdf.version, first.get(pdf.id).version)
                assertEquals(pdf.modified, second.get(pdf.id).modified)
            }
        }
    }

    @Test fun offlinePdfHighlightReplicatesAndCanBeEditedOnLinux() = paired { phone ->
        val source = data.newFile("reading.pdf").apply { writeText("%PDF-1.4\n") }
        val pdf = phone.importFile(source, mime = "application/pdf")
        val selection = PdfSelection("Read this passage", listOf(PdfBox(100_000, 200_000, 450_000, 250_000)))
        val note = phone.saveHighlight(pdf, 2, selection)
        assertFalse(note.inbox)
        serve {
            phone.call("sync")
            cli("sync")
            await { cli("list", "--kind", "highlight").getJSONArray("notes").length() == 1 }
            val synced = cli("get", note.id).note()
            assertEquals(note.highlight, synced.highlight)
            assertEquals(note.body, synced.body)
            assertTrue(synced.body.contains("[[${pdf.id}#highlight-${note.id}|Show in PDF"))
            cli("edit", note.id, "Commentary from Linux")
            await { phone.get(note.id).body == "Commentary from Linux" }
            assertEquals(selection.quote, phone.pdfHighlights(pdf).single().highlight?.quote)
            cli("trash", note.id)
            await { phone.pdfHighlights(pdf).isEmpty() }
        }
    }

    @Test fun spaceNamesSyncAndPairedDeviceNamesStayLocal() = paired { phone ->
        val original = phone.status()
        val space = original.captureSpace
        val linux = original.spaces.single().peers.single().device
        phone.call("rename_space", "space" to space, "name" to "Studio")
        phone.call("rename_device", "device" to linux, "name" to "Laptop")
        assertEquals("Laptop", phone.status().spaces.single().peers.single().name)
        serve {
            phone.call("sync")
            await {
                cli("status").getJSONArray("spaces").getJSONObject(0).getString("name") == "Studio"
            }
            val linuxSpace = cli("status").getJSONArray("spaces").getJSONObject(0)
            assertEquals(space, linuxSpace.getString("id"))
            assertTrue(linuxSpace.getJSONArray("peers").getJSONObject(0).isNull("name"))
            cli("rename-device", original.device, "Phone")
            cli("rename-space", space, "Workshop")
            await { phone.status().spaceName(space) == "Workshop" }
            assertEquals("Laptop", phone.status().spaces.single().peers.single().name)
        }
    }

    @Test fun offlineProjectMoveAndLinuxCompletion() = paired { phone ->
        val memo = phone.capture("Repair the deck")
        val source = phone.create("memo", "Plans\n[Deck](${memo.uri})")
        var destination = ""
        serve {
            destination = cli("create-space", "Other").getString("id")
            phone.call("join", "ticket" to cli("invite", destination).getString("ticket"))
            phone.call("sync")
            await { cli("backlinks", memo.id).getJSONArray("notes").length() == 1 }
        }
        phone.convert(memo.id, "task")
        phone.convert(memo.id, "project")
        val step = phone.create("task", "Measure", memo.id)
        phone.move(memo.id, destination)
        serve {
            phone.call("sync")
            cli("sync")
            await { cli("execute", "--space", destination).getJSONArray("notes").optJSONObject(0)?.getString("id") == memo.id }
            assertEquals(destination, cli("get", step.id).getString("space"))
            assertEquals(source.id, cli("backlinks", memo.id).getJSONArray("notes").getJSONObject(0).getString("id"))
            cli("complete", step.id)
            await { phone.get(step.id).completed }
            assertEquals(memo.id, phone.list("plan").single().id)
        }
    }

    @Test fun weeklyRoutineAcrossDevices() = paired { phone ->
        val rule = Rule("2032-01-31", "keep", 1, "month", 0, 0)
        val series = phone.saveSeries(rule, "Monthly bills")
        val task = phone.list(series = series.id).single()
        val journal = phone.journal("Daily log", JSONArray("""[{"type":"number","label":"Hours"}]"""),
            JSONArray("""[{"time":"00:00"}]"""))
        val question = journal.questions.rows().single().getString("id")
        val prompt = phone.prompts().single()
        val entry = phone.entry(journal.id, "Offline entry", JSONObject().put(question, 7.5), prompt.date, prompt.id)
        val memo = phone.create("memo", "Revision")
        phone.call("save_filter", "name" to "Local", "filter" to JSONObject().put("kind", "memo"))
        val rating = phone.rate(memo.id, "writing", "fruitful")
        serve {
            phone.call("sync")
            cli("sync")
            await { cli("list", "--series", series.id).getJSONArray("notes").length() == 1 }
            val synced = cli("list", "--journal", journal.id).getJSONArray("notes").getJSONObject(0)
            assertEquals(entry.id, synced.getString("id"))
            assertEquals(7.5, synced.getJSONObject("answers").getDouble(question), 0.0)
            assertEquals(0, cli("prompts").getJSONArray("prompts").length())
            assertEquals(rating.reviewOn, cli("get", memo.id).getString("review-on"))
            assertEquals(1, cli("history", memo.id).getJSONArray("history").length())
            assertEquals(0, cli("filters").getJSONArray("filters").length())
            cli("complete", task.id)
            await { phone.list(series = series.id).size == 2 }
            val next = phone.list(series = series.id).single { !it.completed }
            assertEquals("2032-02-29", next.recurrenceOn)
            val linuxIds = cli("list", "--series", series.id).getJSONArray("notes")
            assertEquals(2, linuxIds.length())
            assertTrue((0 until linuxIds.length()).any { linuxIds.getJSONObject(it).getString("id") == next.id })
        }
    }
}
