package systems.thoughtfull.commonplace

import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.OffsetMapping
import androidx.compose.ui.text.input.TransformedText
import systems.thoughtfull.commonplace.core.*

internal class SourceOffsets(val forward: IntArray, val backward: IntArray, val size: Int) : OffsetMapping {
    override fun originalToTransformed(offset: Int) = forward[offset.coerceIn(forward.indices)]
    override fun transformedToOriginal(offset: Int) = backward[offset.coerceIn(0, size - 1)]
}

// The native parser proved all syntax outside the splice is identical. Reuse
// the existing spans and both directed maps; never chain old mapping objects
// together, which would retain the entire undo history in the text field.
internal fun TransformedText.spliceLiteral(source: String, edit: LiteralEdit): TransformedText {
    val old = offsetMapping as SourceOffsets
    val left = old.forward[edit.start]
    val right = old.forward[edit.oldEnd]
    val delta = edit.newEnd - edit.oldEnd
    val shown = AnnotatedString.Builder().apply {
        append(text, 0, left)
        append(source, edit.start, edit.newEnd)
        append(text, right, text.length)
    }.toAnnotatedString()
    fun shift(input: IntArray, length: Int, from: Int, to: Int, base: Int): IntArray {
        val output = IntArray(length + delta)
        input.copyInto(output, endIndex = from)
        for (i in from until to + delta) output[i] = base + i - from
        for (i in to until length) output[i + delta] = input[i] + delta
        return output
    }
    val forward = shift(old.forward, old.forward.size, edit.start, edit.oldEnd, left)
    val backward = shift(old.backward, old.size, left, right, edit.start)
    return TransformedText(shown, SourceOffsets(forward, backward, backward.size))
}

// The same reveal test as GTK. Keep the previous selection separately from
// the session: a hardware key has already advanced its caret before rendering.
internal class MarkdownProjection(private val session: WritingSession) {
    private var selection: TextRange? = null
    private var prior: WritingView? = null

    private var source: String? = null
    private var rendered: TransformedText? = null
    private var patch: LiteralEdit? = null

    fun show(range: TextRange, focused: Boolean, text: String): WritingView {
        val old = selection
        selection = if (focused) range else null
        if (source == text && old != null && focused &&
            session.reuseView(old.start, old.end, range.start, range.end)) return checkNotNull(prior)

        if (text.length < WINDOW_THRESHOLD) {
            source = text
            patch = null
            return session.show(range.start, range.end, focused).also { prior = it }
        }
        val reset = rendered == null || source.orEmpty().length < WINDOW_THRESHOLD
        val update = session.refreshView(range.start, range.end, focused, reset)
        source = text
        patch = update.splice
        val fresh = update.full ?: checkNotNull(prior).shifted(checkNotNull(patch))
        prior = fresh
        return fresh
    }

    fun layout(text: String, workTitle: Boolean = false, build: () -> TransformedText): TransformedText {
        // The work heading is an Android-only style, outside the parser's proof.
        val edit = patch?.takeUnless { workTitle && it.start <= taskBodyStart(text) }
        patch = null
        val result = if (edit == null) build() else checkNotNull(rendered).spliceLiteral(text, edit)
        rendered = result
        return result
    }

    private fun WritingView.shifted(edit: LiteralEdit): WritingView {
        val delta = edit.newEnd - edit.oldEnd
        if (delta == 0) return this
        return copy(
            styles = styles.map { run ->
                if (run.end <= edit.start) run else run.copy(start = run.start + delta, end = run.end + delta)
            },
            changes = changes.map { change ->
                if (change.end <= edit.start) change else change.copy(start = change.start + delta, end = change.end + delta)
            },
        )
    }
}
