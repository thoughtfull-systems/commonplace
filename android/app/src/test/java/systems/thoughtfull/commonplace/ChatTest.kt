package systems.thoughtfull.commonplace

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import kotlinx.coroutines.runBlocking
import org.json.JSONArray
import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

class ChatTest {
    @get:Rule val data = TemporaryFolder()

    @Test fun markdownReplyUsesNativeStylesAndKeepsCitationNumbers() = runBlocking {
        Library(data.newFolder()).use { library ->
            val source = "- **Coordination.** Help *others* & listen. [1][3]\n- `**literal**`"
            val page = library.call("markdown", "body" to source, "chat" to true)
            assertFalse(page.has("embeds"))
            val list = page.getJSONArray("blocks").getJSONObject(0)
            assertEquals("list", list.getString("type"))
            val items = list.getJSONObject("data").getJSONArray("items")
            fun item(i: Int) = buildAnnotatedString {
                val block = items.getJSONObject(i).getJSONArray("blocks").getJSONObject(0)
                replyText(block.getJSONArray("data"), Color.Blue)
            }
            val answer = item(0)
            assertEquals("Coordination. Help others & listen. [1][3]", answer.text)
            assertTrue(answer.spanStyles.any { it.item.fontWeight == FontWeight.Bold })
            assertTrue(answer.spanStyles.any { it.item.fontStyle == FontStyle.Italic })
            assertEquals("**literal**", item(1).text)
        }
    }

    @Test fun webCitationIsAnInlineLink() = runBlocking {
        Library(data.newFolder()).use { library ->
            val url = "https://bank.example/offer"
            val page = library.call("markdown", "body" to "Terms [\\[2\\]](<$url>).", "chat" to true)
            val block = page.getJSONArray("blocks").getJSONObject(0)
            val answer = buildAnnotatedString { replyText(block.getJSONArray("data"), Color.Blue) }
            assertEquals("Terms [2].", answer.text)
            val link = answer.getLinkAnnotations(0, answer.length).single().item
            assertEquals(url, (link as androidx.compose.ui.text.LinkAnnotation.Url).url)
        }
    }

    @Test fun privateSettingsSurviveReopenAndRequireExplicitAccess() = runBlocking {
        val directory = data.newFolder()
        Library(directory).use { library ->
            val initial = library.call("chat_state")
            assertFalse(initial.getBoolean("configured"))
            assertEquals("", initial.getString("title"))
            assertTrue(initial.getJSONArray("models").length() > 1)
            assertTrue(runCatching { library.call("chat_test_key") }.isFailure)
            assertTrue(runCatching { library.call("chat_test_key", "key" to "two words") }.isFailure)
            assertEquals(0, initial.getJSONObject("settings").getJSONArray("spaces").length())
            val space = library.status().captureSpace
            val instructions = library.create("memo", "Prefer concise answers")
            val generation = library.status().generation
            library.call("chat_configure", "model" to "test-model", "key" to "local-test-key",
                "spaces" to JSONArray(listOf(space)), "instructions" to instructions.id)
            assertEquals(generation, library.status().generation)
        }
        Library(directory).use { library ->
            val state = library.call("chat_state")
            assertTrue(state.getBoolean("configured"))
            assertFalse(state.toString().contains("local-test-key"))
            assertEquals("test-model", state.getJSONObject("settings").getString("model"))
            assertEquals("test-model", state.getJSONArray("models").getString(0))
            assertEquals("Prefer concise answers", state.getString("instructions-title"))
            library.call("chat_configure", "model" to "test-model", "spaces" to JSONArray(), "key" to "")
            assertFalse(library.call("chat_state").getBoolean("configured"))
            assertTrue(runCatching { library.call("chat_send", "question" to "Hello") }.isFailure)
            assertEquals(0, library.call("chat_state").getJSONArray("turns").length())
        }
    }
}
