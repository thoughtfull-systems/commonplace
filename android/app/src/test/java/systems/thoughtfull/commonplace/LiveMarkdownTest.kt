package systems.thoughtfull.commonplace

import androidx.compose.material3.lightColorScheme
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import systems.thoughtfull.commonplace.core.WritingKey
import systems.thoughtfull.commonplace.core.WritingSession
import org.junit.Assert.*
import systems.thoughtfull.commonplace.core.SpellingMark
import systems.thoughtfull.commonplace.core.spellingChoices
import systems.thoughtfull.commonplace.core.spellingMarks
import org.junit.Test
import org.json.JSONArray

class LiveMarkdownTest {
    @Test fun neutralCaretMotionKeepsTheSameLayoutAndRevealsOnlyTouchedMarkup() {
        val note = "🌱 start **strong** middle _italic_ end"
        WritingSession(note).use { session ->
            val projection = MarkdownProjection(session)
            fun at(offset: Int) = projection.show(TextRange(offset), true, note)
            val first = at(3)
            val moved = session.navigate(WritingKey.RIGHT, false)!!
            assertEquals(4, moved.head)
            assertSame(first, at(moved.head))
            val inside = at(note.indexOf("strong"))
            assertNotSame(first, inside)
            assertSame(inside, at(note.indexOf("strong") + 3))
            val plain = at(note.indexOf("middle") + 2)
            assertNotSame(inside, plain)
            assertSame(plain, projection.show(TextRange(5, 3), true, note))
            session.input(3, 5, "go", true)
            assertEquals(TextRange(5, 3), session.command(WritingKey.UNDO, false, -1, "", "")!!.field().selection)
        }
    }

    @Test fun incrementalRunsMatchAFreshLinuxProjectionAfterEveryEditAndUndo() {
        val note = "We plant seeds in spring.\n" + "Leaf **green** _growth_ and mature **roots**.\n".repeat(300)
        val colors = lightColorScheme()
        WritingSession(note).use { session ->
            val cache = MarkdownProjection(session)
            fun compare(edit: TextFieldValue) {
                val current = cache.show(edit.selection, true, edit.text)
                val refreshed = cache.layout(edit.text) { current.render(edit.text, colors) { 0f } }
                val clean = session.show(edit.selection.start, edit.selection.end, true)
                assertEquals(clean, current)
                val expected = clean.render(edit.text, colors) { 0f }
                assertEquals(expected.text, refreshed.text)
                for (at in edit.text.indices step 7) {
                    assertEquals(expected.offsetMapping.originalToTransformed(at),
                        refreshed.offsetMapping.originalToTransformed(at))
                }
                for (at in expected.text.indices step 7) {
                    assertEquals(expected.offsetMapping.transformedToOriginal(at),
                        refreshed.offsetMapping.transformedToOriginal(at))
                }
            }
            compare(TextFieldValue(note, TextRange(3)))
            compare(session.input(3, 3, "🪴", true).field())
            compare(session.input(3, 5, "now ", true).field())
            compare(session.input(3, 7, "", true).field())
            compare(session.input(0, 0, "~~~\n", false).field())
            compare(session.command(WritingKey.UNDO, false, -1, "", "")!!.field())
        }
    }

    @Test fun committedPunctuationAfterCompositionRunsOnlyTheFinalShortcut() {
        val list = "- plan"
        val before = TextFieldValue(list, TextRange(list.length), composition = TextRange(2, list.length))
        for (word in listOf("plan", "plant")) {
            WritingSession(list).use { session ->
                val next = "- $word\n"
                val result = session.accept(before, TextFieldValue(next, TextRange(next.length)))
                assertEquals("- $word\n- ", result.source)
                assertEquals(result.source.length, result.head)
                assertEquals("- $word", session.command(WritingKey.UNDO, false, -1, "", "")!!.source)
            }
        }
        WritingSession("[").use { session ->
            val first = TextFieldValue("[", TextRange(1), composition = TextRange(0, 1))
            assertEquals("[[", session.accept(first, TextFieldValue("[[", TextRange(2))).picker)
        }
        WritingSession("one").use { session ->
            val composing = TextFieldValue("one", TextRange(3), composition = TextRange(0, 3))
            val next = TextFieldValue("one[[", TextRange(5), composition = TextRange(3, 5))
            assertNull(session.accept(composing, next).picker)
            assertEquals("one", session.command(WritingKey.UNDO, false, -1, "", "")!!.source)
            assertEquals("one[[", session.command(WritingKey.REDO, false, -1, "", "")!!.source)
        }
    }

    @Test fun paragraphReuseRebasesFollowingRowsAndRemeasuresOnlyTheNewRun() {
        val source = (1..210).joinToString("\n") { "Row $it: " + "sample ".repeat(10) }
        val cache = ParagraphLayout()
        var measured = 0
        fun measure(text: String) = cache.measure(AnnotatedString(text)) {
            measured++
            it.text.count { c -> c == '\n' } * 30 + 30
        }
        val first = measure(source)
        assertTrue(first.blocks.size > 10)
        assertEquals(first.blocks.size, measured)
        val at = first.blocks[3].start + 10
        measured = 0
        val second = measure(source.replaceRange(at, at + 3, "new"))
        assertEquals(1, measured)
        assertEquals(first.blocks, second.blocks)
        val window = second.visible(2500, 3100)
        assertTrue(window.top > 0 && window.bottom > 0)
        assertEquals(6300, window.top + window.bottom + (source.substring(window.start, window.end).count { it == '\n' } + 1) * 30)
        val view = window.crop(androidx.compose.ui.text.input.TransformedText(AnnotatedString(source),
            androidx.compose.ui.text.input.OffsetMapping.Identity))
        val map = view.offsetMapping
        for (i in window.start..window.end) assertEquals(i, map.transformedToOriginal(map.originalToTransformed(i)))
        assertEquals(0, map.originalToTransformed(0))
        assertEquals(view.text.length, map.originalToTransformed(source.length))
        assertEquals(source.substring(window.start, window.end), view.text.text)
    }

    @Test fun quoteBarsAndCodeShadingIncludeBlankLinesAndDistinguishInlineCode() {
        val source = "> one\n>\n> > two\n\n~~~\nfirst\n\nlast\n~~~\n\ninline " + "\u0060example\u0060"
        WritingSession(source).use { session ->
            val rows = session.show(0, 0, false).indents
            assertEquals(listOf(1, 1, 2), rows.filter { it.depth > 0 }.map { it.depth })
            assertEquals(listOf("~~~", "first", "", "last", "~~~"),
                rows.filter { it.shaded }.map { source.substring(it.start, it.end).trimEnd('\n') })
        }
    }

    @Test fun selectingAnEmbedTintsItsPictureButSelectingSourceCharactersDoesNot() {
        assertTrue(TextRange(4, 22).coversPreview(4, 22))
        assertTrue(TextRange(23, 3).coversPreview(4, 22))
        assertFalse(TextRange(7, 11).coversPreview(4, 22))
        assertFalse(TextRange(4).coversPreview(4, 22))
    }

    @Test fun plainTaskTitlesMatchProjectHeadingsWithoutEditingTheBody() {
        fun size(source: String, work: Boolean): Float {
            WritingSession(source).use { editor ->
                val view = editor.show(source.length, source.length, true)
                val shown = view.render(source, lightColorScheme(), workTitle = work) { 0f }.text
                assertEquals("Same title\nNotes", shown.text)
                val title = shown.spanStyles.lastOrNull { it.start == 0 && it.end == "Same title".length }
                assertFalse(shown.spanStyles.any { it.end > "Same title".length && it.item.fontSize.value > 1f })
                assertNull(editor.command(WritingKey.UNDO, false, -1, "", ""))
                return title?.item?.fontSize?.value ?: 1f
            }
        }
        val plain = "Same title\nNotes"
        val task = size(plain, true)
        assertEquals(size("# $plain", false), task, 0.01f)
        assertTrue(task > size(plain, false))
    }

    @Test fun androidDragHandlesMatchLinuxWordAndLineSelectionAcrossAnEmoji() {
        val source = "our 🌱\none two three\nlast"
        WritingSession(source).use { session ->
            assertEquals(TextRange(11, 14), session.selectRun(11, 11, false).field(source).selection)
            assertEquals(TextRange(14, 7), session.selectRun(11, 7, false).field(source).selection)
            assertEquals(TextRange(7, 21), session.selectRun(11, 11, true).field(source).selection)
            assertEquals(TextRange(21, 0), session.selectRun(11, 0, true).field(source).selection)
        }
        val markup = "🌱 try **green** now"
        WritingSession(markup).use { session ->
            val end = TextRange(markup.length)
            session.show(end.end, end.end, true)
            val from = markup.indexOf("green")
            assertEquals(TextRange(from - 2, end.end), session.adjustHandles(end, TextRange(from, end.end)))
            session.show(end.end, end.end, true)
            assertEquals(TextRange(end.end, from - 2), session.adjustHandles(end, TextRange(end.end, from)))
        }
    }

    @Test fun sharedZibaldoneEditsPreserveTextSelectionProjectionAndHistory() {
        val data = javaClass.getResourceAsStream("/editor.json")!!.bufferedReader().use { it.readText() }
        val fixtures = JSONArray(data)
        repeat(fixtures.length()) { index ->
            val example = fixtures.getJSONObject(index)
            fun field(name: String): TextFieldValue {
                val marked = example.getString(name)
                val start = marked.indexOf('|')
                val end = marked.lastIndexOf('|').let { if (it == start) start else it - 1 }
                val selection = if (example.optBoolean("reverse")) TextRange(end, start) else TextRange(start, end)
                return TextFieldValue(marked.replace("|", ""), selection)
            }
            val before = field("before")
            val after = field("after")
            WritingSession(before.text).use { draft ->
                val view = draft.show(before.selection.start, before.selection.end, true)
                if (example.has("visible")) {
                    val shown = view.render(before.text, lightColorScheme()) { 0f }
                    assertEquals(example.toString(), example.getString("visible"), shown.text.text)
                }
                fun command(key: WritingKey) = draft.command(key, false, -1, "", "")!!.field()
                val key = example.getString("key")
                val edit = if (key == "TYPE") draft.input(before.selection.min, before.selection.max,
                    example.getString("text"), true).field() else command(WritingKey.valueOf(key))
                assertEquals(example.toString(), after, edit)
                assertEquals(example.toString(), before, command(WritingKey.UNDO))
                assertEquals(example.toString(), after, command(WritingKey.REDO))
            }
        }
    }

    @Test fun draggingToAnEmphasisBoundaryIncludesOnlyTheHiddenDelimiters() {
        val source = "🌱 some **task** end"
        val word = source.indexOf("task")
        WritingSession(source).use { editor ->
            editor.show(0, 0, true)
            val end = editor.dragSelection(0, word + 4)!!
            assertEquals(TextRange(0, word + 6), end.field().selection)
            editor.show(source.length, source.length, true)
            val start = editor.dragSelection(source.length, word)!!
            assertEquals(TextRange(source.length, word - 2), start.field().selection)
            editor.show(word, word, true)
            assertNull(editor.dragSelection(0, word + 4))
        }
    }

    // Zibaldone core editor examples. Exercise the actual session, including
    // conversion between UTF-16 offsets in Compose and byte positions in Rust.
    @Test fun movingAcrossHiddenSyntaxRevealsItOneCharacterAtATime() {
        fun move(marked: String, key: WritingKey): String {
            val at = marked.indexOf('|')
            val body = marked.replace("|", "")
            WritingSession(body).use { session ->
                session.show(at, at, true)
                val moved = session.command(key, false, -1, "", "")!!
                return body.take(moved.head) + "|" + body.drop(moved.head)
            }
        }
        assertEquals("a **bold|** c", move("a **bold** |c", WritingKey.LEFT))
        assertEquals("a ***|both*** c", move("a| ***both*** c", WritingKey.RIGHT))
        assertEquals("a *|*bold** c", move("a **|bold** c", WritingKey.LEFT))
        val link = "[the site](http://example.com/page)"
        val prior = move("📌 $link now|", WritingKey.WORD_LEFT)
        assertEquals("📌 $link |now", prior)
        assertEquals("📌 [the site|](http://example.com/page) now", move(prior, WritingKey.WORD_LEFT))
    }

    @Test fun wordDeletionAndDirectedSelectionMatchTheLinuxEditor() {
        WritingSession("one two, three").use { session ->
            session.show(9, 9, true)
            fun run(key: WritingKey, shift: Boolean = false) = session.command(key, shift, -1, "", "")!!.field()
            assertEquals("one three", run(WritingKey.DELETE_WORD_LEFT).text)
            assertEquals("one ", run(WritingKey.DELETE_WORD_RIGHT).text)
            assertEquals("one three", run(WritingKey.UNDO).text)
            assertEquals(TextRange(9), run(WritingKey.UNDO).selection)
            assertEquals(TextRange(9, 0), run(WritingKey.START, true).selection)
            assertEquals(TextRange(9, 14), run(WritingKey.END, true).selection)
        }
    }

    @Test fun verticalMotionKeepsTheColumnThroughShortLines() {
        WritingSession("📌 hello\nx\n12345678").use { session ->
            session.show(7, 7, true)
            val short = session.verticalMove(10, 65.0, true)
            session.show(short.anchor, short.head, true)
            assertEquals(65.0, session.verticalGoal())
            assertEquals(TextRange(7, 16), session.verticalMove(16, 65.0, true).let { TextRange(it.anchor, it.head) })
            session.verticalMove(10, 65.0, false)
            assertEquals(9, session.command(WritingKey.LEFT, false, -1, "", "")!!.head)
            assertNull(session.verticalGoal())
        }
    }

    @Test fun richClipboardFollowsUtf16EditsAndRejectsANewSession() {
        val source = "🌿 **sample**"
        WritingSession(source).use { draft ->
            val selection = draft.copyRange(6, 9)!!
            assertEquals("amp", selection.plain)
            assertEquals("**amp**", selection.markdown)
            draft.pasteAnchor(5, 11)!!.use { anchor ->
                WritingSession(source).use { newer ->
                    assertNull(newer.pasteClip(anchor, "stale"))
                }
                draft.input(0, 0, "Earlier ", false)
                assertTrue(draft.acceptsClip(anchor))
                assertEquals("Earlier 🌿 **example**", draft.pasteClip(anchor, "example")!!.source)
                assertNull(draft.pasteClip(anchor, "stale"))
                assertEquals("Earlier $source", draft.command(WritingKey.UNDO, false, -1, "", "")!!.source)
            }
        }
    }

    @Test fun imagePasteFollowsNearbyTypingAndUndoRestoresSelection() {
        val text = "One selection."
        val embed = "![[01k97krzh1fcx9rk9fhsgt1de7]]"
        WritingSession(text).use { draft ->
            draft.pasteAnchor(4, 13)!!.use { anchor ->
                draft.input(0, 0, "🌿 ", false)
                val pasted = draft.pasteClip(anchor, embed)!!
                assertEquals("🌿 One $embed.", pasted.source)
                val undo = draft.command(WritingKey.UNDO, false, -1, "", "")!!
                assertEquals("🌿 $text", undo.source)
                assertEquals(TextRange(7, 16), undo.field().selection)
            }
        }
    }

    @Test fun offlineSpellingMarksRespectMarkdownEmojiAndProjection() {
        val text = "🌿 **speling** `speling` https://speling.example"
        val marks = spellingMarks(text, emptyList())
        assertEquals(listOf(SpellingMark(5, 12, "speling")), marks)
        assertTrue("spelling" in spellingChoices("speling"))
        assertTrue(spellingMarks(text, listOf("speling")).isEmpty())
        val shifted = retainedWords(text, "𐐀 $text", marks)
        assertEquals(listOf(SpellingMark(8, 15, "speling")), shifted)
        assertTrue(retainedWords(text, text.replaceFirst("speling", "spelling"), marks).isEmpty())
        WritingSession(text).use { draft ->
            val view = draft.show(0, 0, true).render(text, lightColorScheme()) { 0f }
            val marked = view.underline(marks, lightColorScheme().error)
            val spelling = marked.text.spanStyles.single { it.item.color == lightColorScheme().error }
            assertEquals("speling", marked.text.text.substring(spelling.start, spelling.end))
            assertEquals(view.text.text, marked.text.text)
            assertSame(view.offsetMapping, marked.offsetMapping)
        }
    }


    @Test fun inlineAtomsHaveExactEditableEdgesAndNeverEnterTheImeOrHistory() {
        val id = "01k97krzh1fcx9rk9fhsgt1de7"
        val text = "🐦 before ![caption](commonplace:note/$id) and \$x^2$ after"
        WritingSession(text).use { session ->
            val requests = session.show(0, 0, false).drawings
            assertEquals(2, requests.size)
            for (request in requests) assertTrue(session.mediaReady(request.key, 80u, 40u, null))
            val shown = session.show(0, 0, true)
            val pictures = shown.drawings.map { LivePreview(it, LiveAsset(), IntSize(80, 40), 2, null) }
            val compact = shown.render(text, lightColorScheme(), previews = pictures, blankWidth = 5f, lineHeight = 24) { 0f }
            assertEquals("🐦 before \u00a0 and \u00a0 after", compact.text.text)
            for (item in requests) {
                val at = compact.offsetMapping.originalToTransformed(item.start)
                assertEquals(item.start, compact.offsetMapping.transformedToOriginal(at))
                assertEquals(item.end, compact.offsetMapping.transformedToOriginal(at + 1))
            }
            val embed = requests.first { it.key.startsWith("image/") }
            repeat(4) {
                val draft = session.show(embed.start + 2, embed.start + 2, true)
                val slots = draft.drawings.map { LivePreview(it, LiveAsset(), IntSize(80, 40), 2, null) }
                val source = draft.render(text, lightColorScheme(), previews = slots) { 0f }
                val offset = source.offsetMapping
                for (i in embed.start..embed.end) {
                    assertEquals(i, offset.transformedToOriginal(offset.originalToTransformed(i)))
                }
                assertTrue(source.text.text.contains("![caption](commonplace:note/$id)"))
                assertEquals(id, session.linkAt(embed.start))
            }
            assertNull(session.command(WritingKey.UNDO, false, -1, "", ""))
        }
    }

    @Test fun openingAnImageKeepsTheLiteralInTheSameParagraphAndOffsetsRoundTrip() {
        val id = "01k97krzh1fcx9rk9fhsgt1de7"
        val raw = "before ![🦉](commonplace:note/$id) after"
        WritingSession(raw).use { session ->
            val first = session.show(0, 0, false).drawings.single()
            session.mediaReady(first.key, 520u, 120u, null)
            val view = session.show(first.start + 3, first.start + 3, true)
            val image = LivePreview(view.drawings.single(), LiveAsset(), IntSize(520, 120), 6, null, labelWidth = 200)
            val shown = view.render(raw, lightColorScheme(), previews = listOf(image)) { 0f }
            assertTrue(image.editingImage)
            assertFalse(shown.text.text.contains('\n'))
            assertEquals(319, image.extra)
            for (i in raw.indices) {
                assertEquals(i, shown.offsetMapping.transformedToOriginal(shown.offsetMapping.originalToTransformed(i)))
            }
            assertNull(session.command(WritingKey.UNDO, false, -1, "", ""))
        }
    }

    @Test fun blocksEnterOnTheirNearestSourceLineAndStayBelowTheEditableFence() {
        val source = "intro\n> ~~~mermaid\n> flowchart LR\n> x-->y\n> ~~~\n\nend"
        WritingSession(source).use { session ->
            val pending = session.show(0, 0, false).drawings.single()
            session.mediaReady(pending.key, 400u, 300u, null)
            fun layout(at: Int) = session.show(at, at, true).let { state ->
                val slot = LivePreview(state.drawings.single(), LiveAsset(), IntSize(200, 150), 7, null)
                state.render(source, lightColorScheme(), previews = listOf(slot)) { 0f }
            }
            val collapsed = layout(0)
            val first = collapsed.offsetMapping.originalToTransformed(pending.start)
            assertEquals(source.indexOf("flowchart"), collapsed.offsetMapping.transformedToOriginal(first))
            assertEquals(source.lastIndexOf("~~~"), collapsed.offsetMapping.transformedToOriginal(first + 6))
            val editing = layout(pending.cursor)
            assertTrue(editing.text.text.contains("flowchart LR"))
            assertTrue(editing.text.text.contains("x-->y"))
            val offsets = editing.offsetMapping
            for (i in 0..source.length) {
                assertEquals(i, offsets.transformedToOriginal(offsets.originalToTransformed(i)))
            }
        }
    }

    @Test fun staleResultsNeverReplaceANewerFormulaOrAppearInAnotherNote() {
        val original = "start \$x+1$ after"
        WritingSession(original).use { session ->
            val key = session.show(0, 0, false).drawings.single().key
            assertTrue(session.mediaReady(key, 64u, 32u, null))
            session.input(7, 8, "z", false)
            val pending = session.show(0, 0, false).drawings.single()
            assertEquals(key, pending.preview)
            assertFalse(session.mediaReady(key, 80u, 60u, null))
            assertTrue(session.mediaReady(pending.key, 0u, 0u, "bad math"))
            val failed = session.show(0, 0, false)
            assertEquals("bad math", failed.drawings.single().error)
            assertTrue(failed.render(original.replace("x", "z"), lightColorScheme()) { 0f }.text.text.contains("\$z+1$"))
            WritingSession("plain").use { other ->
                assertFalse(other.mediaReady(pending.key, 20u, 40u, null))
                assertTrue(other.show(0, 0, true).drawings.isEmpty())
            }
        }
    }

    @Test fun tablesMapBothEntryLinesAndSelectMarkdownWithUtf16Offsets() {
        val text = "🌿 **before**\n\n| head | last |\n|---|---:|\n| 🐳 | **two \\| pipes** |\n\nafter"
        WritingSession(text).use { session ->
            val display = session.show(0, 0, true)
            val table = display.tables.single()
            val view = display.render(text, lightColorScheme(), mapOf(table.start to 5)) { 1f }
            val start = view.offsetMapping.originalToTransformed(table.start)
            assertEquals("🌿 before\n\n", view.text.text.substring(0, start))
            assertEquals(table.cursor, view.offsetMapping.transformedToOriginal(start))
            assertEquals(text.indexOf("| 🐳"), view.offsetMapping.transformedToOriginal(start + 4))
            assertEquals(table.end, view.offsetMapping.transformedToOriginal(start + 5))
            assertTrue(view.text.text.endsWith("\n\nafter"))
            val path = table.cells.single { it.blocks.singleOrNull()?.text == "two | pipes" }.path
            val selected = session.selectCell(table.start, path)!!.field()
            assertEquals("**two \\| pipes**", text.substring(selected.selection.start, selected.selection.end))
            val source = session.show(selected.selection.start, selected.selection.end, true)
            assertTrue(source.tables.isEmpty())
            assertTrue(source.render(text, lightColorScheme()) { 1f }.text.text.contains("|---|---:|"))
            val moved = session.command(WritingKey.OUTDENT, false, -1, "", "")!!.field()
            assertEquals("🐳", moved.text.substring(moved.selection.start, moved.selection.end))
            assertEquals(selected, session.command(WritingKey.UNDO, false, -1, "", "")!!.field())
        }
    }

    @Test fun shortColumnsStayCompactAndGiveTheRestToWrappingText() {
        assertEquals(listOf(33, 58), columnWidths(listOf(33, 58), 700))
        assertEquals(listOf(30, 120, 120), columnWidths(listOf(30, 220, 300), 270))
        assertEquals(191, columnWidths(List(8) { 100 }, 191).sum())
    }

    @Test fun identicalTablesKeepIndependentHeadersPathsAndSelectionsInANarrowPane() {
        val pipe = "| h | h | h | h | h | h | h | h |\n|---|---|---|---|---|---|---|---|\n| 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 |"
        val text = "$pipe\n\n$pipe\n\nend"
        WritingSession(text).use { session ->
            val tables = session.show(0, 0, false).tables
            assertEquals(2, tables.size)
            for ((i, table) in tables.withIndex()) {
                val measured = LiveTable(table, 192, 6, 24) { _, _, _ -> null }
                assertEquals(192, measured.grid.width)
                val end = measured.grid.cells.last().bounds
                val point = end.center + Offset(0f, 21f)
                val last = measured.hit(point, 21f)!!
                assertFalse(last.header)
                assertTrue(measured.hit(Offset(point.x, 22f), 21f)!!.header)
                assertEquals(listOf(1, 7), last.path)
                val selection = session.selectCell(table.start, last.path)!!
                assertEquals(text.indexOf("8", i * pipe.length), selection.anchor)
                assertEquals("8", text.substring(selection.anchor, selection.head))
            }
        }
    }

    @Test fun nestedCellsInAFencedGridUseTheInnerPath() {
        val text = "~~~table header-columns=1\n- - first\n  - | inner | value |\n    |---|---|\n~~~\nend"
        WritingSession(text).use { session ->
            val grid = session.show(0, 0, false).tables.single()
            // Constrain the live grid to a narrow phone pane. Text measurement is
            // platform-specific. Empty labels still reserve one full touch row.
            val measured = LiveTable(grid, 172, 6, 24) { _, _, _ -> null }
            assertEquals(2, measured.lines)
            assertEquals(listOf(0, 0), measured.hit(Offset(12f, 58f), 44f)?.path)
            assertEquals(listOf(0, 1), measured.hit(Offset(87f, 60f), 44f)?.path)
            assertNull(measured.hit(Offset(173f, 60f), 44f))
            assertNull(measured.hit(Offset(166f, 43f), 44f))
            val cell = measured.hit(Offset(157f, 62f), 44f)!!
            assertEquals("value", cell.blocks.single().text)
            assertEquals(listOf(0, 1, 0, 0, 1), cell.path)
            val selected = session.selectCell(grid.start, cell.path)!!
            assertEquals("value", text.substring(selected.anchor, selected.head))
        }
    }

    @Test fun displayAndSourceStayAlignedAcrossHiddenMarkersAndLiveTitles() {
        val id = "01k97krzh1fcx9rk9fhsgt1de7"
        val source = "🍃 **tea** [site](https://example.net)\n[[" + id + "]]\n- [x] ready\nend"
        WritingSession(source).use { session ->
            val title = "☕ A title longer than its identifier and **styled**"
            session.titles(mapOf(id to title), emptyList())
            val view = session.show(0, 0, true).render(source, lightColorScheme()) { it.length * 0.6f }
            val text = view.text.text
            assertTrue(text.startsWith("🍃 tea site\n☕ A title longer than its identifier and styled\n"))
            assertTrue(text.contains("☑"))
            val map = view.offsetMapping
            val to = (0..source.length).map(map::originalToTransformed)
            val from = (0..text.length).map(map::transformedToOriginal)
            assertEquals(to.sorted(), to)
            assertEquals(from.sorted(), from)
            assertEquals(source.length, from.last())
            assertEquals(text.length, to.last())
            assertEquals("https://example.net", session.linkAt(from[text.indexOf("site")]))
            assertEquals(id, session.linkAt(from[text.indexOf("longer")]))
            val task = view.text.getStringAnnotations("task", 0, text.length).single()
            val result = session.command(WritingKey.TOGGLE, false, task.item.toInt(), "", "")!!
            assertEquals(source.replace("[x]", "[ ]"), result.source)
            assertEquals(0, result.head)
            assertEquals(source, session.command(WritingKey.UNDO, false, 0, "", "")!!.source)
            assertTrue(session.show(6, 6, true).render(source, lightColorScheme()) { it.length * 0.6f }.text.text.contains("**tea**"))
        }
    }

    @Test fun typingSelectionAndUndoUseTheSameRustSession() {
        WritingSession("one 🌱").use { session ->
            val before = TextFieldValue("one 🌱", TextRange(4, 6))
            session.show(4, 6, true)
            val marked = session.accept(before, TextFieldValue("one *", TextRange(5))).field()
            assertEquals("one *🌱*", marked.text)
            assertEquals(TextRange(5, 7), marked.selection)
            val undone = session.command(WritingKey.UNDO, false, 0, "", "")!!.field()
            assertEquals(before, undone)
            val composition = TextFieldValue("one 京", TextRange(5), TextRange(4, 5))
            assertEquals(composition.text, session.accept(before, composition).source)
        }
    }

    @Test fun typingTwoBracketsPicksATargetAndInsertsOneUndoableLink() {
        val id = "01k97krzh1fcx9rk9fhsgt1de7"
        WritingSession("See ").use { session ->
            val before = TextFieldValue("See ", TextRange(4))
            val first = session.accept(before, TextFieldValue("See [", TextRange(5))).field()
            val second = session.accept(first, TextFieldValue("See [[", TextRange(6)))
            assertEquals("[[", second.picker)
            val saved = session.command(WritingKey.LINK, false, 4, id, "[[")!!
            assertEquals("See [[" + id + "]]", saved.source)
            assertEquals(listOf(id), session.targets())
            assertEquals(second.source, session.command(WritingKey.UNDO, false, 0, "", "")!!.source)
        }
    }

    @Test fun softEnterSplitsAnOrderedListAndPreservesComposition() {
        WritingSession("9. one\n10. two").use { session ->
            val draft = TextFieldValue("9. one\n10. two", TextRange(6))
            val next = TextFieldValue("9. one\n\n10. two", TextRange(7))
            val split = session.accept(draft, next)
            assertEquals("9. one\n10. \n11. two", split.source)
            assertEquals(11, split.head)
            assertEquals(draft, session.command(WritingKey.UNDO, false, -1, "", "")!!.field())
        }
    }

    @Test fun returningThroughALinkRestoresTheSelectionAndOnlyResumesLocalChanges() {
        val saved = "A short note"
        val saver = MemoDraft.saver { saved }
        fun restore(body: String): MemoDraft {
            val draft = MemoDraft().apply {
                version = "v1"
                value = TextFieldValue(body, TextRange(7, 2))
            }
            val data = with(saver) {
                with(androidx.compose.runtime.saveable.SaverScope { true }) { save(draft)!! }
            }
            return saver.restore(data)!!
        }
        val clean = restore(saved)
        assertNull(clean.version)
        clean.load("Updated elsewhere")
        assertEquals(TextRange(7, 2), clean.value.selection)
        assertEquals("Updated elsewhere", clean.value.text)
        val local = restore("Working draft")
        assertEquals("v1", local.version)
        assertEquals("Working draft", local.value.text)
        assertEquals(TextRange(7, 2), local.value.selection)
    }

    @Test fun wrapsNestedItemsBeneathTheirTextAndLeavesSpaceForTwoDigitNumbers() {
        val source = "9. Nine\n   - child\n10. Ten\n\n> Quote\nend"
        WritingSession(source).use { session ->
            val view = session.show(0, 0, false).render(source, lightColorScheme()) { it.length * 0.6f }
            val paragraphs = view.text.paragraphStyles
            fun indent(word: String) = paragraphs.single {
                view.text.text.indexOf(word) in it.start until it.end
            }.item.textIndent!!
            assertTrue(indent("Nine").firstLine.value > indent("Ten").firstLine.value)
            assertEquals(indent("Nine").restLine, indent("Ten").restLine)
            assertTrue(indent("child").restLine.value > indent("Nine").restLine.value)
            assertTrue(indent("Quote").firstLine.value > 0)
        }
    }

    @Test fun wrappedTasksUseTheWidthOfTheDrawnBoxAndSpace() {
        val source = "- [x] **Done** with text that wraps"
        WritingSession(source).use { session ->
            val view = session.show(0, 0, false).render(source, lightColorScheme()) { marker ->
                assertEquals("☑ ", marker.text)
                1.75f
            }
            val indent = view.text.paragraphStyles.single().item.textIndent!!
            assertEquals(1.75f, indent.restLine.value - indent.firstLine.value, 0.001f)
        }
    }
}
