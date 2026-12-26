package systems.thoughtfull.commonplace

import android.content.ActivityNotFoundException
import android.content.ClipData
import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.ImageDecoder
import android.net.Uri
import android.os.Build
import android.provider.OpenableColumns
import android.system.ErrnoException
import android.system.Os
import android.text.format.Formatter
import android.webkit.MimeTypeMap
import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.*
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.core.content.FileProvider
import java.io.File
import java.io.IOException
import java.util.UUID
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.withContext

class SharedFileProvider : FileProvider()

internal fun displayFilename(value: String?) = value.orEmpty().substringAfterLast('/').substringAfterLast('\\')
    .filterNot(Char::isISOControl).trim().takeUnless { it.isBlank() || it == "." || it == ".." } ?: "Attachment"

internal suspend fun Context.displayFilename(uri: Uri): String = withContext(Dispatchers.IO) {
    require(uri.scheme == "content") { "Choose a file from the system picker." }
    val column = OpenableColumns.DISPLAY_NAME
    val name = try {
        contentResolver.query(uri, arrayOf(column), null, null, null)?.use {
            if (it.moveToFirst()) it.getString(it.getColumnIndexOrThrow(column)) else null
        }
    } catch (_: IllegalArgumentException) {
        null // Some document providers do not support display names.
    }
    displayFilename(name)
}

// Provider metadata is never used as a local path. Keep the temporary copy only until
// the library has imported the bytes, even when a provider fails mid-stream.
internal suspend fun Library.importUri(
    context: Context, uri: Uri, body: String? = null, suggestedMime: String? = null,
): Note = withContext(Dispatchers.IO) {
    val name = context.displayFilename(uri)
    val mime = listOf(context.contentResolver.getType(uri), suggestedMime).firstOrNull {
        !it.isNullOrBlank() && '*' !in it && it != "application/octet-stream"
    } ?: MimeTypeMap.getSingleton().getMimeTypeFromExtension(name.substringAfterLast('.', "").lowercase())
    val staging = File.createTempFile("import-", ".tmp", context.cacheDir)
    try {
        val stream = context.contentResolver.openInputStream(uri) ?: error("Could not read this file.")
        stream.use { input -> staging.outputStream().use { output -> input.copyTo(output, 128 * 1024) } }
        ensureActive()
        importFile(staging, name, mime, body?.takeIf { it.isNotBlank() })
    } finally {
        staging.delete()
    }
}

// Give viewers access to a disposable copy only. The library lives outside the
// provider's root. A random path keeps a previously granted URI from being reused.
internal suspend fun Context.externalFileIntent(source: File, file: Attachment, share: Boolean): Intent =
    withContext(Dispatchers.IO) {
        val directory = File(cacheDir, "shared-files")
        directory.mkdirs()
        val cutoff = System.currentTimeMillis() - TimeUnit.DAYS.toMillis(1)
        directory.listFiles()?.filter { it.lastModified() < cutoff }?.forEach { it.delete() }
        val extension = file.name.substringAfterLast('.', "").takeIf { it.matches(Regex("[a-zA-Z0-9]{1,16}")) }
        val copy = File(directory, UUID.randomUUID().toString() + "." + (extension ?: "bin"))
        try {
            try {
                // open_file has already made an immutable copy separate from the blob.
                // Reuse its bytes when both private directories are on the same filesystem.
                Os.link(source.path, copy.path)
            } catch (_: ErrnoException) {
                source.copyTo(copy, bufferSize = 128 * 1024)
            }
            ensureActive()
            val uri = FileProvider.getUriForFile(this@externalFileIntent, "$packageName.files", copy, file.name)
            val launch = if (share) {
                Intent(Intent.ACTION_SEND).setType(file.mime).putExtra(Intent.EXTRA_STREAM, uri)
            } else {
                Intent(Intent.ACTION_VIEW).setDataAndType(uri, file.mime)
            }
            launch.clipData = ClipData.newRawUri(file.name, uri)
            launch.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        } catch (e: Exception) {
            copy.delete()
            throw e
        }
    }

internal fun Attachment.detail(context: Context): String =
    Formatter.formatShortFileSize(context, size) + "  ·  " + if (available) "On device" else "Download needed"

private suspend fun thumbnail(library: Library, id: String, limit: Int = 1024) = withContext(Dispatchers.IO) {
    decodedImage(library.openFile(id, localOnly = true), limit)?.asImageBitmap()
}

// WebView previews re-encode a bounded copy so a single large attachment
// cannot demand its full raster size when displaying an article.
internal fun decodedImage(source: File, limit: Int): Bitmap? {
    if (Build.VERSION.SDK_INT >= 28) {
        // ImageDecoder respects the camera orientation recorded by the phone.
        return ImageDecoder.decodeBitmap(ImageDecoder.createSource(source)) { decoder, info, _ ->
            val size = maxOf(info.size.width, info.size.height)
            decoder.setTargetSampleSize(1 + (size - 1) / limit)
            decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
        }
    }
    val path = source.path
    val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
    BitmapFactory.decodeFile(path, bounds)
    val longest = maxOf(bounds.outWidth, bounds.outHeight)
    if (longest <= 0) return null
    val options = BitmapFactory.Options().apply {
        inSampleSize = 1
        while (longest / inSampleSize > limit) inSampleSize *= 2
    }
    return BitmapFactory.decodeFile(path, options)
}

@Composable
internal fun FilePanel(
    library: Library, note: Note, compact: Boolean = false,
    modifier: Modifier = Modifier, viewer: Boolean = false,
    highlight: String? = null, generation: Long = 0, open: (String) -> Unit = {},
) {
    val attachment = note.attachment ?: return
    val context = LocalContext.current
    key(note.id, attachment.blob) {
        val action = rememberAction()
        var fetched by rememberSaveable { mutableStateOf(false) }
        val file = attachment.copy(available = attachment.available || fetched)
        val pdf = file.isPdf
        LaunchedEffect(highlight) {
            if (viewer && pdf && highlight != null && !file.available) {
                action { library.openFile(note.id); fetched = true }
            }
        }
        fun launch(share: Boolean) = action {
            val local = library.openFile(note.id)
            fetched = true
            val intent = context.externalFileIntent(local, file, share)
            try {
                context.startActivity(if (share) Intent.createChooser(intent, "Share file") else intent)
            } catch (_: ActivityNotFoundException) {
                error("No installed app can open this file. Try sharing it instead.")
            }
        }
        Column(modifier.fillMaxWidth().padding(vertical = 5.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            val image = !compact && file.available && !pdf && file.mime.startsWith("image/")
            val bitmap = if (image) {
                val decoded by produceState<ImageBitmap?>(null, file.blob, viewer) {
                    value = try {
                        thumbnail(library, note.id, if (viewer) 1920 else 1024)
                    } catch (_: IOException) {
                        null
                    } catch (_: IllegalStateException) {
                        // A missing thumbnail should never prevent editing the note.
                        ensureActive()
                        null
                    }
                }
                decoded
            } else null
            if (viewer) {
                Text(file.name, maxLines = 2, overflow = TextOverflow.Ellipsis,
                    style = MaterialTheme.typography.titleMedium)
                if (pdf && file.available) {
                    PdfReader(library, note, generation, highlight, open, Modifier.weight(1f).fillMaxWidth())
                } else {
                    Label(file.detail(context))
                    Box(Modifier.weight(1f).fillMaxWidth().classicPanel().padding(8.dp),
                    contentAlignment = Alignment.Center) {
                        if (bitmap != null) Image(bitmap, file.name, Modifier.fillMaxSize())
                        else Label(if (file.available) "Use Open to view this attachment." else "Download this attachment to view it.")
                    }
                }
                FlowRow(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    if (!file.available) ClassicButton("Download", enabled = !action.busy) {
                        action { library.openFile(note.id); fetched = true }
                    }
                    ClassicButton(if (pdf) "Open externally" else "Open", enabled = !action.busy) { launch(false) }
                    ClassicButton("Share", enabled = !action.busy) { launch(true) }
                }
            } else {
                bitmap?.let {
                    Image(it, file.name, Modifier.fillMaxWidth().heightIn(max = 240.dp))
                }
                if (!compact) Text(file.name, maxLines = 2, overflow = TextOverflow.Ellipsis,
                    style = MaterialTheme.typography.titleSmall)
                Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    Label(file.detail(context), Modifier.weight(1f))
                    ClassicButton(if (file.available) "Open" else "Fetch & open", enabled = !action.busy) { launch(false) }
                    if (!compact) ClassicButton("Share", enabled = !action.busy) { launch(true) }
                }
            }
            ActionStatus(action)
        }
    }
}
