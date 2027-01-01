package systems.thoughtfull.commonplace

import android.content.ClipData
import android.content.ClipDescription
import android.content.ClipboardManager
import android.content.Context
import android.widget.Toast
import androidx.compose.runtime.*
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalTextToolbar
import androidx.compose.ui.platform.TextToolbar
import androidx.compose.ui.text.input.TextFieldValue
import androidx.core.content.FileProvider
import systems.thoughtfull.commonplace.core.*
import java.io.File
import kotlinx.coroutines.*

private const val FRAGMENT = "application/vnd.commonplace.fragment+cbor"
private const val MAX_BYTES = 128 * 1024 * 1024

// Use the platform selection menu so touch and keyboard commands take the same
// path through the draft's undo stack. Android's default paste coerces URIs to text.
internal class EditorClipboard(
    private val platform: TextToolbar,
    private val canPaste: () -> Boolean,
    val copy: (Boolean) -> Boolean,
    val paste: () -> Boolean,
) : TextToolbar by platform {
    override fun showMenu(
        rect: Rect,
        onCopyRequested: (() -> Unit)?,
        onPasteRequested: (() -> Unit)?,
        onCutRequested: (() -> Unit)?,
        onSelectAllRequested: (() -> Unit)?,
        onAutofillRequested: (() -> Unit)?,
    ) {
        platform.showMenu(rect,
            onCopyRequested?.let { { copy(false) } },
            if (onPasteRequested != null || canPaste()) ({ paste() }) else null,
            onCutRequested?.let { { copy(true) } },
            onSelectAllRequested, onAutofillRequested)
    }
}

private suspend fun Context.prepareClip(library: Library, selection: CopySelection): ClipData {
    val rich = library.copyClipboard(selection.markdown)
        ?: return ClipData.newPlainText("Markdown", selection.plain)
    // Binder transactions have a small size limit. Grant access to a private
    // cache copy of the fragment, never the attachment in the library.
    return withContext(Dispatchers.IO) {
        val directory = File(cacheDir, "shared-files").apply { mkdirs() }
        val cutoff = System.currentTimeMillis() - 86_400_000L
        directory.listFiles()?.filter { it.name.startsWith("selection-") && it.lastModified() < cutoff }
            ?.forEach { it.delete() }
        val file = File.createTempFile("selection-", ".cbor", directory)
        file.writeBytes(rich.fragment)
        val uri = FileProvider.getUriForFile(this@prepareClip, "$packageName.files", file)
        val types = mutableListOf(ClipDescription.MIMETYPE_TEXT_PLAIN, FRAGMENT)
        val html = rich.html.takeIf { it.length + selection.plain.length < 250_000 }
        if (html != null) types.add(ClipDescription.MIMETYPE_TEXT_HTML)
        ClipData(ClipDescription("Markdown", types.toTypedArray()),
            ClipData.Item(selection.plain, html, null, uri))
    }
}

private suspend fun Context.readClip(library: Library, note: Note, data: ClipData, valid: () -> Boolean): String? {
    val item = data.getItemAt(0)
    val uri = item.uri
    val rich = data.description.hasMimeType(FRAGMENT)
    val plain = item.text?.toString()
    if (uri?.scheme != "content" || (!rich && plain != null)) return plain
    if (!rich && !data.description.hasMimeType("image/*")) return plain
    val bytes = try {
        withContext(Dispatchers.IO) {
            contentResolver.openInputStream(uri)?.use { input ->
                val out = java.io.ByteArrayOutputStream()
                val block = ByteArray(65536)
                while (true) {
                    val count = input.read(block)
                    if (count < 0) break
                    require(out.size() + count <= MAX_BYTES) { "Clipboard image is too large" }
                    out.write(block, 0, count)
                }
                out.toByteArray()
            }
        }
    } catch (error: Exception) {
        currentCoroutineContext().ensureActive()
        return plain
    }
    if (!valid()) return null
    return bytes?.let { library.importClipboard(note, it, !rich) } ?: plain
}

@Composable
internal fun rememberEditorClipboard(
    session: WritingSession, value: TextFieldValue, library: Library, note: Note,
    locked: Boolean, apply: (WritingResult) -> Unit,
): EditorClipboard {
    val context = LocalContext.current
    val platform = LocalTextToolbar.current
    val manager = remember(context) { context.getSystemService(ClipboardManager::class.java) }
    val current by rememberUpdatedState(value)
    val update by rememberUpdatedState(apply)
    val readOnly by rememberUpdatedState(locked)
    val scope = rememberCoroutineScope()
    val work = remember(session, note.id, note.space, locked) {
        CoroutineScope(scope.coroutineContext + SupervisorJob(scope.coroutineContext.job))
    }
    DisposableEffect(work) { onDispose { work.cancel() } }
    return remember(platform, work) {
        var pendingCopy: Job? = null
        EditorClipboard(platform, canPaste = {
            !readOnly && manager.primaryClipDescription?.hasMimeType("image/*") == true
        }, copy = copy@{ cut ->
            if (cut && readOnly) return@copy false
            val range = current.selection
            val selection = session.copyRange(range.min, range.max) ?: return@copy false
            val anchor = if (cut) session.pasteAnchor(range.min, range.max) else null
            pendingCopy?.cancel()
            pendingCopy = work.launch {
                try {
                    val clip = runCatching { context.prepareClip(library, selection) }.getOrElse {
                        ensureActive()
                        ClipData.newPlainText("Markdown", selection.plain)
                    }
                    manager.setPrimaryClip(clip)
                    if (anchor != null && !readOnly) session.pasteClip(anchor, "")?.let(update)
                } catch (e: Exception) {
                    ensureActive()
                    Toast.makeText(context, "Couldn't copy selection", Toast.LENGTH_SHORT).show()
                } finally { anchor?.close() }
            }
            platform.hide()
            true
        }, paste = paste@{
            if (readOnly) return@paste false
            val range = current.selection
            val anchor = session.pasteAnchor(range.min, range.max) ?: return@paste false
            work.launch {
                try {
                    pendingCopy?.join()
                    if (readOnly || !session.acceptsClip(anchor)) return@launch
                    val data = manager.primaryClip ?: return@launch
                    val text = context.readClip(library, note, data) { !readOnly && session.acceptsClip(anchor) }
                    if (readOnly || !session.acceptsClip(anchor)) return@launch
                    if (text == null) Toast.makeText(context, "Couldn't read clipboard", Toast.LENGTH_SHORT).show()
                    else session.pasteClip(anchor, text)?.let(update)
                } catch (e: Exception) {
                    ensureActive()
                    Toast.makeText(context, "Couldn't paste selection", Toast.LENGTH_SHORT).show()
                } finally { anchor.close() }
            }
            platform.hide()
            true
        })
    }
}
