package systems.thoughtfull.commonplace

import android.widget.Toast
import androidx.compose.foundation.layout.Box
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.*
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.input.TransformedText
import androidx.compose.ui.text.style.TextDecoration
import systems.thoughtfull.commonplace.core.*
import kotlinx.coroutines.*

internal fun TransformedText.underline(marks: List<SpellingMark>, color: Color): TransformedText {
    if (marks.isEmpty()) return this
    val marked = AnnotatedString.Builder(text)
    val style = SpanStyle(color = color, textDecoration = TextDecoration.Underline)
    for (mark in marks) {
        val start = offsetMapping.originalToTransformed(mark.start)
        val end = offsetMapping.originalToTransformed(mark.end)
        if (end > start && text.text.regionMatches(start, mark.word, 0, mark.word.length)
            && end - start == mark.word.length) marked.addStyle(style, start, end)
    }
    return TransformedText(marked.toAnnotatedString(), offsetMapping)
}

// Keep the already checked words on either side of an edit during the debounce.
internal fun retainedWords(before: String, after: String, marks: List<SpellingMark>): List<SpellingMark> {
    if (before == after || marks.isEmpty()) return marks
    val prefix = before.commonPrefixWith(after).length
    val suffix = before.commonSuffixWith(after).length.coerceAtMost(minOf(before.length, after.length) - prefix)
    val delta = after.length - before.length
    return marks.mapNotNull { mark ->
        when {
            mark.end < prefix -> mark
            mark.start > before.length - suffix -> mark.copy(start = mark.start + delta, end = mark.end + delta)
            else -> null
        }
    }
}

internal class Spelling(
    val marks: List<SpellingMark>,
    val selected: SpellingMark?,
    val accept: (String, String) -> Unit,
)

@Composable
internal fun rememberSpelling(
    library: Library, note: Note, value: TextFieldValue, generation: Long, locked: Boolean,
): Spelling {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var revision by remember(note.id) { mutableIntStateOf(0) }
    var words by remember(note.id, note.space) { mutableStateOf<List<String>?>(null) }
    LaunchedEffect(note.id, note.space, generation, revision, locked) {
        if (locked) return@LaunchedEffect
        runCatching { library.call("spelling", "id" to note.id, "space" to note.space) }.onSuccess { config ->
            words = if (config.getBoolean("dictionary")) null else config.getJSONArray("words").let { list ->
                List(list.length()) { list.getString(it) }.sorted()
            }
        }
    }
    var checked by remember(note.id, words) { mutableStateOf("" to emptyList<SpellingMark>()) }
    val marks = remember(checked, value.text, locked) {
        if (locked) emptyList() else retainedWords(checked.first, value.text, checked.second)
    }
    LaunchedEffect(note.id, value.text, words, locked) {
        val accepted = words ?: return@LaunchedEffect
        if (locked) return@LaunchedEffect
        delay(150)
        checked = value.text to withContext(Dispatchers.Default) { spellingMarks(value.text, accepted) }
    }
    val active = marks.firstOrNull { value.selection.min >= it.start && value.selection.max <= it.end }
    return Spelling(marks, active) { op, word ->
        scope.launch {
            try {
                library.call(op, "id" to note.id, "space" to note.space, "word" to word)
                revision++
            } catch (e: Exception) {
                ensureActive()
                Toast.makeText(context, e.message, Toast.LENGTH_SHORT).show()
            }
        }
    }
}

@Composable
internal fun SpellingMenu(spelling: Spelling, session: WritingSession, apply: (WritingResult) -> Unit) {
    val mark = spelling.selected ?: return
    var expanded by remember(mark, session) { mutableStateOf(false) }
    val choices by produceState(emptyList<String>(), mark.word) {
        value = withContext(Dispatchers.Default) { spellingChoices(mark.word) }
    }
    Box {
        TextButton(onClick = { expanded = true }) { Text(mark.word, color = MaterialTheme.colorScheme.error) }
        DropdownMenu(expanded, { expanded = false }) {
            for (word in choices) {
                DropdownMenuItem(text = { Text(word) }, onClick = {
                    expanded = false
                    session.pasteAnchor(mark.start, mark.end)?.use { session.pasteClip(it, word)?.let(apply) }
                })
            }
            if (choices.isEmpty()) DropdownMenuItem(text = { Text("No suggestions") }, enabled = false, onClick = {})
            DropdownMenuItem(text = { Text("Add to space dictionary") }, onClick = {
                expanded = false
                spelling.accept("spelling_add", mark.word)
            })
            DropdownMenuItem(text = { Text("Ignore in this note") }, onClick = {
                expanded = false
                spelling.accept("spelling_ignore", mark.word)
            })
        }
    }
}
