package systems.thoughtfull.commonplace

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import java.time.LocalDate
import java.time.LocalTime
import java.time.format.DateTimeFormatter
import org.json.JSONArray
import org.json.JSONObject

private val types = mapOf("prose" to "Reflection", "text" to "Short text", "number" to "Number",
    "yes-no" to "Yes or no", "scale" to "Scale", "duration" to "Duration", "time" to "Time", "choice" to "Choice")

private fun String.replaceRow(index: Int, item: JSONObject?): String {
    val items = rows().toMutableList()
    when {
        item == null -> items.removeAt(index)
        index == items.size -> items.add(item)
        else -> items[index] = item
    }
    return JSONArray(items).toString()
}

@Composable
fun JournalForm(library: Library, existing: Note?, initial: String, cancel: () -> Unit, saved: (Note) -> Unit) {
    var title by rememberSaveable { mutableStateOf(initial) }
    var questions by rememberSaveable { mutableStateOf(existing?.questions ?: "[]") }
    var prompts by rememberSaveable { mutableStateOf(existing?.prompts ?: "[]") }
    var editing by rememberSaveable { mutableStateOf<Int?>(null) }
    val action = rememberAction()
    Form(if (existing == null) "New journal" else "Questions and prompts", action, cancel, {
        action {
            saved(library.journal(title.takeIf { existing == null }, JSONArray(questions), JSONArray(prompts), existing?.id))
        }
    }, ready = existing != null || title.isNotBlank()) {
        if (existing == null) OutlinedTextField(title, { title = it }, Modifier.fillMaxWidth(),
            label = { Text("Journal title and description") }, maxLines = 5)
        Text("Questions", style = MaterialTheme.typography.titleMedium)
        Label("Reflections create Markdown headings. Other questions store individual answers.")
        val rows = questions.rows()
        rows.forEachIndexed { index, q ->
            Row(Modifier.fillMaxWidth().clickable { editing = index }, verticalAlignment = Alignment.CenterVertically) {
                Column(Modifier.weight(1f)) {
                    Text(q.getString("label"))
                    Label(types[q.getString("type")].orEmpty())
                }
                if (index > 0) TextButton(onClick = {
                    val ordered = rows.toMutableList()
                    ordered.add(index - 1, ordered.removeAt(index))
                    questions = JSONArray(ordered).toString()
                }) { Text("Up") }
                TextButton(onClick = { questions = questions.replaceRow(index, null) }) { Text("Remove") }
            }
        }
        OutlinedButton(onClick = { editing = rows.size }) { Text("Add question") }
        HorizontalDivider()
        Text("Daily prompts", style = MaterialTheme.typography.titleMedium)
        Label("Use 24-hour time. Add an end time for a random prompt within that window.")
        prompts.rows().forEachIndexed { index, prompt ->
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                OutlinedTextField(prompt.optString("time"), {
                    prompts = prompts.replaceRow(index, prompt.put("time", it))
                }, Modifier.weight(1f), singleLine = true, label = { Text("At") })
                OutlinedTextField(prompt.text("until").orEmpty(), {
                    if (it.isBlank()) prompt.remove("until") else prompt.put("until", it)
                    prompts = prompts.replaceRow(index, prompt)
                }, Modifier.weight(1f), singleLine = true, label = { Text("Until") })
                TextButton(onClick = { prompts = prompts.replaceRow(index, null) }) { Text("Remove") }
            }
        }
        OutlinedButton(onClick = {
            prompts = prompts.replaceRow(prompts.rows().size, JSONObject().put("time", "08:00"))
        }) { Text("Add prompt") }
    }
    editing?.let { index ->
        QuestionForm(questions.rows().getOrNull(index), { editing = null }) {
            questions = questions.replaceRow(index, it)
            editing = null
        }
    }
}

@Composable
private fun QuestionForm(original: JSONObject?, cancel: () -> Unit, saved: (JSONObject) -> Unit) {
    var label by rememberSaveable { mutableStateOf(original?.text("label").orEmpty()) }
    var type by rememberSaveable { mutableStateOf(original?.text("type") ?: "prose") }
    var min by rememberSaveable { mutableStateOf(original?.text("min") ?: "1") }
    var max by rememberSaveable { mutableStateOf(original?.text("max") ?: "5") }
    var options by rememberSaveable { mutableStateOf(original?.optJSONArray("choices")?.toString() ?: "[]") }
    val action = rememberAction()
    Form("Question", action, cancel, {
        action {
            val q = JSONObject().put("label", label.trim()).put("type", type)
            original?.text("id")?.let { q.put("id", it) }
            if (type == "scale") {
                q.put("min", min.toIntOrNull() ?: error("Enter a whole minimum."))
                q.put("max", max.toIntOrNull() ?: error("Enter a whole maximum."))
            }
            if (type == "choice") q.put("choices", JSONArray(options))
            saved(q)
        }
    }, ready = label.isNotBlank()) {
        OutlinedTextField(label, { label = it }, Modifier.fillMaxWidth(), label = { Text("Question") }, singleLine = true)
        if (original == null) Choice(types.getValue(type), types.values.toList()) { selected ->
            type = types.entries.first { it.value == selected }.key
        } else Label(types[type].orEmpty())
        if (type == "scale") Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            OutlinedTextField(min, { min = it }, Modifier.weight(1f), label = { Text("Minimum") }, singleLine = true)
            OutlinedTextField(max, { max = it }, Modifier.weight(1f), label = { Text("Maximum") }, singleLine = true)
        }
        if (type == "choice") {
            options.rows().forEachIndexed { i, choice ->
                Row(verticalAlignment = Alignment.CenterVertically) {
                    OutlinedTextField(choice.optString("label"), {
                        options = options.replaceRow(i, choice.put("label", it))
                    }, Modifier.weight(1f), label = { Text("Choice ${i + 1}") }, singleLine = true)
                    TextButton(onClick = { options = options.replaceRow(i, null) }) { Text("Remove") }
                }
            }
            OutlinedButton(onClick = {
                options = options.replaceRow(options.rows().size, JSONObject().put("label", ""))
            }) { Text("Add choice") }
        }
    }
}

internal fun typedAnswers(questions: List<JSONObject>, text: JSONObject): JSONObject {
    val answers = JSONObject()
    for (q in questions) {
        val key = q.getString("id")
        val input = text.text(key)?.trim() ?: continue
        val label = q.getString("label")
        val answer: Any = when (q.getString("type")) {
            "prose" -> continue
            "number", "scale", "duration" -> input.toDoubleOrNull()?.takeIf { it.isFinite() } ?: error("Enter a number for $label.")
            "yes-no" -> input.toBooleanStrict()
            else -> input
        }
        answers.put(key, answer)
    }
    return answers
}

@Composable
fun EntryForm(
    library: Library, journal: String, existing: Note? = null, prompt: Prompt? = null,
    cancel: () -> Unit, saved: (Note) -> Unit,
) {
    var date by rememberSaveable { mutableStateOf(existing?.entryOn ?: prompt?.date ?: LocalDate.now().toString()) }
    var questions by rememberSaveable { mutableStateOf(existing?.questions) }
    var body by rememberSaveable { mutableStateOf(existing?.body.orEmpty()) }
    var answers by rememberSaveable { mutableStateOf(existing?.answers ?: "{}") }
    val expected by rememberSaveable { mutableStateOf(existing?.version) }
    val action = rememberAction()
    LaunchedEffect(Unit) {
        if (questions == null) action {
            val draft = library.weekly("draft", "journal" to journal, "entry-on" to date)
            body = draft.getString("body")
            questions = draft.getJSONArray("questions").toString()
        }
    }
    fun save(promptId: String?) {
        action {
            val data = typedAnswers(questions.orEmpty().rows(), JSONObject(answers))
            saved(library.entry(journal, body, data, date, promptId, existing?.id, expected))
        }
    }
    Form(if (existing == null) "New entry" else "Edit entry", action, cancel, { save(prompt?.id) },
        ready = questions != null && body.isNotBlank()) {
        if (prompt != null && action.error != null && questions != null) {
            TextButton(onClick = { save(null) }) { Text("Save separately without this prompt") }
        }
        if (prompt == null) DateRow("Entry date", date, required = true) { changed ->
            if (changed != null) {
                if (body.startsWith(date) || body.startsWith("# $date")) body = body.replaceFirst(date, changed)
                date = changed
            }
        } else Label(prompt.title + "  ·  " + prompt.date + "  ·  " + prompt.time)
        if (questions != null) {
            OutlinedTextField(body, { body = it }, Modifier.fillMaxWidth(), minLines = 4, maxLines = 12,
                label = { Text("Markdown") })
            for (q in questions.orEmpty().rows()) {
                if (q.getString("type") == "prose") continue
                val id = q.getString("id")
                val text = JSONObject(answers).text(id).orEmpty()
                fun set(value: String) { answers = JSONObject(answers).put(id, value).toString() }
                val label = q.getString("label")
                val type = q.getString("type")
                if (type == "choice" || type == "yes-no") {
                    val choices = if (type == "choice") q.rows("choices").associate {
                        it.getString("id") to it.getString("label")
                    } else mapOf("true" to "Yes", "false" to "No")
                    Text(label, style = MaterialTheme.typography.titleSmall)
                    Choice(choices[text] ?: "Unanswered", listOf("Unanswered") + choices.values) { value ->
                        set(choices.entries.firstOrNull { it.value == value }?.key.orEmpty())
                    }
                } else {
                    val hint = when (type) {
                        "number" -> "Number"
                        "duration" -> "Minutes"
                        "scale" -> q.optString("min") + "–" + q.optString("max")
                        "time" -> "HH:mm"
                        else -> "Short answer"
                    }
                    OutlinedTextField(text, ::set, Modifier.fillMaxWidth(), singleLine = true,
                        label = { Text(label) }, placeholder = { Text(hint) })
                }
            }
        }
    }
}

internal fun Note.answerLabels(): List<String> {
    val data = JSONObject(answers)
    return questions.rows().mapNotNull { q ->
        val answer = data.text(q.getString("id")) ?: return@mapNotNull null
        val value = when (q.getString("type")) {
            "choice" -> q.rows("choices").find { it.text("id") == answer }?.text("label") ?: answer
            "yes-no" -> if (answer == "true") "Yes" else "No"
            "duration" -> "$answer min"
            else -> answer
        }
        q.getString("label") + "  ·  " + value
    }
}

@Composable
fun EntryRow(entry: Note, journal: String?, open: () -> Unit) {
    Column(Modifier.fillMaxWidth().clickable(onClick = open).padding(vertical = 12.dp)) {
        Label(listOfNotNull(entry.entryOn?.displayDate(), journal).joinToString("  ·  "))
        Text(entry.displayTitle, maxLines = 2, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.titleMedium)
        val snippet = entry.body.substringAfter('\n', "").trim()
        if (snippet.isNotBlank()) Text(snippet, maxLines = 3, overflow = TextOverflow.Ellipsis)
        entry.answerLabels().forEach { Label(it) }
    }
    HorizontalDivider()
}

@Composable
fun JournalHub(library: Library, status: Status, prompts: List<Prompt>, refresh: () -> Unit,
               initialPrompt: String?, open: (String) -> Unit, find: Boolean = false) {
    var journals by remember { mutableStateOf<List<Note>?>(null) }
    var entries by remember { mutableStateOf(emptyList<Note>()) }
    var search by rememberSaveable { mutableStateOf("") }
    var selectDates by rememberSaveable { mutableStateOf(false) }
    var rangeName by rememberSaveable { mutableStateOf("All dates") }
    var timeline by rememberSaveable { mutableStateOf(true) }
    var create by rememberSaveable { mutableStateOf(false) }
    var journalFilter by rememberSaveable { mutableStateOf<String?>(null) }
    var from by rememberSaveable { mutableStateOf<String?>(null) }
    var through by rememberSaveable { mutableStateOf<String?>(null) }
    var entryJournal by rememberSaveable { mutableStateOf<String?>(null) }
    var chooseJournal by remember { mutableStateOf(false) }
    var chooseEntry by remember { mutableStateOf(false) }
    // Retain the draft even when a peer answers the same prompt or the day changes.
    var initial by rememberSaveable { mutableStateOf(initialPrompt) }
    var selected by rememberSaveable { mutableStateOf<Prompt?>(null) }
    LaunchedEffect(prompts, initial) {
        prompts.find { it.id == initial }?.let { selected = it; initial = null }
    }
    val action = rememberAction()
    LaunchedEffect(status.generation) {
        try {
            journals = library.list(kind = "journal")
            entries = library.list(kind = "entry")
        } catch (e: IllegalStateException) { action.error = e.message }
    }
    ActionStatus(action)
    if (create) JournalForm(library, null, "", { create = false }) { create = false; open(it.id) }
    selected?.let { prompt ->
        EntryForm(library, prompt.journal, prompt = prompt, cancel = { selected = null }) {
            selected = null
            refresh()
            open(it.id)
        }
    }
    val list = journals
    if (list == null) return LinearProgressIndicator(Modifier.fillMaxWidth())
    val names = list.associate { it.id to it.displayTitle }
    val activeJournals = list.filterNot { it.archived }
    entryJournal?.let { journal ->
        EntryForm(library, journal, cancel = { entryJournal = null }) {
            entryJournal = null
            open(it.id)
        }
    }
    fun matches(note: Note) = note.body.contains(search.trim(), ignoreCase = true)
    val timelineEntries = entries.filter { entry ->
        val day = entry.entryOn
        matches(entry) && (journalFilter == null || entry.journal == journalFilter) && day != null &&
            (from?.let { day >= it } ?: true) && (through?.let { day <= it } ?: true)
    }
    if (selectDates) AlertDialog(onDismissRequest = { selectDates = false }, title = { Text("Date range") },
        text = { Column {
            DateRow("From", from) { from = it }
            DateRow("Through", through) { through = it }
        } }, confirmButton = { TextButton(onClick = { selectDates = false }) { Text("Done") } },
    )
    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(horizontal = 15.dp, vertical = 12.dp)) {
        item {
            Row(Modifier.fillMaxWidth().padding(bottom = 6.dp), horizontalArrangement = Arrangement.spacedBy(6.dp),
                verticalAlignment = Alignment.CenterVertically) {
                WorkspaceTitle("Journals", Modifier.weight(1f))
                ClassicButton("New journal") { create = true }
                if (activeJournals.isNotEmpty()) Box {
                    ClassicButton("New entry", filled = true) {
                        val current = activeJournals.firstOrNull { it.id == journalFilter }
                        if (timeline && current != null) entryJournal = current.id else chooseEntry = true
                    }
                    DropdownMenu(expanded = chooseEntry, onDismissRequest = { chooseEntry = false }) {
                        activeJournals.forEach { journal ->
                            DropdownMenuItem(text = { Text(journal.displayTitle) }, onClick = {
                                chooseEntry = false
                                entryJournal = journal.id
                            })
                        }
                    }
                }
            }
            ClassicSegment(listOf("Entries", "Journals"), if (timeline) "Entries" else "Journals") {
                timeline = it == "Entries"
            }
            if (find || search.isNotBlank()) OutlinedTextField(search, { search = it }, Modifier.fillMaxWidth(),
                singleLine = true, placeholder = { Text("Find in journals") })
        }
        if (timeline) item {
            Row(Modifier.fillMaxWidth().padding(top = 6.dp), horizontalArrangement = Arrangement.spacedBy(8.dp),
                verticalAlignment = Alignment.CenterVertically) {
                Box(Modifier.weight(1f)) {
                    ClassicButton(names[journalFilter] ?: "All journals") { chooseJournal = true }
                    DropdownMenu(expanded = chooseJournal, onDismissRequest = { chooseJournal = false }) {
                        DropdownMenuItem(text = { Text("All journals") }, onClick = {
                            journalFilter = null
                            chooseJournal = false
                        })
                        list.forEach { journal ->
                            DropdownMenuItem(text = { Text(journal.displayTitle) }, onClick = {
                                journalFilter = journal.id
                                chooseJournal = false
                            })
                        }
                    }
                }
                Choice(rangeName, listOf("All dates", "Last 7 days", "Last 14 days", "Custom range")) { range ->
                    rangeName = range
                    if (range == "Custom range") {
                        selectDates = true
                    } else {
                        val today = LocalDate.now()
                        val days = if (range == "Last 7 days") 6L else 13L
                        from = today.minusDays(days).toString().takeIf { range != "All dates" }
                        through = today.toString().takeIf { range != "All dates" }
                    }
                }
            }
            if (journalFilter != null) JournalTrends(timelineEntries, initiallyExpanded = true)
        }
        items(prompts, key = { it.id }) { prompt ->
            Card(Modifier.fillMaxWidth().padding(vertical = 5.dp)) {
                Column(Modifier.padding(14.dp)) {
                    Label("Prompt  ·  " + prompt.time)
                    Text(prompt.title, style = MaterialTheme.typography.titleMedium)
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Button(onClick = { selected = prompt }) { Text("Answer") }
                        TextButton(enabled = !action.busy, onClick = {
                            action { library.handlePrompt(prompt, true); refresh() }
                        }) { Text("Snooze 15m") }
                        TextButton(enabled = !action.busy, onClick = {
                            action { library.handlePrompt(prompt, false); refresh() }
                        }) { Text("Skip") }
                    }
                }
            }
        }
        item {
            if (timeline) Text("Entries", Modifier.padding(top = 12.dp, bottom = 6.dp),
                style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.Bold)
            if (list.isEmpty()) Label("Create a journal to start writing and tracking measurements.", Modifier.padding(vertical = 18.dp))
            else if (timeline && timelineEntries.isEmpty()) Label("No entries match.", Modifier.padding(vertical = 18.dp))
        }
        val rows = if (timeline) timelineEntries else list.filter(::matches)
        itemsIndexed(rows, key = { _, note -> note.id }) { index, note ->
            Row(Modifier.fillMaxWidth().classicPanel(index == 0, index == rows.lastIndex)
                .clickable { open(note.id) }.heightIn(min = 52.dp).padding(horizontal = 12.dp, vertical = 6.dp),
                verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                    Text(note.displayTitle, style = MaterialTheme.typography.bodyMedium, fontWeight = FontWeight.SemiBold,
                        maxLines = 2, overflow = TextOverflow.Ellipsis)
                    val info = if (timeline) listOfNotNull(names[note.journal], note.answerLabels().firstOrNull())
                        .joinToString(" · ")
                    else status.spaceName(note.space) + if (note.archived) " · Archived" else ""
                    Label(info)
                }
                note.entryOn?.let { Label(LocalDate.parse(it).format(chartDate)) }
                Label("›")
            }
        }
        if (!timeline) item { NotificationSetting() }
    }
}

private data class Trend(val date: String, val value: Double, val label: String)

private fun trend(entries: List<Note>, question: JSONObject, category: String?): List<Trend> {
    val id = question.getString("id")
    val type = question.getString("type")
    return entries.groupBy { it.entryOn.orEmpty() }.toSortedMap().mapNotNull { (date, notes) ->
        val answers = notes.mapNotNull { JSONObject(it.answers).text(id) }
        if (answers.isEmpty()) return@mapNotNull null
        if (category != null) {
            val count = answers.count { it == category }
            return@mapNotNull Trend(date, count.toDouble(), count.toString())
        }
        val average = answers.mapNotNull { value ->
            if (type == "time") LocalTime.parse(value).toSecondOfDay() / 60.0 else value.toDoubleOrNull()
        }.average()
        if (!average.isFinite()) return@mapNotNull null
        val label = if (type == "time") LocalTime.ofSecondOfDay(average.toLong() * 60).toString()
            else "%.1f".format(average) + if (type == "duration") " min" else ""
        Trend(date, average, label)
    }.takeLast(14)
}

@Composable
fun JournalTrends(entries: List<Note>, initiallyExpanded: Boolean = false) {
    val questions = remember(entries) {
        entries.flatMap { it.questions.rows() }.distinctBy { it.text("id") }
            .filter { it.text("type") !in listOf("prose", "text") }
    }
    if (questions.isEmpty()) {
        if (initiallyExpanded) Label("No measurements in this date range",
            Modifier.fillMaxWidth().classicPanel().padding(12.dp))
        return
    }
    var expanded by rememberSaveable { mutableStateOf(initiallyExpanded) }
    TextButton(onClick = { expanded = !expanded }) { Text(if (expanded) "Hide chart" else "Daily chart") }
    if (!expanded) return
    val labels = questions.map { it.getString("label") }
    var selected by remember(labels) { mutableIntStateOf(0) }
    val q = questions[selected]
    val categories = when (q.getString("type")) {
        "choice" -> entries.flatMap { it.questions.rows() }.filter { it.text("id") == q.text("id") }
            .flatMap { it.rows("choices") }.distinctBy { it.text("id") }
            .associate { it.getString("id") to it.getString("label") }
        "yes-no" -> mapOf("true" to "Yes", "false" to "No")
        else -> emptyMap()
    }
    var category by remember(selected, categories) { mutableStateOf(categories.keys.firstOrNull()) }
    val points = remember(entries, selected, category) { trend(entries, q, category) }
    Column(Modifier.fillMaxWidth().classicPanel().padding(12.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            if (labels.size > 1) Choice(labels[selected], labels) { selected = labels.indexOf(it) }
            else Text(labels[selected], style = MaterialTheme.typography.titleSmall)
            if (category != null) Choice(categories[category.orEmpty()].orEmpty(), categories.values.toList()) { label ->
                category = categories.entries.first { it.value == label }.key
            }
        }
        if (points.isEmpty()) Label("No recorded answers")
        else BoxWithConstraints(Modifier.fillMaxWidth().padding(top = 8.dp)) {
            val visible = points.takeLast(if (maxWidth < 470.dp) 7 else 14)
            val low = minOf(0.0, visible.minOf { it.value })
            val high = maxOf(0.0, visible.maxOf { it.value })
            val span = (high - low).coerceAtLeast(0.01)
            val color = MaterialTheme.colorScheme.primary
            val line = MaterialTheme.colorScheme.outlineVariant
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(3.dp)) {
                for (point in visible) {
                    Column(Modifier.weight(1f), horizontalAlignment = Alignment.CenterHorizontally) {
                        Text(point.label, style = MaterialTheme.typography.labelSmall, maxLines = 1,
                            overflow = TextOverflow.Ellipsis)
                        Canvas(Modifier.fillMaxWidth().height(62.dp)) {
                            val axis = (high / span * (size.height - 2)).toFloat() + 1
                            val bar = (point.value / span * (size.height - 2)).toFloat()
                            val width = size.width * 0.56f
                            drawRect(color, topLeft = Offset((size.width - width) / 2, minOf(axis, axis - bar)),
                                size = Size(width, kotlin.math.abs(bar)))
                            drawLine(line, Offset(0f, axis), Offset(size.width, axis))
                        }
                        Text(LocalDate.parse(point.date).format(chartDate), style = MaterialTheme.typography.labelSmall,
                            textAlign = TextAlign.Center)
                    }
                }
            }
        }
    }
}

private val chartDate = DateTimeFormatter.ofPattern("MMM d")
