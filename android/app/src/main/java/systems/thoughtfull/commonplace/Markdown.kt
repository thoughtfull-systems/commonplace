package systems.thoughtfull.commonplace

import android.content.Intent
import android.graphics.Bitmap
import android.graphics.Color as AndroidColor
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.net.toUri
import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream
import java.util.concurrent.Semaphore
import kotlinx.coroutines.runBlocking
import org.json.JSONArray
import org.json.JSONObject
import systems.thoughtfull.commonplace.core.markdownListKey

internal fun continueMarkdownList(previous: TextFieldValue, next: TextFieldValue): TextFieldValue {
    val cursor = previous.selection.start
    if (previous.composition != null || next.composition != null || !previous.selection.collapsed ||
        !next.selection.collapsed || next.selection.start != cursor + 1 ||
        next.text.length != previous.text.length + 1 || next.text.getOrNull(cursor) != '\n' ||
        next.text.removeRange(cursor, cursor + 1) != previous.text
    ) return next
    return applyMarkdownListKey(previous, "enter") ?: next
}

internal fun applyMarkdownListKey(previous: TextFieldValue, key: String): TextFieldValue? {
    if (!previous.selection.collapsed || previous.composition != null) return null
    val result = markdownListKey(previous.text, previous.selection.start.toUInt(), key) ?: return null
    val change = JSONObject(result)
    return TextFieldValue(change.getString("body"), TextRange(change.getInt("cursor")))
}

private fun escaped(text: String): String = buildString {
    for (c in text) append(when (c) {
        '&' -> "&amp;"
        '<' -> "&lt;"
        '>' -> "&gt;"
        '"' -> "&quot;"
        '\'' -> "&#39;"
        else -> c.toString()
    })
}

internal inline fun JSONArray?.each(block: (Int, JSONObject) -> Unit) {
    if (this != null) for (i in 0 until length()) optJSONObject(i)?.let { block(i, it) }
}

private const val imageOrigin = "commonplace-image://attachment/"
private val imageWorkers = Semaphore(2)

internal class MarkdownHtml(private val data: JSONObject) {
    private val embeds = data.optJSONObject("embeds")
    private val images = mutableSetOf<String>()
    private fun inlineImage(target: String, label: String?, out: StringBuilder): Boolean {
        val id = target.removePrefix("commonplace:note/").substringBefore('#')
        val file = embeds?.optJSONObject(id) ?: return false
        if (file.text("id") != id || file.text("file-mime")?.startsWith("image/") != true) return false
        val alt = escaped(label?.takeIf { it.isNotBlank() } ?: file.text("file-name") ?: "Image")
        // A local URL has no access to arbitrary files or remote page content.
        images.add(imageOrigin + id)
        out.append("""<a href="commonplace:note/${escaped(id)}"><img class="attachment" src="$imageOrigin${escaped(id)}" alt="$alt"></a>""")
        return true
    }

    fun imageId(url: String) = url.takeIf { it in images }?.removePrefix(imageOrigin)

    private val drawings = data.getJSONObject("drawings")
    private val titles = data.getJSONObject("titles")

    fun body(): String = buildString { blocks(data.getJSONArray("blocks"), this) }

    private fun draw(kind: String, source: String, out: StringBuilder) {
        val drawing = drawings.optJSONObject("$kind/$source")
        val png = drawing?.text("png")
        if (png == null) {
            val message = drawing?.text("error")?.let(::escaped).orEmpty()
            out.append("<code title=\"$message\">${escaped(source)}</code>")
        } else {
            val width = drawing.optInt("width")
            out.append("<img class=\"$kind\" width=\"$width\" src=\"data:image/png;base64,$png\" alt=\"${escaped(source)}\">")
        }
    }

    private fun inlines(nodes: JSONArray?, out: StringBuilder) {
        nodes.each { _, node ->
            val value = node.opt("data") as? String ?: ""
            val row = node.optJSONObject("data")
            val tag = when (node.text("type")) {
                "emphasis" -> "em"
                "strong" -> "strong"
                "strikethrough" -> "s"
                "underline" -> "u"
                "highlight" -> "mark"
                else -> null
            }
            if (tag != null) {
                out.append("<$tag>")
                inlines(node.optJSONArray("data"), out)
                out.append("</$tag>")
                return@each
            }
            fun link(url: String, label: () -> Unit) {
                val allowed = url.startsWith("commonplace:note/") || url.startsWith("https://") || url.startsWith("http://")
                if (allowed) out.append("<a href=\"${escaped(url)}\">")
                label()
                if (allowed) out.append("</a>")
            }
            when (node.text("type")) {
                "soft-break" -> out.append(' ')
                "hard-break" -> out.append("<br>")
                "code" -> out.append("<code>${escaped(value)}</code>")
                "math" -> if (row != null) draw(if (row.optBoolean("display")) "display" else "inline",
                    row.optString("source"), out)
                "link" -> if (row != null) link(row.optString("url")) { inlines(row.optJSONArray("content"), out) }
                "wiki-link", "embed" -> if (row != null) {
                    if (node.text("type") == "embed" && inlineImage(row.optString("target"), row.text("label"), out))
                        return@each
                    val target = row.optString("target")
                    val id = target.substringBefore('#')
                    link("commonplace:note/$target") {
                        val richLabel = row.optJSONArray("label")
                        if (richLabel == null) out.append(escaped(row.text("label") ?: titles.text(id) ?: id))
                        else inlines(richLabel, out)
                    }
                }
                "image" -> if (row != null && !inlineImage(row.optString("url"), row.text("alt"), out))
                    out.append(escaped(row.optString("alt")))
                else -> out.append(escaped(value))
            }
        }
    }

    private fun blocks(nodes: JSONArray?, out: StringBuilder) {
        nodes.each { _, node ->
            val obj = node.optJSONObject("data")
            val children = node.optJSONArray("data")
            val value = node.opt("data") as? String ?: ""
            when (node.text("type")) {
                "heading" -> if (obj != null) {
                    val level = obj.optInt("level").coerceIn(1, 6)
                    out.append("<h$level>")
                    inlines(obj.optJSONArray("content"), out)
                    out.append("</h$level>")
                }
                "paragraph" -> { out.append("<p>"); inlines(children, out); out.append("</p>") }
                "code" -> out.append("<pre><code>${escaped(obj?.optString("text").orEmpty())}</code></pre>")
                "html" -> out.append("<pre>${escaped(value)}</pre>")
                "rule" -> out.append("<hr>")
                "math" -> draw("display", value, out)
                "diagram" -> draw("diagram", value, out)
                "quote" -> { out.append("<blockquote>"); blocks(children, out); out.append("</blockquote>") }
                "list" -> if (obj != null) {
                    val ordered = !obj.isNull("start")
                    val tag = if (ordered) "ol" else "ul"
                    out.append(if (ordered) "<ol start=\"${obj.optLong("start")}\">" else "<ul>")
                    obj.optJSONArray("items").each { _, item ->
                        out.append("<li>")
                        if (!item.isNull("checked")) out.append(if (item.optBoolean("checked")) "☑ " else "☐ ")
                        blocks(item.optJSONArray("blocks"), out)
                        out.append("</li>")
                    }
                    out.append("</$tag>")
                }
                "table" -> if (obj != null) {
                    val rows = obj.getJSONArray("rows")
                    out.append("<div class=\"table\"><table>")
                    for (r in 0 until rows.length()) {
                        val row = rows.getJSONArray(r)
                        out.append("<tr>")
                        for (c in 0 until row.length()) {
                            val tag = if (r < obj.optInt("header_rows") || c < obj.optInt("header_columns")) "th" else "td"
                            val alignment = obj.optJSONArray("alignments")?.optString(c)
                                ?.takeIf { it in listOf("left", "center", "right") } ?: "left"
                            out.append("<$tag style=\"text-align:$alignment\">")
                            blocks(row.getJSONArray(c), out)
                            out.append("</$tag>")
                        }
                        out.append("</tr>")
                    }
                    out.append("</table></div>")
                }
            }
        }
    }
}

// WebView calls this on an IO thread. Only Commonplace's attachment layer may
// fetch a missing blob from a paired peer. A failed fetch leaves a tappable alt label.
private fun embeddedImage(library: Library, id: String): WebResourceResponse? {
    val path = try {
        runBlocking { library.openFile(id) }
    } catch (_: Exception) {
        return null
    }
    imageWorkers.acquireUninterruptibly()
    return try {
        val bitmap = decodedImage(path, 1280) ?: return null
        val output = ByteArrayOutputStream()
        val mime = if (bitmap.hasAlpha()) "image/png" else "image/jpeg"
        val format = if (bitmap.hasAlpha()) Bitmap.CompressFormat.PNG else Bitmap.CompressFormat.JPEG
        val encoded = try {
            bitmap.compress(format, 87, output)
        } finally {
            bitmap.recycle()
        }
        if (encoded) WebResourceResponse(mime, null, ByteArrayInputStream(output.toByteArray())) else null
    } catch (_: Exception) {
        null
    } finally {
        imageWorkers.release()
    }
}

@Composable
fun MarkdownPreview(library: Library, source: String, modifier: Modifier, open: (String) -> Unit) {
    val context = LocalContext.current
    val dark = isSystemInDarkTheme()
    val onOpen by rememberUpdatedState(open)
    var document by remember { mutableStateOf<MarkdownHtml?>(null) }
    var error by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(source) {
        try {
            val page = library.call("markdown", "body" to source)
            error = null
            document = MarkdownHtml(page)
        } catch (e: IllegalStateException) {
            error = e.message
        }
    }
    val rendered = document
    when {
        error != null -> Text(error.orEmpty(), Modifier.padding(12.dp), color = MaterialTheme.colorScheme.error)
        rendered == null -> LinearProgressIndicator(Modifier.fillMaxWidth())
        else -> key(rendered, dark) {
            val body = remember(rendered) { rendered.body() }
            val browser = remember {
                WebView(context).apply {
                    setBackgroundColor(AndroidColor.TRANSPARENT)
                    settings.blockNetworkLoads = true
                    settings.allowFileAccess = false
                    settings.allowContentAccess = false
                    webViewClient = object : WebViewClient() {
                        override fun shouldInterceptRequest(view: WebView, request: WebResourceRequest): WebResourceResponse? {
                            if (request.url.scheme == "data") return null
                            val id = rendered.imageId(request.url.toString())
                            return id?.let { embeddedImage(library, it) }
                                ?: WebResourceResponse("text/plain", "UTF-8", 404, "Unavailable", emptyMap(), ByteArrayInputStream(ByteArray(0)))
                        }

                        override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean {
                            val url = request.url.toString()
                            if (url.startsWith("commonplace:note/")) {
                                onOpen(url.substringAfter('/'))
                            } else if (request.url.scheme in listOf("http", "https")) {
                                runCatching { context.startActivity(Intent(Intent.ACTION_VIEW, url.toUri())) }
                            }
                            return true
                        }
                    }
                    val foreground = if (dark) "#f5ece2" else "#252321"
                    val background = if (dark) "#211f1d" else "#fffaf2"
                    val accent = if (dark) "#edaf6d" else "#2d3c58"
                    val html = """
                        <!doctype html><html><head><meta charset="utf-8">
                        <meta name="viewport" content="width=device-width, initial-scale=1">
                        <meta http-equiv="Content-Security-Policy"
                          content="default-src 'none'; img-src data: commonplace-image:; style-src 'unsafe-inline'">
                        <style>
                        body { font: 16px/1.55 system-ui, sans-serif; margin: 14px; color: $foreground;
                               overflow-wrap: anywhere; }
                        h1,h2,h3,p { margin: 0 0 .7em; }
                        a { color: $accent; }
                        blockquote { border-left: 3px solid $accent; margin-left: 0; padding-left: .8em; }
                        pre { overflow-x: auto; padding: 10px; background: $background; }
                        .table { overflow-x: auto; margin-bottom: .8em; }
                        table { border-collapse: collapse; }
                        td,th { padding: 8px; border: 1px solid $accent; }
                        th { background: $background; }
                        td p, th p, li p { margin: 0; }
                        img { max-width: 100%; background: #fffaf2; border-radius: 3px; }
                        img.inline { vertical-align: middle; max-height: 2em; width: auto; }
                        img.attachment { display: block; margin: .75em auto; height: auto; }
                        img.display,img.diagram { display: block; margin: .6em 0; }
                        </style></head><body>$body</body></html>
                    """.trimIndent()
                    loadDataWithBaseURL(null, html, "text/html", "UTF-8", null)
                }
            }
            DisposableEffect(browser) { onDispose { browser.destroy() } }
            AndroidView(factory = { browser }, modifier = modifier)
        }
    }
}
