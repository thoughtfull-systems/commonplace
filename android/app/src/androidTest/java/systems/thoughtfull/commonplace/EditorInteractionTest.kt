package systems.thoughtfull.commonplace

import androidx.compose.foundation.layout.Column
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import kotlinx.coroutines.runBlocking
import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import java.nio.file.Files

@OptIn(ExperimentalTestApi::class)
@RunWith(AndroidJUnit4::class)
class EditorInteractionTest {
    @get:Rule val ui = createComposeRule()

    private val activeProject = mutableStateOf<String?>(null)

    private fun withProject(test: suspend (Library, Note) -> Unit) = runBlocking {
        val cache = InstrumentationRegistry.getInstrumentation().targetContext.cacheDir
        val folder = Files.createTempDirectory(cache.toPath(), "editor-").toFile()
        try {
            Library(folder).use { library ->
                val project = library.create("project", "Kitchen garden")
                val status = library.status()
                val drafts = mutableMapOf<String, String>()
                ui.setContent {
                    val id = activeProject.value ?: project.id
                    key(id) { Column { Editor(library, id, status, drafts, {}, {}, chat = {}) } }
                }
                await(hasText("Add project notes…"))
                test(library, project)
                ui.waitForIdle()
            }
        } finally {
            folder.deleteRecursively()
        }
    }

    private fun await(matcher: SemanticsMatcher): SemanticsNodeInteraction {
        ui.waitUntil(8000) { ui.onAllNodes(matcher).fetchSemanticsNodes().isNotEmpty() }
        return ui.onNode(matcher)
    }

    private fun button(text: String) = await(hasText(text)).performScrollTo().performClick()

    @Test fun inlineAddPreservesFocusDraftAndParentAndSavesTheChildOnClose() = withProject { library, project ->
        button("Add a task")
        val quick = await(hasSetTextAction() and hasImeAction(ImeAction.Next))
        quick.assertIsFocused().performTextInput("Buy seeds")
        quick.performImeAction()
        await(hasText("Buy seeds"))
        quick.assertIsFocused().performTextInput("Keep typing")
        button("Buy seeds")
        button("Add task notes…")
        val notes = await(hasSetTextAction() and isFocused() and hasText("Buy seeds", substring = true))
        notes.performTextInput("Compare varieties.")
        notes.assertIsFocused().assertTextContains("Compare varieties.", substring = true)
        notes.performKeyInput { pressKey(Key.Escape) }
        await(hasText("Buy seeds") and hasClickAction())
        ui.waitUntil(8000) {
            ui.onAllNodes(hasContentDescription("Close task editor")).fetchSemanticsNodes().isEmpty()
        }
        await(hasSetTextAction() and hasText("Kitchen garden", substring = true)).assertIsFocused()
        await(hasText("Keep typing")).performScrollTo().assertIsDisplayed()
        val task = library.list(project = project.id).single()
        assertEquals("Buy seeds\nCompare varieties.", task.body)
        assertEquals(project.body, library.get(project.id).body)
    }

    @Test fun longNotesKeepOneImeSelectionThroughScrollAndUndo() = withProject { library, _ ->
        val source = buildString {
            repeat(430) { append("Paragraph $it with **seeds** and _bulbs_ to plant by the fence.\n") }
            append("Last row")
        }
        val memo = library.create("memo", source)
        ui.runOnIdle { activeProject.value = memo.id }
        val field = await(hasSetTextAction() and hasText("Paragraph 0", substring = true))
        field.performClick()
        field.performTextInputSelection(TextRange(source.length), relativeToOriginalText = true)
        await(hasText("Last row", substring = true) and hasSetTextAction())
        field.performTextInput(" here")
        field.performKeyInput { pressKey(Key.DirectionLeft) }
        field.performTextInput("!")
        await(hasText("Last row her!e", substring = true))
        button("Undo")
        await(hasText("Last row here", substring = true))
        ui.onRoot().performTouchInput { swipeDown() }
        ui.onRoot().performTouchInput { swipeDown() }
        ui.waitForIdle()
        field.performTextInputSelection(TextRange(3), relativeToOriginalText = true)
        await(hasText("Paragraph 0", substring = true))
        field.performTextInput("x")
        ui.waitUntil(8000) {
            runBlocking { library.get(memo.id).body == "Parx" + source.drop(3) + " here" }
        }
    }

    @Test fun unsubmittedTitlesStayWithTheirOwnProject() = withProject { library, first ->
        val other = library.create("project", "Community garden")
        button("Add a task")
        await(hasImeAction(ImeAction.Next)).performTextInput("Kitchen draft")
        ui.runOnIdle { activeProject.value = other.id }
        button("Add a task")
        await(hasImeAction(ImeAction.Next)).performTextInput("Community draft")
        ui.runOnIdle { activeProject.value = first.id }
        await(hasText("Kitchen draft")).assertIsNotFocused()
        ui.runOnIdle { activeProject.value = other.id }
        await(hasText("Community draft")).assertIsNotFocused()
        assertTrue(library.list(project = first.id).isEmpty())
        assertTrue(library.list(project = other.id).isEmpty())
    }

    @Test fun scheduledDatesAreInheritedAndInvalidDueDatesStayInTheMenu() = withProject { library, project ->
        val task = library.create("task", "Order seedlings", project = project.id)
        await(hasContentDescription("Scheduled date", substring = true)).performClick()
        await(hasText("Today")).performClick()
        ui.waitUntil(8000) { runBlocking { library.get(project.id).scheduled != null } }
        button("Order seedlings")
        val field = await(hasSetTextAction() and hasText("Order seedlings", substring = true))
        val inherited = await(hasContentDescription("Scheduled date · Inherited", substring = true))
        inherited.performScrollTo().assertIsDisplayed()
        ui.onAllNodes(hasContentDescription("Due date", substring = true)).onLast().performScrollTo().performClick()
        val date = await(hasImeAction(ImeAction.Done))
        date.performTextInput("2031-02-30")
        date.performImeAction()
        await(hasText("Enter a valid date as YYYY-MM-DD"))
        assertNull(library.get(task.id).due)
        date.performTextReplacement("2031-04-01")
        date.performImeAction()
        ui.waitUntil(8000) { runBlocking { library.get(task.id).due == "2031-04-01" } }
        field.assertExists()
        assertNull(library.get(task.id).scheduled)
    }

    @Test fun renamePreservesNewNotesAndCompletionCanBeRevealed() = withProject { library, project ->
        val task = library.create("task", "Buy seeds", project = project.id)
        button("Add project notes…")
        val body = await(hasSetTextAction() and hasText("Kitchen garden", substring = true))
        body.performTextInput("Remember the frost date.")
        await(hasContentDescription("Task actions")).performScrollTo().performClick()
        await(hasText("Rename")).performClick()
        val title = await(hasSetTextAction() and hasImeAction(ImeAction.Done))
        val remote = library.edit(task.id, "Buy seeds\nBring the shopping list.", task.version)
        title.performTextReplacement("Buy bulbs")
        title.performImeAction()
        await(hasText("Buy bulbs") and hasClickAction())
        val saved = library.get(task.id)
        assertNotEquals(remote.version, saved.version)
        assertEquals("Buy bulbs\nBring the shopping list.", saved.body)
        await(hasContentDescription("Toggle Buy bulbs")).performClick()
        await(hasText("1 of 1"))
        ui.onNodeWithText("Buy bulbs").assertDoesNotExist()
        button("Show completed")
        await(hasText("Buy bulbs")).assertIsDisplayed()
        assertEquals("Kitchen garden\nRemember the frost date.", library.get(project.id).body)
    }

    @Test fun upAndEnterCreateEvenWhenThereIsAnExistingMatch() = withProject { library, project ->
        library.create("memo", "Long garden checklist")
        button("Add project notes…")
        val field = await(hasSetTextAction() and hasText("Kitchen garden", substring = true))
        field.performTextInput("[")
        field.performTextInput("[")
        val search = await(hasImeAction(ImeAction.Go) and isFocused())
        search.performTextInput("garden checklist")
        await(hasText("Long garden checklist")).assertIsDisplayed()
        search.performKeyInput {
            pressKey(Key.DirectionUp)
            pressKey(Key.Enter)
        }
        ui.waitUntil(8000) { runBlocking { library.get(project.id).links.isNotEmpty() } }
        val target = library.get(library.get(project.id).links.single())
        assertEquals("# garden checklist", target.body)
        assertEquals(project.space, target.space)
        field.assertIsFocused()
    }

    @Test fun escapeLeavesTheBracketsAndTheSameUndoHistory() = withProject { _, _ ->
        button("Add project notes…")
        val field = await(hasSetTextAction() and hasText("Kitchen garden", substring = true))
        field.performTextInput("[")
        field.performTextInput("[")
        await(hasImeAction(ImeAction.Go) and isFocused()).performKeyInput { pressKey(Key.Escape) }
        field.assertIsFocused().assertTextContains("[[", substring = true)
        button("Undo")
        field.assert(hasText("[[", substring = true).not())
    }

    @Test fun projectNotesUndoAndTypedPickerReturnToTheSameField() = withProject { library, project ->
        val existing = library.create("memo", "Garden reference")
        button("Add project notes…")
        val body = await(hasSetTextAction() and hasText("Kitchen garden", substring = true))
        body.assertIsFocused().performTextInput("Check for shade.")
        button("Undo")
        button("Undo")
        await(hasText("Add project notes…"))
        button("Add project notes…")
        body.performTextInput("[")
        body.performTextInput("[")
        val search = await(hasSetTextAction() and isFocused() and hasImeAction(ImeAction.Go))
        search.performTextInput("Garden reference")
        search.performImeAction()
        await(hasText("Kitchen garden", substring = true) and hasSetTextAction() and isFocused())
        body.performTextInput(" done")
        ui.waitUntil(8000) {
            runBlocking { library.get(project.id).body.endsWith("]] done") }
        }
        val saved = library.get(project.id)
        assertEquals("Kitchen garden\n[[" + existing.id + "]] done", saved.body)
    }
}
