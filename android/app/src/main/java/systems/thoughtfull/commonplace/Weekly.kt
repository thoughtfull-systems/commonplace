package systems.thoughtfull.commonplace

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import java.time.LocalDate
import java.time.LocalTime
import java.time.format.DateTimeFormatter
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay
import org.json.JSONArray
import org.json.JSONObject

internal suspend fun Library.weekly(op: String, vararg fields: Pair<String, Any?>) =
    call(op, "today" to LocalDate.now().toString(), *fields)

internal fun JSONObject.rows(name: String): List<JSONObject> = objects(name) { it }
internal fun String.rows(): List<JSONObject> = JSONArray(this).let { data ->
    List(data.length()) { data.getJSONObject(it) }
}

data class Rule(
    val start: String, val mode: String = "keep", val every: Int = 1, val unit: String = "week",
    val schedule: Int? = null, val due: Int? = null,
) {
    fun fields() = arrayOf(
        "start-on" to start, "mode" to mode, "unit" to unit, "every" to every,
        "scheduled-offset" to (schedule ?: JSONObject.NULL), "due-offset" to (due ?: JSONObject.NULL),
    )
    companion object {
        fun read(data: JSONObject) = with(data) {
            Rule(getString("start-on"), getString("mode"), getInt("every"), getString("unit"),
                text("scheduled-offset")?.toIntOrNull(), text("due-offset")?.toIntOrNull())
        }
    }
}

suspend fun Library.saveSeries(rule: Rule, body: String?, project: String? = null, id: String? = null) =
    weekly("series", "id" to id, "project" to project, "body" to body, *rule.fields()).note()

suspend fun Library.preview(rule: Rule? = null, id: String? = null): List<String> {
    val dates = weekly("preview", "id" to id, "count" to 5, *(rule?.fields() ?: emptyArray())).getJSONArray("dates")
    return List(dates.length()) { dates.getString(it) }
}

suspend fun Library.finish(id: String, skip: Boolean, comment: String?): Note {
    val text = comment?.trim()?.ifEmpty { null }
    return if (skip) weekly("skip", "id" to id, "comment" to text).note()
    else weekly("update", "id" to id, "completed" to true, "comment" to text).note()
}

data class Prompt(val id: String, val journal: String, val title: String, val date: String, val time: String) : java.io.Serializable

suspend fun Library.prompts(time: String = LocalTime.now().format(DateTimeFormatter.ofPattern("HH:mm"))) =
    weekly("prompts", "now-time" to time).objects("prompts") {
        Prompt(it.getString("id"), it.getString("journal"), it.getString("title"),
            it.getString("entry-on"), it.getString("time"))
    }

suspend fun Library.handlePrompt(item: Prompt, snooze: Boolean) =
    weekly("prompt", "prompt" to item.id, "journal" to item.journal,
        "now-time" to LocalTime.now().format(DateTimeFormatter.ofPattern("HH:mm")), "action" to if (snooze) "snooze" else "skip", "minutes" to 15.takeIf { snooze })

suspend fun Library.journal(body: String?, questions: JSONArray, prompts: JSONArray, id: String? = null) =
    weekly("journal", "body" to body, "questions" to questions, "prompts" to prompts, "id" to id).note()

suspend fun Library.entry(journal: String, body: String, answers: JSONObject, date: String,
                          prompt: String? = null, id: String? = null, expected: String? = null) =
    weekly("entry", "journal" to journal, "body" to body, "answers" to answers, "entry-on" to date,
        "prompt" to prompt, "id" to id, "expected" to expected).note()

suspend fun Library.queue(filter: JSONObject = JSONObject(), saved: String? = null) =
    weekly("queue", "saved" to saved, *filter.keys().asSequence().map { it to filter.get(it) }.toList().toTypedArray())
        .objects("notes") { it.note() }

suspend fun Library.rate(id: String, mode: String, response: String) =
    weekly("rate", "id" to id, "mode" to mode, "response" to response).note()

@Composable
fun Form(title: String, action: Action, cancel: () -> Unit, save: () -> Unit,
         ready: Boolean = true, label: String = "Save", fields: @Composable ColumnScope.() -> Unit) {
    Dialog(onDismissRequest = { if (!action.busy) cancel() }, properties = DialogProperties(usePlatformDefaultWidth = false)) {
        Surface(Modifier.padding(12.dp).widthIn(max = 560.dp).fillMaxWidth().imePadding(),
            shape = MaterialTheme.shapes.extraLarge) {
            Column(Modifier.padding(18.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                Text(title, style = MaterialTheme.typography.titleLarge)
                Column(Modifier.weight(1f, fill = false).verticalScroll(rememberScrollState()),
                    verticalArrangement = Arrangement.spacedBy(10.dp), content = fields)
                ActionStatus(action)
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
                    TextButton(enabled = !action.busy, onClick = cancel) { Text("Cancel") }
                    Button(enabled = ready && !action.busy, onClick = save) { Text(label) }
                }
            }
        }
    }
}

@Composable
fun SeriesForm(library: Library, existing: Note?, project: String?, initial: String,
               cancel: () -> Unit, saved: (Note) -> Unit) {
    val original = existing?.recurrence ?: Rule(LocalDate.now().toString())
    var body by rememberSaveable { mutableStateOf(initial) }
    var date by rememberSaveable { mutableStateOf(original.start) }
    var unit by rememberSaveable { mutableStateOf(original.unit) }
    var mode by rememberSaveable { mutableStateOf(original.mode) }
    var every by rememberSaveable { mutableStateOf(original.every.toString()) }
    var schedule by rememberSaveable { mutableStateOf(original.schedule?.toString().orEmpty()) }
    var due by rememberSaveable { mutableStateOf(original.due?.toString().orEmpty()) }
    val rule = Rule(date, mode, every.toIntOrNull() ?: 0, unit, schedule.toIntOrNull(), due.toIntOrNull())
    val valid = rule.every > 0 && (schedule.isBlank() || rule.schedule != null) && (due.isBlank() || rule.due != null)
    var preview by remember(rule, valid) { mutableStateOf<String?>(null) }
    val action = rememberAction()
    LaunchedEffect(rule, valid) {
        if (!valid) return@LaunchedEffect
        try {
            delay(180)
            preview = library.preview(rule, existing?.id).joinToString("  ·  ")
        } catch (e: CancellationException) { throw e }
        catch (e: Exception) { action.error = e.message }
    }
    Form(if (existing == null) "Recurring task" else "Edit recurrence", action, cancel, {
        action {
            saved(library.saveSeries(rule, body.takeIf { existing == null }, project, existing?.id))
        }
    }, ready = valid && (existing != null || body.isNotBlank()) && preview != null) {
        if (existing == null) OutlinedTextField(body, { body = it }, Modifier.fillMaxWidth(),
            label = { Text("Task template") }, minLines = 2, maxLines = 6)
        if (existing == null) DateRow("First cycle", date, required = true) { date = it ?: date }
        else Label("First cycle  ·  " + date.displayDate())
        Row(verticalAlignment = androidx.compose.ui.Alignment.CenterVertically) {
            OutlinedTextField(every, { every = it }, Modifier.weight(1f), singleLine = true, label = { Text("Every") })
            Choice(unit.caption(), listOf("Day", "Week", "Month", "Year")) { unit = it.lowercase() }
            Choice(mode.caption(), listOf("Keep", "Jump", "Interval")) { mode = it.lowercase() }
        }
        Text(when (mode) {
            "keep" -> "Keep each missed task until you complete or skip it."
            "jump" -> "Skip missed dates and keep the calendar pattern."
            else -> "Count from the day you complete or skip the task."
        }, style = MaterialTheme.typography.bodyMedium)
        Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            OutlinedTextField(schedule, { schedule = it }, Modifier.weight(1f), singleLine = true, label = { Text("Scheduled") })
            OutlinedTextField(due, { due = it }, Modifier.weight(1f), singleLine = true, label = { Text("Due") })
        }
        Label("Days from each cycle. Use −2 for two days earlier, 0 for the same day, or leave blank for no date.")
        if (schedule.isBlank() && due.isBlank()) Label("The next task is undated and can appear immediately.")
        HorizontalDivider()
        Text("Cycle preview", style = MaterialTheme.typography.titleSmall)
        Text(if (!valid) "Enter whole days and a positive repeat interval." else preview ?: "Calculating…")
    }
}

@Composable
fun FinishOccurrence(task: Note, cancel: () -> Unit, finish: (Boolean, String) -> Unit) {
    var comment by rememberSaveable { mutableStateOf("") }
    AlertDialog(
        onDismissRequest = cancel,
        title = { Text(task.displayTitle, maxLines = 2) },
        text = {
            Column {
                Label("Cycle  ·  " + task.recurrenceOn.orEmpty())
                OutlinedTextField(comment, { comment = it }, Modifier.fillMaxWidth(), maxLines = 5,
                    label = { Text("Optional comment") })
            }
        },
        confirmButton = {
            Row {
                TextButton(onClick = { finish(true, comment) }) { Text("Skip") }
                Button(onClick = { finish(false, comment) }) { Text("Complete") }
            }
        },
        dismissButton = { TextButton(onClick = cancel) { Text("Cancel") } },
    )
}
