package systems.thoughtfull.commonplace

import java.time.LocalDate
import kotlinx.coroutines.runBlocking
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

class WeeklyTest {
    @get:Rule val data = TemporaryFolder()
    private val day = LocalDate.now()

    @Test fun previewSkipAndComplete() = runBlocking {
        Library(data.newFolder()).use { app ->
            val rule = Rule("2032-01-31", "keep", 1, "month", -2, 0)
            assertEquals(listOf("2032-01-31", "2032-02-29", "2032-03-31"), app.preview(rule).take(3))
            val project = app.create("project", "Bills")
            val series = app.saveSeries(rule, "Pay rent\n- [x] Reconcile", project.id)
            assertEquals(rule, series.recurrence)
            val first = app.list(series = series.id).single()
            assertEquals(first.id, app.list(project = project.id).single().id)
            assertEquals("2032-01-29", first.scheduled)
            assertEquals("2032-01-31", first.due)
            assertTrue(first.body.contains("[ ]"))
            val skipped = app.finish(first.id, true, "Waived")
            assertTrue(skipped.skipped)
            assertEquals("Waived", skipped.comment)
            val next = app.list(series = series.id).single { !it.completed }
            assertEquals("2032-02-29", next.recurrenceOn)
            val completed = app.finish(next.id, false, "Paid")
            assertTrue(completed.completed)
            assertFalse(completed.skipped)
            assertEquals("Paid", completed.comment)
            assertEquals("2032-03-31", app.list(series = series.id).single { !it.completed }.recurrenceOn)
            assertEquals("2032-04-30", app.preview(id = series.id).first())
            val updated = app.saveSeries(rule.copy(mode = "jump", schedule = null), null, id = series.id)
            assertEquals("jump", updated.recurrence?.mode)
            assertNull(updated.recurrence?.schedule)
        }
    }

    @Test fun journalPromptAndEntry() = runBlocking {
        Library(data.newFolder()).use { app ->
            val questions = JSONArray("""[
              {"type":"prose","label":"Reflection"}, {"type":"number","label":"Distance"},
              {"type":"duration","label":"Duration"}, {"type":"time","label":"Started"},
              {"type":"scale","label":"Enjoyment","min":1,"max":5}, {"type":"yes-no","label":"Outside"},
              {"type":"choice","label":"How","choices":[{"label":"Walking"},{"label":"Cycling"}]},
              {"type":"text","label":"Where"}
            ]""")
            val journal = app.journal("Exercise", questions, JSONArray("""[{"time":"08:00","until":"08:15"}]"""))
            val prompt = app.prompts("09:00").single()
            assertEquals(journal.id, prompt.journal)
            assertTrue(prompt.time in "08:00".."08:15")
            val draft = app.weekly("draft", "journal" to journal.id)
            assertTrue(draft.getString("body").contains("## Reflection"))
            val rows = draft.rows("questions")
            val choice = rows[6].rows("choices")[1].getString("id")
            val input = JSONObject()
            listOf("", "10.5", "30", "11:00", "4", "true", choice, "Park").forEachIndexed { index, value ->
                input.put(rows[index].getString("id"), value)
            }
            val answers = typedAnswers(rows, input)
            val entry = app.entry(journal.id, draft.getString("body"), answers, prompt.date, prompt.id)
            assertFalse(entry.inbox)
            assertTrue(entry.answerLabels().any { it.endsWith("Cycling") })
            assertTrue(app.prompts("09:00").isEmpty())
            assertTrue(runCatching {
                app.entry(journal.id, "Duplicate", answers, prompt.date, prompt.id)
            }.isFailure)
            assertEquals(entry.id, app.list(journal = journal.id).single().id)
            val yesterday = day.minusDays(1).toString()
            app.entry(journal.id, "Yesterday", JSONObject(), yesterday)
            assertEquals(entry.id, app.list(kind = "entry").first().id)
            val updated = app.entry(journal.id, "Changed", answers, prompt.date, id = entry.id, expected = entry.version)
            assertNotEquals(updated.version, entry.version)
            assertTrue(runCatching {
                app.entry(journal.id, "Stale", answers, prompt.date, id = entry.id, expected = entry.version)
            }.isFailure)
        }
    }

    @Test fun savedFilterAndSharedSchedule() = runBlocking {
        val directory = data.newFolder()
        val first = Library(directory).use { app ->
            val memo = app.create("memo", "Roses")
            val other = app.create("memo", "Daffodils")
            app.capture("Roses in Inbox")
            val links = app.create("memo", "Garden\n[One](${memo.uri}) [Two](${other.uri})")
            val filter = JSONObject().put("linked-from", links.id).put("kind", "memo")
            app.call("save_filter", "name" to "Garden", "filter" to filter)
            assertEquals(setOf(memo.id, other.id), app.queue(saved = "Garden").map { it.id }.toSet())
            assertEquals(listOf(memo.id), app.queue(JSONObject().put("query", "Roses")).map { it.id })
            app.weekly("suspend", "id" to other.id, "suspended" to true)
            val single = app.queue(saved = "Garden").single()
            assertEquals(day.toString(), single.reviewDate)
            val rated = app.rate(memo.id, "writing", "fruitful")
            assertNotNull(rated.reviewOn)
            assertTrue(app.queue(saved = "Garden").isEmpty())
            assertTrue(app.queue(JSONObject().put("query", "Roses")).isEmpty())
            app.weekly("suspend", "id" to other.id, "suspended" to false)
            app.rate(other.id, "learning", "easy")
            memo.id
        }
        Library(directory).use { app ->
            assertEquals("Garden", app.call("filters").rows("filters").single().getString("name"))
            val history = app.weekly("history", "id" to first).rows("history").single()
            assertEquals("fruitful", history.getString("response"))
            app.call("delete_filter", "name" to "Garden")
            assertTrue(app.call("filters").rows("filters").isEmpty())
        }
    }
}
