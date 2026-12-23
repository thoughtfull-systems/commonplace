package systems.thoughtfull.commonplace

import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import java.time.LocalDate
import kotlinx.coroutines.runBlocking
import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

class FollowThroughTest {
    @get:Rule val data = TemporaryFolder()

    @Test fun followLinkThroughConversionAndOfflineMove() = runBlocking {
        val directory = data.newFolder()
        val (source, target) = Library(directory).use { app ->
            val memo = app.capture("# Garden plan")
            val draft = TextFieldValue("See garden notes", TextRange(4, 10)).withLink(memo)
            assertEquals("See [garden](${memo.uri}) notes", draft.text)
            val source = app.create("memo", draft.text)
            assertFalse(source.inbox)
            assertEquals(listOf(memo.id), source.links)
            val task = app.convert(memo.id, "task")
            assertFalse(task.inbox)
            assertEquals(memo.uri, task.uri)
            assertEquals(memo.body, task.body)
            assertEquals(task.id, app.list("execute").single().id)
            val project = app.convert(task.id, "project")
            assertEquals("No next action", app.list("plan").single().section)
            assertEquals(memo.id, project.id)
            val step = app.create("task", "Choose seeds", project.id)
            val work = app.call("create_space", "name" to "Work").getString("id")
            val moved = app.move(project.id, work)
            assertEquals(project.id, moved.id)
            assertEquals(work, app.get(step.id).space)
            assertEquals(work, app.create("task", "Buy seeds", moved.id).space)
            assertEquals(memo.space, app.capture("Quick capture").space)
            assertEquals(project.id, app.list("execute", work).single().id)
            assertEquals(project.id, app.list(text = "Garden", kind = "project").single().id)
            source to moved
        }
        Library(directory).use { app ->
            assertEquals(target, app.get(app.get(source.id).links.single()))
            assertEquals(source.id, app.list(backlinks = target.id).single().id)
            assertEquals(2, app.list(project = target.id).size)
        }
    }

    @Test fun triageAndMarkdownListEditingUseTheSharedCore() = runBlocking {
        Library(data.newFolder()).use { app ->
            val note = app.capture("☀ A note to sort")
            val updated = app.triage(note.id, note.version, "A better task", "task")
            assertEquals(note.id, updated.id)
            assertEquals("task", updated.kind)
            assertFalse(updated.inbox)
            assertEquals(updated, app.list("execute").single())
            val inbox = app.capture("Buy seeds")
            val project = app.create("project", "Garden")
            val due = LocalDate.now().plusDays(2).toString()
            val pending = app.triage(inbox.id, inbox.version, inbox.body, "skip",
                "kind" to "task", "project" to project.id, "due-on" to due,
                "blocked-by" to updated.id)
            assertTrue(pending.inbox)
            assertEquals(project.id, pending.project)
            assertEquals(due, pending.due)
            assertEquals(updated.id, pending.blocker)
            val sorted = app.triage(pending.id, pending.version, pending.body, "keep",
                "status" to "maybe", "blocked-by" to null)
            assertFalse(sorted.inbox)
            assertEquals("maybe", sorted.status)
            assertNull(sorted.blocker)
            val draft = "- [x] 🌱"
            val previous = TextFieldValue(draft, TextRange(draft.length))
            val typed = TextFieldValue("$draft\n", TextRange(draft.length + 1))
            val next = continueMarkdownList(previous, typed)
            assertEquals("$draft\n- [ ] ", next.text)
            assertEquals(next.text.length, next.selection.start)
        }
    }

    @Test fun inboxDraftCanBecomeMemoAfterReopening() = runBlocking {
        val directory = data.newFolder()
        val id = Library(directory).use { app ->
            val note = app.capture("An idea")
            val pending = app.triage(note.id, note.version, note.body, "skip",
                "kind" to "task", "due-on" to "2027-01-01", "waiting-for" to "Reply")
            assertEquals("task", pending.kind)
            assertTrue(pending.inbox)
            pending.id
        }
        Library(directory).use { app ->
            val pending = app.get(id)
            val memo = app.triage(id, pending.version, pending.body, "keep", "kind" to "memo")
            assertEquals(id, memo.id)
            assertEquals("memo", memo.kind)
            assertEquals("An idea", memo.body)
            assertNull(memo.due)
            assertNull(memo.waiting)
            assertFalse(memo.inbox)
        }
    }

    @Test fun planningWaitingDatesAndCompletion() = runBlocking {
        Library(data.newFolder()).use { app ->
            val project = app.create("project", "Design a room")
            val first = app.create("task", "Measure floor", project.id)
            val next = app.create("task", "Buy rug", project.id)
            val today = LocalDate.now()
            app.update(next.id, "blocked-by" to first.id, "due-on" to today.plusDays(1).toString())
            assertEquals("Waiting", app.list("review").single { it.id == next.id }.section)
            app.update(first.id, "waiting-for" to "Keys")
            assertTrue(app.list("execute").isEmpty())
            app.update(first.id, "waiting-for" to null, "completed" to true)
            assertEquals(project.id, app.list("execute").single().id)
            assertEquals("Dates and deadlines", app.list("review").single { it.id == next.id }.section)
            app.update(project.id, "status" to "someday")
            app.update(next.id, "scheduled-on" to today.toString(), "planning" to true)
            assertEquals(next.id, app.list("execute").single().id)
            assertEquals("Planning queue", app.list("plan").single().section)
            val cleared = app.update(next.id, "due-on" to null, "blocked-by" to null, "scheduled-on" to null)
            assertNull(cleared.due)
            assertNull(cleared.blocker)
            assertNull(cleared.scheduled)
            assertEquals(next.id, app.update(next.id, "project" to null).id)
            assertEquals(next.id, app.list("execute").single().id)
        }
    }

    @Test fun reorderCopyAndRestore() = runBlocking {
        Library(data.newFolder()).use { app ->
            val project = app.create("project", "Spring")
            repeat(2) { app.create("task", "Step $it", project.id) }
            val tasks = app.list(project = project.id)
            app.reorder(tasks.last().id, "up")
            assertEquals(tasks.reversed().map { it.id }, app.list(project = project.id).map { it.id })
            app.update(tasks.first().id, "completed" to true)
            val copy = app.copy(project.id)
            assertNotEquals(copy.id, project.id)
            val copied = app.list(project = copy.id)
            assertEquals(2, copied.size)
            assertTrue(copied.none { it.completed })
            app.update(project.id, "archived" to true)
            assertTrue(app.list(project = project.id).all { it.archived })
            app.update(project.id, "trashed" to true)
            assertEquals(3, app.list("trash").size)
            app.update(project.id, "trashed" to false)
            assertTrue(app.list("trash").isEmpty())
        }
    }
}
