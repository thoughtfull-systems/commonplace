package systems.thoughtfull.commonplace

import androidx.compose.foundation.background
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLinkStyles
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.withLink
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.CancellationException
import org.json.JSONArray
import org.json.JSONObject

// The conversation owns scrolling and selection. Use native text instead of
// creating a separate browser and scroll area for every assistant message.
@Composable
internal fun ChatReply(library: Library, source: String) {
    var blocks by remember { mutableStateOf<JSONArray?>(null) }
    var failed by remember { mutableStateOf(false) }
    LaunchedEffect(source) {
        try {
            blocks = library.call("markdown", "body" to source, "chat" to true).getJSONArray("blocks")
            failed = false
        } catch (e: CancellationException) {
            throw e
        } catch (_: Exception) {
            failed = true
        }
    }
    SelectionContainer {
        if (failed) Text(source) else ReplyBlocks(blocks)
    }
}

internal fun AnnotatedString.Builder.replyText(nodes: JSONArray?, accent: Color) {
    nodes.each { _, node ->
        val type = node.getString("type")
        val data = node.optJSONObject("data")
        val style = when (type) {
            "emphasis" -> SpanStyle(fontStyle = FontStyle.Italic)
            "strong" -> SpanStyle(fontWeight = FontWeight.Bold)
            "strikethrough" -> SpanStyle(textDecoration = TextDecoration.LineThrough)
            "underline" -> SpanStyle(textDecoration = TextDecoration.Underline)
            "highlight" -> SpanStyle(background = accent.copy(alpha = .2f))
            else -> null
        }
        if (style != null) {
            withStyle(style) { replyText(node.optJSONArray("data"), accent) }
            return@each
        }
        val value = node.opt("data") as? String ?: ""
        when (type) {
            "soft-break" -> append(" ")
            "hard-break" -> append("\n")
            "code", "math" -> withStyle(SpanStyle(fontFamily = FontFamily.Monospace,
                background = accent.copy(alpha = .08f))) { append(data?.optString("source") ?: value) }
            "link" -> if (data != null) {
                val url = data.getString("url")
                val content = data.optJSONArray("content")
                if (url.startsWith("https://") || url.startsWith("http://")) {
                    val style = TextLinkStyles(SpanStyle(color = accent, textDecoration = TextDecoration.Underline))
                    withLink(LinkAnnotation.Url(url, style)) { replyText(content, accent) }
                } else replyText(content, accent)
            }
            "wiki-link", "embed" -> if (data != null) {
                val label = data.optJSONArray("label")
                if (label != null) replyText(label, accent)
                else append(data.text("label") ?: data.getString("target"))
            }
            "image" -> append(data?.optString("alt").orEmpty())
            else -> append(value)
        }
    }
}

@Composable
private fun ReplyBlocks(blocks: JSONArray?) {
    val accent = MaterialTheme.colorScheme.primary
    Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        blocks.each { _, block ->
            val obj = block.optJSONObject("data")
            val children = block.optJSONArray("data")
            when (block.getString("type")) {
                "paragraph", "heading" -> {
                    val content = obj?.optJSONArray("content") ?: children
                    val text = remember(content, accent) { buildAnnotatedString { replyText(content, accent) } }
                    val type = MaterialTheme.typography
                    val style = when (obj?.optInt("level")) {
                        1 -> type.headlineSmall
                        2 -> type.titleLarge
                        null -> type.bodyLarge
                        else -> type.titleMedium
                    }
                    Text(text, style = style, fontWeight = if (obj != null) FontWeight.Bold else null)
                }
                "list" -> if (obj != null) {
                    val start = if (obj.isNull("start")) null else obj.getLong("start")
                    obj.getJSONArray("items").each { i, item ->
                        val marker = when {
                            !item.isNull("checked") -> if (item.getBoolean("checked")) "☑" else "☐"
                            start != null -> (start + i).toString() + "."
                            else -> "•"
                        }
                        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            Text(marker)
                            ReplyBlocks(item.optJSONArray("blocks"))
                        }
                    }
                }
                "quote" -> Row(Modifier.height(IntrinsicSize.Min)) {
                    Spacer(Modifier.fillMaxHeight().width(3.dp).background(accent))
                    Spacer(Modifier.width(10.dp))
                    ReplyBlocks(children)
                }
                "rule" -> HorizontalDivider()
                "table" -> if (obj != null) {
                    val rows = obj.getJSONArray("rows")
                    Column(Modifier.horizontalScroll(rememberScrollState())) {
                        for (i in 0 until rows.length()) {
                            val row = rows.getJSONArray(i)
                            Row {
                                for (j in 0 until row.length()) {
                                    val header = i < obj.optInt("header_rows") || j < obj.optInt("header_columns")
                                    Box(Modifier.width(144.dp).then(if (header) Modifier.background(accent.copy(alpha = .1f))
                                        else Modifier).padding(6.dp)) {
                                        ReplyBlocks(row.getJSONArray(j))
                                    }
                                }
                            }
                            HorizontalDivider(Modifier.width((144 * row.length()).dp))
                        }
                    }
                }
                else -> Text(obj?.getString("text") ?: block.getString("data"),
                    Modifier.fillMaxWidth().classicPanel().padding(10.dp), fontFamily = FontFamily.Monospace)
            }
        }
    }
}
