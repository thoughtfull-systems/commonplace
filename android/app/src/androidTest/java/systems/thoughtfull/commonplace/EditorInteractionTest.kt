package systems.thoughtfull.commonplace

import androidx.compose.foundation.layout.Column
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.text.TextLayoutResult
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

    private val syncs = mutableStateOf(0L)
    private val activeProject = mutableStateOf<String?>(null)

    private fun withProject(taskBody: String? = null, test: suspend (Library, Note) -> Unit) = runBlocking {
        val cache = InstrumentationRegistry.getInstrumentation().targetContext.cacheDir
        val folder = Files.createTempDirectory(cache.toPath(), "editor-").toFile()
        try {
            Library(folder).use { library ->
                val project = library.create("project", "Kitchen garden")
                if (taskBody != null) library.create("task", taskBody, project = project.id)
                val status = library.status()
                val drafts = mutableMapOf<String, String>()
                ui.setContent {
                    val id = activeProject.value ?: project.id
                    key(id) { Column { Editor(library, id, status.copy(generation = status.generation + syncs.value), drafts, {}, {}, chat = {}) } }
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

    private fun SemanticsNodeInteraction.layout(): TextLayoutResult {
        val results = mutableListOf<TextLayoutResult>()
        performSemanticsAction(SemanticsActions.GetTextLayoutResult) { it(results) }
        return results.single()
    }

    @Test fun tappingALoadedImageRevealsTheEditableSourceWithoutSavingAnEdit() = withProject { library, _ ->
        val cache = InstrumentationRegistry.getInstrumentation().targetContext.cacheDir
        val file = Files.createTempFile(cache.toPath(), "inline", ".png").toFile()
        val photo = try {
            val image = android.graphics.Bitmap.createBitmap(120, 55, android.graphics.Bitmap.Config.ARGB_8888)
            image.eraseColor(android.graphics.Color.BLUE)
            file.outputStream().use { assertTrue(image.compress(android.graphics.Bitmap.CompressFormat.PNG, 100, it)) }
            library.importFile(file, "blue.png", "image/png")
        } finally {
            file.delete()
        }
        val embed = "![[${photo.id}|blue]]"
        val text = "before $embed after\nend"
        val memo = library.create("memo", text)
        ui.runOnIdle { activeProject.value = memo.id }
        val field = await(hasSetTextAction() and hasText("before", substring = true))
        ui.waitUntil(8000) { field.layout().layoutInput.text.text.contains('\u00a0') }
        val picture = field.layout()
        val at = picture.layoutInput.text.text.indexOf('\u00a0')
        val position = Offset(picture.getBoundingBox(at).center.x, picture.getLineBaseline(0) - 15f)
        field.performTouchInput { click(position) }
        field.assertIsFocused()
        val editable = field.layout().layoutInput.text.text
        assertTrue(editable.contains(embed))
        field.performTextInputSelection(TextRange(text.lastIndex), relativeToOriginalText = true)
        ui.waitForIdle()
        val restored = field.layout()
        assertEquals(picture.size, restored.size)
        assertEquals(picture.layoutInput.text, restored.layoutInput.text)
        assertEquals(memo.version, library.get(memo.id).version)
    }

    // Port the desktop inactive-widget click and header tests through real
    // Compose pointer input. Tapping a grid must hit the cell visible at press time.
    @Test fun tappingAnUnfocusedGridSelectsExactMarkdownAndUndoRebuildsTheGrid() = withProject { library, _ ->
        val source = "before\n\n| first | other |\n|---|---|\n| roses | **seeds** |\n\nafter"
        val memo = library.create("memo", source)
        ui.runOnIdle { activeProject.value = memo.id }
        val editor = await(hasSetTextAction() and hasText("before", substring = true))
        val before = editor.layout()
        val top = before.getLineTop(2)
        val height = before.getLineBottom(0) - before.getLineTop(0)
        assertFalse(before.layoutInput.text.text.contains("seeds"))
        val x = (before.getLineRight(0) - before.getLineLeft(0)) * 1.65f
        editor.performTouchInput { click(Offset(x, top + 2.2f * height)) }
        val start = source.indexOf("**seeds**")
        await(hasText("**seeds**", substring = true) and hasSetTextAction())
        val selected = SemanticsMatcher.expectValue(SemanticsProperties.TextSelectionRange, TextRange(start, start + 9))
        editor.assertIsFocused().assert(selected)
        editor.performTextInput("bulbs")
        await(hasText("bulbs", substring = true))
        button("Undo")
        editor.assert(selected)
        editor.performTextInputSelection(TextRange(source.lastIndex), relativeToOriginalText = true)
        val restored = editor.layout()
        assertEquals(before.size.height, restored.size.height)
        assertEquals(top, restored.getLineTop(2))
        assertEquals(source, library.get(memo.id).body)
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

    @Test fun statusMenuSwitchesBetweenWaitingTextAPrerequisiteAndAnActiveList() = withProject { library, project ->
        val prerequisite = library.create("task", "Check soil moisture")
        fun status(value: String) = await(hasContentDescription("Status · $value")).performScrollTo().performClick()
        status("Active")
        await(hasText("Someday")).performClick()
        status("Someday")
        val reason = await(hasText("Waiting for…") and hasSetTextAction())
        reason.performTextInput("  Rain  ")
        reason.performImeAction()
        status("Waiting for Rain")
        assertEquals("Rain", library.get(project.id).waiting)
        await(hasText("Wait for task")).assertIsNotEnabled()
        button("Search tasks")
        await(hasSetTextAction() and hasText("Search by title or text")).performTextInput("moisture")
        await(hasText("Check soil moisture")).performClick()
        assertNull(library.get(project.id).blocker)
        button("Wait for task")
        status("Waiting for task")
        val blocked = library.get(project.id)
        assertEquals(prerequisite.id, blocked.blocker)
        assertNull(blocked.waiting)
        await(hasText("Active") and hasClickAction()).performClick()
        await(hasContentDescription("Status · Active"))
        assertNull(library.get(project.id).blocker)
    }

    @Test fun inlineMoveFlushesNotesAndClosesTheOldDrawer() = withProject("Plant garlic") { library, project ->
        val destination = library.create("project", "Winter garden")
        val other = library.create("project", "Winter archive")
        library.update(other.id, "archived" to true)
        val task = library.list(project = project.id).single()
        button("Plant garlic")
        button("Add task notes…")
        await(hasSetTextAction() and hasText("Plant garlic", substring = true)).performTextInput("Plant in autumn.")
        await(hasContentDescription("Project · Move…")).performScrollTo().performClick()
        button("Search projects")
        await(hasText("Winter garden"))
        ui.onNodeWithText("Winter archive").assertDoesNotExist()
        ui.onNodeWithText("Winter garden").performClick()
        assertEquals(project.id, library.get(task.id).project)
        button("Move")
        ui.waitUntil(8000) { runBlocking { library.get(task.id).project == destination.id } }
        await(hasText("Add a task"))
        ui.onNodeWithContentDescription("Close task editor").assertDoesNotExist()
        assertEquals("Plant garlic\nPlant in autumn.", library.get(task.id).body)
        assertEquals(project.body, library.get(project.id).body)
    }

    @Test fun aConflictingProjectCanKeepEditingThenDiscardAndResumeSaving() = withProject { library, project ->
        button("Add project notes…")
        val editor = await(hasSetTextAction() and hasText(project.body, substring = true))
        library.edit(project.id, "Peer version", project.version)
        editor.performTextInput("Local draft")
        await(hasText("Recover")).performClick()
        await(hasText("Keep editing")).performClick()
        editor.assertTextContains("Local draft", substring = true)
        assertEquals("Peer version", library.get(project.id).body)
        await(hasText("Retry")).performClick()
        await(hasText("Recover")).performClick()
        await(hasText("Discard edits")).performClick()
        val reloaded = await(hasSetTextAction() and hasText("Peer version"))
        reloaded.performTextReplacement("After reload")
        ui.waitUntil(8000) { runBlocking { library.get(project.id).body == "After reload" } }
        assertTrue(library.list(view = "inbox").isEmpty())
    }

    @Test fun aConflictingInlineTaskCopiesOnlyItsOwnDraftAndReloadsInPlace() = withProject("Order seeds") { library, project ->
        val task = library.list(project = project.id).single()
        val quick = await(hasSetTextAction() and hasImeAction(ImeAction.Next))
        quick.performTextInput("Keep typing")
        button("Order seeds")
        button("Add task notes…")
        val editor = await(hasSetTextAction() and hasText("Order seeds", substring = true))
        library.edit(task.id, "Peer title\nPeer notes", task.version)
        editor.performTextInput("Compare varieties.")
        await(hasText("Unsaved task"))
        // The project may still be edited while its task is in conflict.
        val parent = await(hasSetTextAction() and hasText(project.body, substring = true))
        parent.performTextReplacement("Project draft")
        await(hasText("Recover")).performClick()
        await(hasText("Save copy")).performClick()
        await(hasSetTextAction() and hasText("Peer title", substring = true))
        quick.assertTextContains("Keep typing")
        assertEquals("Order seeds\nCompare varieties.", library.list(view = "inbox").single().body)
        assertEquals("Peer title\nPeer notes", library.get(task.id).body)
        ui.waitUntil(8000) { runBlocking { library.get(project.id).body == "Project draft" } }
    }

    @Test fun movingATaskDuringSyncKeepsTheConflictingEditorUntilRecovery() = withProject("Plant peas") { library, project ->
        val task = library.list(project = project.id).single()
        val next = library.create("project", "West bed")
        button(task.title)
        button("Add task notes…")
        val editor = await(hasSetTextAction() and hasText(task.title, substring = true))
        library.edit(task.id, "Moved task\nPeer notes", task.version)
        editor.performTextInput("Local notes")
        await(hasText("Unsaved task"))
        library.update(task.id, "project" to next.id)
        ui.runOnIdle { syncs.value++ }
        ui.waitUntil(8000) { ui.onAllNodes(hasText("0 of 1")).fetchSemanticsNodes().isEmpty() }
        editor.assertTextContains("Local notes", substring = true)
        await(hasText("Recover")).performClick()
        await(hasText("Save copy")).performClick()
        await(hasText("Add a task"))
        ui.onNodeWithContentDescription("Close task editor").assertDoesNotExist()
        assertEquals("Plant peas\nLocal notes", library.list(view = "inbox").single().body)
        assertEquals("Moved task\nPeer notes", library.get(task.id).body)
        assertEquals(next.id, library.get(task.id).project)
    }

    @Test fun aConflictingRenameKeepsTheTypedTitleAndCopiesTheNotes() = withProject("Buy seeds\nBring a list.") { library, project ->
        val task = library.list(project = project.id).single()
        await(hasContentDescription("Task actions")).performScrollTo().performClick()
        await(hasText("Rename")).performClick()
        val title = await(hasSetTextAction() and hasImeAction(ImeAction.Done))
        library.edit(task.id, "Peer title\nUpdated list.", task.version)
        title.performTextReplacement("Buy bulbs")
        title.performImeAction()
        await(hasText("Unsaved task"))
        title.assertTextContains("Buy bulbs")
        await(hasText("Recover")).performClick()
        await(hasText("Save copy")).performClick()
        await(hasText("Peer title") and hasClickAction())
        assertEquals("Buy bulbs\nUpdated list.", library.list(view = "inbox").single().body)
        assertEquals("Peer title\nUpdated list.", library.get(task.id).body)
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
