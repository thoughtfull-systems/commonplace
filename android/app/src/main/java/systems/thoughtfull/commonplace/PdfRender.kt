package systems.thoughtfull.commonplace

import android.annotation.SuppressLint
import android.graphics.Bitmap
import android.graphics.Color
import android.graphics.Point
import android.graphics.pdf.PdfRenderer
import android.graphics.pdf.PdfRendererPreV
import android.graphics.pdf.models.selection.PageSelection
import android.graphics.pdf.models.selection.SelectionBoundary
import android.os.Build
import android.os.ParcelFileDescriptor
import android.os.ext.SdkExtensions
import androidx.core.graphics.createBitmap
import java.io.File
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlin.math.roundToInt
import kotlin.math.sqrt

// PdfRenderer takes ownership of its descriptor. Keep a single page open only
// for the duration of a worker call, including cancellation and error paths.
private inline fun <R : AutoCloseable, T> File.withRenderer(
    create: (ParcelFileDescriptor) -> R, block: (R) -> T,
): T {
    val input = ParcelFileDescriptor.open(this, ParcelFileDescriptor.MODE_READ_ONLY)
    val renderer = try {
        create(input)
    } catch (error: Exception) {
        input.close()
        throw error
    }
    return renderer.use(block)
}

private inline fun <T> File.withPdf(block: (PdfRenderer) -> T) = withRenderer(::PdfRenderer, block)

internal suspend fun File.pdfPageCount() = withContext(Dispatchers.IO) {
    withPdf { renderer -> renderer.pageCount.also { check(it > 0) { "This PDF has no pages." } } }
}

internal suspend fun File.pdfRatio(number: Int) = withContext(Dispatchers.IO) {
    withPdf { renderer -> renderer.openPage(number - 1).use {
        require(it.width > 0 && it.height > 0)
        it.height.toFloat() / it.width
    } }
}

// Serialize page rasterization so a fast fling cannot queue a large number of
// bitmaps on Android's native heap. Cancelled requests drop out of the queue.
@OptIn(kotlinx.coroutines.ExperimentalCoroutinesApi::class)
private val renderWorker = Dispatchers.IO.limitedParallelism(1)

internal suspend fun File.renderPdf(number: Int, targetWidth: Int = 1280): Bitmap = withContext(renderWorker) {
    withPdf { renderer ->
        renderer.openPage(number - 1).use { page ->
            val width = page.width.toDouble()
            val height = page.height.toDouble()
            require(width > 0 && height > 0) { "This PDF page has no visible area." }
            // Bound both dimensions and total memory even for very large scans.
            val scale = minOf(targetWidth / width, 4096 / maxOf(width, height), sqrt(4_000_000 / (width * height)))
            createBitmap(maxOf(1, (width * scale).roundToInt()), maxOf(1, (height * scale).roundToInt()),
                Bitmap.Config.ARGB_8888).apply {
                eraseColor(Color.WHITE)
                page.render(this, null, null, PdfRenderer.Page.RENDER_MODE_FOR_DISPLAY)
            }
        }
    }
}

internal val supportsPdfSelection: Boolean
    get() = Build.VERSION.SDK_INT >= 35 || (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S &&
        SdkExtensions.getExtensionVersion(Build.VERSION_CODES.S) >= 13)

// The caller checks both platform alternatives. Requiring only the extension
// here would also require it on Android 15's native PdfRenderer path.
@SuppressLint("NewApi")
private fun selectText(
    width: Int, height: Int, x1: Int, y1: Int, x2: Int, y2: Int,
    selectContent: (SelectionBoundary, SelectionBoundary) -> PageSelection?,
): PdfSelection? {
    val w = width.toFloat()
    val h = height.toFloat()
    fun boundary(x: Int, y: Int) = SelectionBoundary(Point(
        pixels(x, w).toInt().coerceAtMost(width - 1), pixels(y, h).toInt().coerceAtMost(height - 1)))
    val contents = selectContent(boundary(x1, y1), boundary(x2, y2))?.selectedTextContents ?: return null
    val quote = contents.joinToString("\n") { it.text }.trim()
    val boxes = contents.flatMap { it.bounds }.mapNotNull {
        PdfBox.from(normalized(it.left, w), normalized(it.top, h), normalized(it.right, w), normalized(it.bottom, h))
    }
    return if (quote.isNotBlank() && boxes.isNotEmpty()) PdfSelection(quote, boxes) else null
}

internal suspend fun File.pdfSelection(number: Int, x1: Int, y1: Int, x2: Int, y2: Int): PdfSelection =
    withContext(Dispatchers.IO) {
        val text = try {
            when {
                Build.VERSION.SDK_INT >= 35 -> withPdf { renderer ->
                    renderer.openPage(number - 1).use {
                        selectText(it.width, it.height, x1, y1, x2, y2, it::selectContent)
                    }
                }
                Build.VERSION.SDK_INT >= Build.VERSION_CODES.S &&
                    SdkExtensions.getExtensionVersion(Build.VERSION_CODES.S) >= 13 ->
                    withRenderer(::PdfRendererPreV) { renderer ->
                        renderer.openPage(number - 1).use {
                            selectText(it.width, it.height, x1, y1, x2, y2, it::selectContent)
                        }
                    }
                else -> null
            }
        } catch (_: RuntimeException) {
            null // A PDF without selectable text still supports area highlights.
        }
        if (text != null) return@withContext text
        val box = PdfBox.from(x1, y1, x2, y2) ?: error("Press and hold, then drag across an area of the page.")
        PdfSelection("", listOf(box))
    }
