package systems.thoughtfull.commonplace

import androidx.compose.material3.lightColorScheme
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.unit.*
import systems.thoughtfull.commonplace.core.WritingKey
import systems.thoughtfull.commonplace.core.WritingSession
import kotlinx.coroutines.runBlocking
import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

class WorkEditorTest {
    @get:Rule val data = TemporaryFolder()

    // The same title, notes and undo sequence as desktop/work/tests.rs.
    @Test fun theNotesHintStartsOneBodyAndSharesTheTitleUndoStack() {
        val title = "Kitchen garden"
        val task = TextFieldValue(title, TextRange(title.length))
        assertTrue(offerNotes(task, true))
        assertFalse(offerNotes(TextFieldValue("   "), false))
        WritingSession(title).use { editor ->
            editor.show(title.length, title.length, true)
            val blank = editor.startNotes(task)
            assertEquals(title + "\n", blank.text)
            assertEquals(TextRange(title.length + 1), blank.selection)
            assertFalse(offerNotes(blank, true))
            assertTrue(offerNotes(blank, false))
            assertEquals(blank, editor.startNotes(blank.copy(selection = TextRange.Zero)))
            val end = blank.text.length
            val notes = editor.input(end, end, "Check for shade.", true).field()
            assertEquals("Kitchen garden\nCheck for shade.", notes.text)
            assertFalse(offerNotes(notes, false))
            assertEquals(notes, editor.startNotes(notes))
            fun undo() = editor.command(WritingKey.UNDO, false, -1, "", "")!!.source
            assertEquals(blank.text, undo())
            assertEquals(title, undo())
        }
    }

    @Test fun controlRowsAreDisplayOnlyAndListTypingDoesNotShiftTheBody() {
        val title = "What? 🌱"
        val before = title + "\nthese are\n- notes\n- what is even going on\n- "
        fun projection(source: String): Int {
            WritingSession(source).use { editor ->
                val raw = editor.show(source.length, source.length, true)
                    .render(source, lightColorScheme(), workTitle = true) { 0f }
                val view = raw.withWorkGap(source, 3)
                val start = title.length + 1
                val map = view.offsetMapping
                val body = map.originalToTransformed(start)
                assertEquals(title + "\n\n\n\n", view.text.text.take(body))
                for (at in body - 3..body) assertEquals(start, map.transformedToOriginal(at))
                for (at in 0..source.length) {
                    val shown = raw.offsetMapping.originalToTransformed(at)
                    assertEquals(shown + if (at < start) 0 else 3, map.originalToTransformed(at))
                }
                assertEquals(source.length, map.transformedToOriginal(view.text.length))
                return body
            }
        }
        val top = projection(before)
        for (text in listOf("t", "this", "this is", "this is\n- another")) {
            assertEquals(top, projection(before + text))
        }
    }

    @Test fun parentAndChildKeepIndependentHistoryAndSaveAgainstTheirOwnVersions() = runBlocking {
        Library(data.newFolder()).use { library ->
            val project = library.create("project", "Kitchen garden")
            val task = library.create("task", workTitleSource("  Buy seeds  "), project = project.id)
            val parent = EditorDraft(MemoDraft()).apply { receive(project, false) }
            val child = EditorDraft(MemoDraft()).apply { receive(task, false) }
            val selection = TextRange(9, 2)
            parent.value = parent.value.copy(selection = selection)
            WritingSession(child.value.text).use { editor ->
                val blank = editor.startNotes(child.value)
                child.value = editor.input(blank.selection.end, blank.selection.end, "Compare varieties.", true).field()
                child.flush(library)
                child.receive(library.get(task.id), false)
                assertEquals("Buy seeds\nCompare varieties.", child.value.text)
                assertEquals(1, child.revision)
                assertFalse(child.dirty)
                assertNotEquals(task.version, child.version)
                assertEquals(blank.text, editor.command(WritingKey.UNDO, false, -1, "", "")!!.source)
            }
            assertEquals(selection, parent.value.selection)
            assertEquals(project, library.get(project.id))
            val completed = library.update(task.id, "completed" to true)
            assertTrue(visibleProjectTasks(listOf(completed), false).isEmpty())
            assertEquals(listOf(completed), visibleProjectTasks(listOf(completed), true))
            assertEquals(listOf(completed), visibleProjectTasks(listOf(completed), false, task.id))
        }
    }

    @Test fun renameKeepsNotesAndRejectsAStaleTitle() = runBlocking {
        Library(data.newFolder()).use { library ->
            val task = library.create("task", "Buy seeds")
            val other = library.edit(task.id, "Buy seeds\nBring the seed list.", task.version)
            val body = renamedBody(task.body, other.body, "New task name")
            val saved = library.edit(task.id, body, other.version)
            assertEquals("New task name\nBring the seed list.", saved.body)
            assertNotEquals(other.version, saved.version)
            val remote = library.edit(task.id, "Remote change\nKeep this body.", saved.version)
            assertThrows(IllegalStateException::class.java) {
                renamedBody(saved.body, remote.body, "This draft must survive a conflict")
            }
            assertEquals(remote.body, library.get(task.id).body)
        }
    }

    @Test fun quickEntryEscapesMarkdownAndRenameOnlyReplacesTheFirstLine() {
        val title = "  # [x] *today* 🍎!  "
        val raw = "\\# \\[x\\] \\*today\\* 🍎\\!"
        assertEquals(raw, workTitleSource(title))
        assertEquals(raw + "\n\n  - keep\n", renamedBody("A", "A\n\n  - keep\n", title))
        assertThrows(IllegalArgumentException::class.java) { renamedBody("A", "A", "  ") }
    }

    @Test fun syncedTextMatchingTheDraftAdvancesItsVersionWithoutResettingUndo() = runBlocking {
        Library(data.newFolder()).use { library ->
            val note = library.create("memo", "First")
            val draft = EditorDraft(MemoDraft()).apply { receive(note, false) }
            draft.value = TextFieldValue("Same edit", TextRange(6, 2))
            val peer = library.edit(note.id, draft.value.text, note.version)
            val revision = draft.revision
            draft.receive(peer, false)
            assertFalse(draft.dirty)
            assertEquals(TextRange(6, 2), draft.value.selection)
            assertEquals(revision, draft.revision)
            assertEquals(peer.version, draft.version)
            draft.value = TextFieldValue("Next edit")
            draft.flush(library)
            assertEquals("Next edit", library.get(note.id).body)
        }
    }

    @Test fun aSyncedEditCannotReplaceADirtyInlineDraft() = runBlocking {
        Library(data.newFolder()).use { library ->
            val task = library.create("task", "Buy seeds")
            val child = EditorDraft(MemoDraft()).apply { receive(task, false) }
            child.value = TextFieldValue("Buy seeds\nCheck prices", TextRange(12))
            val remote = library.edit(task.id, "Buy seeds\nRemote notes", task.version)
            child.receive(remote, false)
            assertEquals(task.version, child.version)
            assertTrue(runCatching { child.flush(library) }.isFailure)
            assertTrue(child.dirty)
            assertEquals("Buy seeds\nCheck prices", child.value.text)
            assertEquals(TextRange(12), child.value.selection)
            assertEquals(remote.body, library.get(task.id).body)
        }
    }

    @Test fun waitingAndPrerequisitesReplaceEachOtherInOneEdit() = runBlocking {
        Library(data.newFolder()).use { library ->
            val task = library.create("task", "Sow seeds")
            val first = library.create("task", "Prepare beds")
            suspend fun change(fields: List<Pair<String, Any?>>): Note =
                library.update(task.id, *fields.toTypedArray())

            val paused = change(statusFields("someday"))
            assertEquals("Someday", paused.workStatus())
            val waiting = change(statusFields(waiting = "Rain"))
            assertEquals("active", waiting.status)
            assertEquals("Waiting for Rain", waiting.workStatus())
            assertEquals("Maybe", waiting.copy(status = "maybe").workStatus())
            val blocked = change(statusFields(blocker = first.id))
            assertNull(blocked.waiting)
            assertEquals(first.id, blocked.blocker)
            assertEquals("Waiting for task", blocked.workStatus())
            assertTrue(runCatching { library.update(first.id, *statusFields(blocker = task.id).toTypedArray()) }.isFailure)
            assertNull(library.get(first.id).blocker)
            val ready = change(statusFields())
            assertNull(ready.blocker)
            assertNull(ready.waiting)
            assertEquals("Active", ready.workStatus())
        }
    }

    @Test fun recoveringOneDraftLeavesTheOtherDraftAndBothRemoteEditsIntact() = runBlocking {
        Library(data.newFolder()).use { library ->
            val project = library.create("project", "Kitchen garden")
            val task = library.create("task", "Buy seeds", project = project.id)
            val parent = EditorDraft(MemoDraft()).apply { receive(project, false) }
            val child = EditorDraft(MemoDraft()).apply { receive(task, false) }
            parent.value = TextFieldValue("Project draft", TextRange(7, 1))
            child.value = TextFieldValue("Buy seeds\nLocal *notes* 🌱", TextRange(12))
            val latest = library.edit(task.id, "Buy seeds\nOther notes", task.version)
            val remote = library.edit(project.id, "Remote garden", project.version)
            child.receive(latest, false)
            parent.receive(remote, false)
            assertTrue(runCatching { child.flush(library) }.isFailure)
            val revision = child.revision
            child.recover(library, task.id, true)
            assertEquals(latest.body, child.value.text)
            assertEquals(latest.version, child.version)
            assertEquals(revision + 1, child.revision)
            assertFalse(child.dirty)
            assertEquals(latest.body, library.get(task.id).body)
            assertEquals("Buy seeds\nLocal *notes* 🌱", library.list(view = "inbox").single().body)
            assertEquals(TextFieldValue("Project draft", TextRange(7, 1)), parent.value)
            assertTrue(runCatching { parent.flush(library) }.isFailure)
            parent.recover(library, project.id, false)
            assertEquals(remote.body, parent.value.text)
            assertEquals(remote.version, parent.version)
            assertEquals(1, library.list(view = "inbox").size)
            parent.value = TextFieldValue("Updated after reloading")
            parent.flush(library)
            assertEquals("Updated after reloading", library.get(project.id).body)
        }
    }

    @Test fun aFailedReloadKeepsTheDraftAndLetsTheUserRetryWithoutDuplicateCopies() = runBlocking {
        Library(data.newFolder()).use { library ->
            val note = library.create("memo", "Before")
            val draft = EditorDraft(MemoDraft()).apply { receive(note, false) }
            draft.value = TextFieldValue("Keep this")
            assertTrue(runCatching { draft.recover(library, "missing", true) }.isFailure)
            assertEquals("Keep this", draft.value.text)
            assertTrue(draft.dirty)
            assertTrue(library.list(view = "inbox").isEmpty())
            draft.recover(library, note.id, true)
            assertEquals("Before", draft.value.text)
            assertEquals("Keep this", library.list(view = "inbox").single().body)
        }
    }

    @Test fun pickerPrefersExistingActiveNotesAndCreatesInTheSourceSpace() = runBlocking {
        Library(data.newFolder()).use { library ->
            val space = library.call("create_space", "name" to "Work").getString("id")
            val label = "Picker comparison 75348"
            val active = library.create("memo", "# $label", space = space)
            val archived = library.create("memo", label)
            library.update(archived.id, "archived" to true)
            val matches = library.list(text = label, linkPicker = true)
            assertEquals(listOf(active.id, archived.id), matches.map { it.id })
            assertTrue(matches.last().archived)
            assertEquals(0, linkSelection(label, null, null))
            assertEquals(0, linkSelection(label, matches, null))
            assertEquals(-1, linkSelection(label, matches, -1))
            assertEquals(1, linkSelection(label, matches, 1))
            assertEquals(-1, linkSelection("New linked title", emptyList(), null))
            assertEquals(0, linkSelection("", matches, -1))
            val newNote = library.createLinkTarget(active, "  New linked title 17034  ")
            assertEquals("# New linked title 17034", newNote.body)
            assertEquals(space, newNote.space)
            val source = "Read 🌱 [["
            val value = TextFieldValue(source, TextRange(source.length))
            val request = LinkRequest.from(value, "[[")
            assertEquals("Read 🌱 ".length, request.start)
            assertEquals("", request.query)
            WritingSession(source).use { session ->
                val result = session.command(WritingKey.LINK, false, request.start, active.id, request.source)!!
                assertEquals("Read 🌱 [[" + active.id + "]]", result.source)
                assertEquals(source, session.command(WritingKey.UNDO, false, -1, "", "")!!.source)
            }
        }
    }

    @Test fun pickerPreservesReversedLabelsAndRejectsStaleSelections() {
        val value = TextFieldValue("See milk", TextRange(8, 4))
        val request = LinkRequest.from(value, null)
        assertEquals(LinkRequest(4, "milk"), request)
        assertEquals("milk", request.query)
        val id = "01k97krzh1fcx9rk9fhsgt1de7"
        WritingSession(value.text).use { session ->
            session.show(8, 4, true)
            assertTrue(session.command(WritingKey.LINK, false, request.start, id, request.source)!!
                .source.contains("milk"))
        }
        WritingSession("See oats").use { session ->
            assertNull(session.command(WritingKey.LINK, false, request.start, id, request.source))
        }
    }

    @Test fun pickerPreservesAnExplicitLabelWithEscapesAndLineBreaks() {
        val label = "**café** | \\ ]\nnext"
        val id = "01k97krzh1fcx9rk9fhsgt1de7"
        WritingSession(label).use { session ->
            session.show(0, label.length, true)
            val first = session.input(0, label.length, "[", true)
            val second = session.input(first.anchor, first.head, "[", true)
            val request = LinkRequest.from(second.field(), checkNotNull(second.picker))
            assertEquals(0, request.start)
            assertEquals(label, request.query)
            val linked = session.command(WritingKey.LINK, false, request.start, id, request.source)!!
            assertEquals(listOf(id), session.targets())
            assertTrue(linked.source.contains("**café**"))
            assertTrue(linked.source.endsWith(" next]]"))
            assertEquals(second.source, session.command(WritingKey.UNDO, false, -1, "", "")!!.source)
        }
    }

    @Test fun pickerOpensBesideTheCaretAndFlipsAboveTheKeyboard() {
        val popup = CaretPopup(IntRect(35, 60, 37, 86), 6)
        val window = IntSize(400, 500)
        val size = IntSize(270, 160)
        fun at(x: Int, y: Int) = popup.calculatePosition(IntRect(x, y, x + 330, y + 500), window, LayoutDirection.Ltr, size)
        assertEquals(IntOffset(55, 212), at(20, 120))
        assertEquals(IntOffset(124, 234), at(140, 340))
        assertEquals(IntOffset(6, 6), at(-100, -140))
    }
}
