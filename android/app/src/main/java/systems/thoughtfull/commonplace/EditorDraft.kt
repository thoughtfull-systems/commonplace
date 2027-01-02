package systems.thoughtfull.commonplace

import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.Saver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import systems.thoughtfull.commonplace.core.WritingSession

// The project and its open task have separate selections, versions and undo stacks.
// Both live above the lazy list so scrolling a field off screen can't discard edits.
internal class EditorDraft(val memo: MemoDraft) {
    var stored by mutableStateOf<Note?>(null)
    var revision by mutableIntStateOf(0)
        private set
    var value by memo::value
    var version by memo::version
    val dirty get() = version != null && value.text != stored?.body

    fun replaceBody(text: String) {
        if (value.text != text || version == null) {
            memo.load(text)
            revision++
        }
    }

    fun receive(latest: Note, saving: Boolean) {
        if (version == null || (!saving && (!dirty || value.text == latest.body))) {
            replaceBody(latest.body)
            version = latest.version
        }
        stored = latest
    }

    // Reload only the draft the user resolved. Reading first lets us retry a
    // failed read without creating a second Inbox copy.
    suspend fun recover(library: Library, id: String, copy: Boolean) {
        val body = value.text
        val latest = library.get(id)
        if (copy) library.capture(body)
        if (value.text == body) {
            replaceBody(latest.body)
            stored = latest
            version = latest.version
        }
    }

    // Capture the text *before* crossing the bridge. Keystrokes during the
    // save stay in value and become the next edit against the returned version.
    suspend fun flush(library: Library) {
        if (!dirty) return
        val note = checkNotNull(stored) { "The note is unavailable. Your draft is still here." }
        val body = value.text
        check(body.isNotBlank()) { "Write something or discard your changes." }
        val edited = library.edit(note.id, body, checkNotNull(version))
        stored = edited
        version = edited.version
    }
}

@Composable
internal fun rememberEditorDraft(): EditorDraft {
    val saver = remember {
        Saver<EditorDraft, Any>(
            save = { editor -> with(MemoDraft.saver { editor.stored?.body }) { save(editor.memo) } },
            restore = { state -> MemoDraft.saver { null }.restore(state)?.let(::EditorDraft) },
        )
    }
    return rememberSaveable(saver = saver) { EditorDraft(MemoDraft()) }
}

@Composable
internal fun rememberWritingSession(document: EditorDraft): WritingSession {
    val session = remember(document, document.revision) { WritingSession(document.value.text) }
    DisposableEffect(session) { onDispose { session.close() } }
    return session
}

// Zibaldone's quick entry treats punctuation literally. Renaming only owns
// the title line. Accept a concurrently edited body, but never overwrite a
// different title or a write made between reading and committing.
internal fun workTitleSource(title: String): String = buildString {
    for (ch in title.trim()) {
        if (ch in '!'..'~' && !ch.isLetterOrDigit()) append('\\')
        append(ch)
    }
}

internal fun titleDraftBody(latest: String, title: String): String {
    require(title.isNotBlank()) { "Enter a task title" }
    return workTitleSource(title) + latest.dropWhile { it != '\n' }
}

internal fun renamedBody(original: String, latest: String, title: String): String {
    check(original.substringBefore('\n') == latest.substringBefore('\n')) {
        "The title changed elsewhere."
    }
    return titleDraftBody(latest, title)
}

internal fun taskBodyStart(source: String): Int =
    source.indexOf('\n').let { if (it < 0) source.length else it }

internal fun offerNotes(value: TextFieldValue, focused: Boolean): Boolean {
    val title = taskBodyStart(value.text)
    return value.text.take(title).isNotBlank() && (!focused || value.selection.end <= title) &&
        value.text.substring(title).isBlank()
}

internal fun WritingSession.startNotes(value: TextFieldValue): TextFieldValue {
    val title = taskBodyStart(value.text)
    if (value.text.substring(title).isNotBlank()) return value
    if (value.text.substring(title) == "\n") return value.copy(selection = TextRange(title + 1), composition = null)
    return input(title, value.text.length, "\n", false).field()
}
