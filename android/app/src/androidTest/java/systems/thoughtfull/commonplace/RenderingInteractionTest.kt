package systems.thoughtfull.commonplace

import androidx.compose.material3.lightColorScheme
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.toPixelMap
import androidx.compose.ui.text.*
import androidx.compose.ui.text.input.TransformedText
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.sp
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.test.ext.junit.runners.AndroidJUnit4
import systems.thoughtfull.commonplace.core.WritingSession
import systems.thoughtfull.commonplace.core.WritingView
import systems.thoughtfull.commonplace.core.WritingKey
import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

// GTK tests use an allocated widget. Use actual Android shaping, decoded
// renderer output and the same coordinate calculations the text field paints.
@RunWith(AndroidJUnit4::class)
class RenderingInteractionTest {
    @get:Rule val ui = createComposeRule()
    private val colors = lightColorScheme()
    private val style = TextStyle(fontSize = 16.sp, lineHeight = 22.sp, color = colors.onSurface)
    private lateinit var measurer: TextMeasurer
    private val blank by lazy { measurer.measure(AnnotatedString("\u00a0"), style) }
    private val lineHeight get() = blank.size.height
    private val em get() = with(blank.layoutInput.density) { style.fontSize.toPx() }
    private val density get() = blank.layoutInput.density.density

    private fun measured(block: () -> Unit) {
        ui.setContent { measurer = rememberTextMeasurer() }
        ui.runOnIdle(block)
    }

    private fun WritingView.insets() = previewInsets(em) {
        measurer.measure(AnnotatedString(it), style, softWrap = false).size.width
    }

    private fun WritingView.previews(text: String, images: Map<String, LiveAsset>, width: Int) =
        measurePreviews(drawings, images, width, em, density, lineHeight, measurer, style, colors,
            text, insets(), blank.firstBaseline)

    private fun WritingView.project(text: String, pictures: List<LivePreview>) =
        render(text, colors, previews = pictures, blankWidth = blank.getHorizontalPosition(1, true).coerceAtLeast(1f), lineHeight = lineHeight) { 0f }

    @Test fun revealingAnInlineImageKeepsItsBaselineAndTheFollowingWords() = measured {
        val id = "01k97krzh1fcx9rk9fhsgt1de7"
        val text = "before ![photo](commonplace:note/$id) after\nend"
        WritingSession(text).use { session ->
            val drawing = session.show(-1, -1, false).drawings.single()
            val image = ImageBitmap(620, 190)
            val assets = mapOf(drawing.key to LiveAsset(image))
            assertTrue(session.mediaReady(drawing.key, 620u, 190u, null))
            val tail = text.indexOf("after")
            var before = 0f
            for (editing in listOf(false, true, false, true)) {
                val view = session.show(drawing.start + 1, drawing.start + 1, editing)
                val pictures = view.previews(text, assets, 2600)
                val preview = pictures.single()
                val display = view.project(text, pictures)
                val layout = measurer.measure(display.text, style, constraints = Constraints(maxWidth = 2600))
                val box = preview.bounds(layout, display)
                val next = layout.getBoundingBox(display.offsetMapping.originalToTransformed(tail))
                assertEquals(2, layout.lineCount)
                assertTrue(box.left > 0)
                assertTrue(box.top >= 0)
                assertTrue("editing=$editing, box=$box, next=$next", box.right <= next.left + 2)
                assertEquals(620f * density, box.width, 1f)
                if (editing) {
                    val label = layout.getBoundingBox(display.offsetMapping.originalToTransformed(drawing.start))
                    assertEquals(box.left, label.left, 1f)
                    // getBoundingBox uses the tallest run on Android. Compare
                    // the text's baseline to the image bottom, like GTK.
                    assertEquals(layout.getLineBaseline(0) - blank.firstBaseline, box.bottom + 3 * density, 1f)
                    assertEquals(before, next.left, 2f)
                } else {
                    before = next.left
                    assertEquals(layout.getLineBaseline(0), box.bottom, 1f)
                }
            }
        }
    }

    @Test fun wideQuotedImagesPreserveTheirIndentHitTargetAndRawSource() = measured {
        val id = "01k97krzh1fcx9rk9fhsgt1de7"
        val text = "> ![[$id]]\n\nend"
        WritingSession(text).use { session ->
            val request = session.show(-1, -1, false).drawings.single()
            val picture = ImageBitmap(800, 400)
            val assets = mapOf(request.key to LiveAsset(picture))
            val marker = text.indexOf('!')
            session.mediaReady(request.key, 800u, 400u, null)
            val view = session.show(0, 0, false)
            val previews = view.previews(text, assets, 320)
            val shown = view.project(text, previews)
            val layout = measurer.measure(shown.text, style, constraints = Constraints(maxWidth = 320))
            val preview = previews.single()
            val box = preview.bounds(layout, shown)
            assertTrue(preview.inset > 0)
            assertEquals(preview.inset.toFloat(), box.left, 1f)
            assertEquals(320f, box.right, 1f)
            assertEquals(box.width / 2, box.height, 1f)
            val point = layout.getOffsetForPosition(box.topLeft + androidx.compose.ui.geometry.Offset(2f, 2f))
            assertEquals(marker, shown.offsetMapping.transformedToOriginal(point))
            assertTrue(session.show(marker, marker, true).drawings.single().revealed)
            assertNull(session.command(WritingKey.UNDO, false, -1, "", ""))
        }
    }

    @Test fun inlineMathUsesItsNaturalSizeAndRevealsOnlyTheExactExpression() = measured {
        val text = "before \$x^2$ after\nend"
        WritingSession(text).use { session ->
            val pending = session.show(0, 0, false).drawings.single()
            val assets = mapOf(pending.key to LiveAsset(ImageBitmap(120, 60)))
            session.mediaReady(pending.key, 120u, 60u, null)
            val view = session.show(0, 0, false)
            val pictures = view.previews(text, assets, 720)
            assertEquals(120f * em * .75f / 40, pictures.single().size.width.toFloat(), 1f)
            val compact = view.project(text, pictures)
            assertEquals("before \u00a0 after\nend", compact.text.text)
            val at = text.indexOf('x')
            val reveal = session.show(at, at, true)
            assertTrue(reveal.previews(text, assets, 720).isEmpty())
            assertEquals(text, reveal.project(text, emptyList()).text.text)
            assertEquals(compact.text, session.show(0, 0, false).project(text, pictures).text)
            assertNull(session.command(WritingKey.UNDO, false, -1, "", ""))
        }
    }

    @Test fun arrowsEnterDiagramsAndMathOnTheNearestSourceLine() = measured {
        for (fence in listOf("~~~mermaid\ngraph LR\nx-->y\n~~~", "\$\$\nx+\ny\n\$\$")) {
            val text = "above\n$fence\nbelow"
            WritingSession(text).use { session ->
                val picture = session.show(-1, -1, false).drawings.single()
                session.mediaReady(picture.key, 420u, 370u, null)
                val view = session.show(0, 0, false)
                val drawings = view.previews(text, mapOf(picture.key to LiveAsset(ImageBitmap(420, 370))), 480)
                val shown = view.project(text, drawings)
                val layout = measurer.measure(shown.text, style, constraints = Constraints(maxWidth = 480))
                fun move(head: Int, down: Boolean) = shown.verticalTarget(layout, head, null, down, 1, emptyList(), drawings).first
                assertEquals(picture.cursor, move(0, true))
                assertEquals(picture.lastLine, move(text.indexOf("below"), false))
            }
        }
    }

    @Test fun quotedDrawingsFitAndRendererFailuresLeaveTheirEditableSource() = measured {
        val text = "> ~~~mermaid\n> graph LR\n> a-->b\n> ~~~\n\nend"
        WritingSession(text).use { session ->
            val source = session.show(-1, -1, false).drawings.single()
            val assets = mapOf(source.key to LiveAsset(ImageBitmap(1200, 400)))
            session.mediaReady(source.key, 1200u, 400u, null)
            val view = session.show(0, 0, false)
            val previews = view.previews(text, assets, 336)
            val preview = previews.single()
            assertTrue(preview.inset > 0)
            assertEquals(336, preview.inset + preview.size.width)
            assertEquals(preview.size.width / 3f, preview.size.height.toFloat(), 1f)
            val shown = view.project(text, previews)
            val layout = measurer.measure(shown.text, style, constraints = Constraints(maxWidth = 336))
            val box = preview.bounds(layout, shown)
            assertTrue(box.left > 0)
            assertTrue(box.right <= 336)
            assertTrue(box.bottom <= layout.getLineTop(layout.lineCount - 1))
            val reason = "Cannot draw this source. ".repeat(10)
            session.mediaReady(source.key, 0u, 0u, reason)
            val failed = session.show(0, 0, false)
            val error = failed.previews(text, mapOf(source.key to LiveAsset(error = reason)), 336).single()
            assertTrue(error.showSource)
            assertTrue(error.caption!!.lineCount > 1)
            val display = failed.project(text, listOf(error))
            assertFalse(display.text.text.contains(reason))
            assertTrue(display.text.text.contains("graph LR"))
            assertNull(session.command(WritingKey.UNDO, false, -1, "", ""))
        }
    }

    @Test fun narrowRichGridKeepsHeadersWrappedLabelsAndMathAtTheirSource() = measured {
        val text = "| Item | Value |\n|---|---:|\n| **compost** | \$x^2$ |\n\nend"
        WritingSession(text).use { session ->
            val table = session.show(-1, -1, false).tables.single()
            val key = table.cells.last().blocks.single().asset!!
            val asset = renderAsset(key)
            assertNotNull(asset.image)
            val grid = LiveTable(table, 306, 6, lineHeight, style, measurer, mapOf(table.cells.last().blocks.single() to asset), em, density, colors, 0)
            assertTrue(grid.grid.width <= 306)
            val cells = grid.grid.cells
            assertTrue(cells.first().source.header)
            assertFalse(cells.last().source.header)
            val label = cells[2].parts.single().text!!.layoutInput.text
            assertEquals("compost", label.text)
            assertTrue(label.spanStyles.any { it.item.fontWeight == androidx.compose.ui.text.font.FontWeight.Bold })
            val formula = cells.last().parts.single()
            assertSame(asset, formula.image)
            assertTrue(formula.origin.x + formula.width <= cells.last().bounds.width)
            val cell = grid.hit(cells.last().bounds.center, 0f)!!
            val chosen = session.selectCell(table.start, cell.path)!!
            assertEquals("\$x^2$", text.substring(chosen.anchor, chosen.head))
        }
    }

    @Test fun longImageSourceWrapsInsideAPhoneAndRemainsEditableAtEachOffset() = measured {
        val text = "![description](commonplace:note/01k97krzh1fcx9rk9fhsgt1de7) then words"
        WritingSession(text).use { session ->
            val request = session.show(0, 0, false).drawings.single()
            session.mediaReady(request.key, 1100u, 220u, null)
            val view = session.show(5, 5, true)
            val previews = view.previews(text, mapOf(request.key to LiveAsset(ImageBitmap(1100, 220))), 380)
            val label = view.project(text, previews)
            val layout = measurer.measure(label.text, style, constraints = Constraints(maxWidth = 380))
            val picture = previews.single().bounds(layout, label)
            assertTrue(picture.right <= 380)
            assertEquals(76f, picture.height, 1f)
            assertTrue(layout.lineCount >= 3)
            for (index in request.start until request.end) {
                val at = label.offsetMapping.originalToTransformed(index)
                assertEquals(text[index], label.text[at])
                assertEquals(index, label.offsetMapping.transformedToOriginal(at))
                assertTrue("image $picture overlaps source at $at", layout.getBoundingBox(at).top >= picture.bottom)
            }
        }
    }

    @Test fun displayMathLeavesRoomForWordsOnBothSidesAndSitsBelowItsRevealedSource() = measured {
        val text = "before \$\$\nx+y\n\$\$ after\nend"
        WritingSession(text).use { session ->
            val source = session.show(0, 0, false).drawings.single()
            val assets = mapOf(source.key to LiveAsset(ImageBitmap(900, 300)))
            session.mediaReady(source.key, 900u, 300u, null)
            for (editing in listOf(false, true, false)) {
                val view = session.show(source.cursor, source.cursor, editing)
                val previews = view.previews(text, assets, 450)
                val display = view.project(text, previews)
                val layout = measurer.measure(display.text, style, constraints = Constraints(maxWidth = 450))
                val rect = previews.single().bounds(layout, display)
                val tail = display.offsetMapping.originalToTransformed(text.indexOf("after"))
                assertEquals(0f, rect.left)
                assertTrue("drawing $rect overlaps preceding text", rect.top >= layout.getLineBottom(0))
                assertTrue("display overlaps trailing words", rect.bottom <= layout.getBoundingBox(tail).top)
                if (editing) {
                    val last = display.offsetMapping.originalToTransformed(source.end - 1)
                    assertEquals('$', display.text[last])
                    assertTrue(rect.top > layout.getBoundingBox(last).bottom)
                } else assertFalse(display.text.text.contains("x+y"))
            }
        }
    }

    @Test fun aLateLoadAboveTheCursorPreservesTheCurrentLineWhenTheDrawingChanges() = measured {
        val text = "first\n\n~~~math\nx+1\n~~~\n\n" + "rows\n".repeat(20) + "caret"
        WritingSession(text).use { session ->
            val initial = session.show(-1, -1, false)
            fun measure(view: TransformedText) = measurer.measure(view.text, style, constraints = Constraints(maxWidth = 360))
            val before = initial.project(text, emptyList())
            val prior = measure(before)
            val item = initial.drawings.single()
            session.mediaReady(item.key, 480u, 920u, null)
            val frame = session.show(0, 0, true)
            val assets = mapOf(item.key to LiveAsset(ImageBitmap(480, 920)))
            val after = frame.project(text, frame.previews(text, assets, 360))
            val next = measure(after)
            val at = text.indexOf("caret")
            val delta = previewScrollDelta(prior, before, next, after, at)
            assertEquals(next.size.height - prior.size.height, delta)
            assertTrue(delta > 0)
            assertEquals(0, previewScrollDelta(prior, before, next, after, 0))
            assertEquals(-delta, previewScrollDelta(next, after, prior, before, at))
            val inside = session.show(item.cursor, item.cursor, true)
            val source = inside.project(text, inside.previews(text, assets, 360))
            assertTrue(source.text.text.contains("~~~math\nx+1\n~~~"))
            val shown = measure(source)
            assertEquals(0, previewScrollDelta(next, after, shown, source, 0))
            val growth = previewScrollDelta(next, after, shown, source, at)
            assertTrue(growth >= 3 * lineHeight)
            assertEquals(shown.size.height - next.size.height, growth)
        }
    }

    @Test fun editingAFormulaKeepsItsOldPixelsUntilTheReplacementIsReady() = measured {
        val text = "start \$x+1$ after"
        WritingSession(text).use { session ->
            val key = session.show(0, 0, false).drawings.single().key
            val first = renderAsset(key)
            val image = checkNotNull(first.image)
            session.mediaReady(key, image.width.toUInt(), image.height.toUInt(), null)
            val edit = session.input(7, 8, "z", false)
            val pending = session.show(0, 0, false)
            val next = pending.drawings.single().key
            assertNotEquals(key, next)
            val old = pending.previews(edit.source, mapOf(key to first), 480).single()
            assertSame(image, old.asset.image)
            assertFalse(session.mediaReady(key, 10u, 10u, null))
            val ready = renderAsset(next)
            val replacement = checkNotNull(ready.image)
            assertTrue(session.mediaReady(next, replacement.width.toUInt(), replacement.height.toUInt(), null))
            val last = session.show(0, 0, false)
            val picture = last.previews(edit.source, mapOf(key to first, next to ready), 480).single()
            assertSame(replacement, picture.asset.image)
            assertEquals(text, session.command(WritingKey.UNDO, false, -1, "", "")!!.source)
            assertFalse(session.mediaReady(next, 10u, 10u, null))
        }
    }

    @Test fun pendingTableEditsKeepThePreviousPixelsOnlyInTheirOwnCells() = measured {
        val text = "| one | two |\n|---|---|\n| \$x$ | \$y$ |\nend"
        WritingSession(text).use { session ->
            val history = TablePictures()
            val grid = session.show(0, 0, false).tables.single()
            val first = renderAsset("inline/x")
            val second = renderAsset("inline/y")
            history.resolve(listOf(grid), mapOf("inline/x" to first, "inline/y" to second))
            history.resolve(emptyList(), emptyMap())
            val update = grid.copy(cells = grid.cells.map { cell ->
                cell.copy(blocks = cell.blocks.map { if (it.asset == null) it else it.copy(asset = "inline/z", text = "z") })
            })
            val pending = history.resolve(listOf(update), emptyMap())
            val a = update.cells[2].blocks.single()
            val b = update.cells[3].blocks.single()
            assertSame(first, pending[a])
            assertSame(second, pending[b])
            assertNull(TablePictures().resolve(listOf(update), emptyMap())[a])
            val result = renderAsset("inline/z")
            val settled = history.resolve(listOf(update), mapOf("inline/z" to result))
            assertSame(result, settled[a])
            assertSame(result, settled[b])
            val failed = history.resolve(listOf(update), mapOf("inline/z" to LiveAsset(error = "invalid")))
            assertTrue(failed.isEmpty())
            assertTrue(history.resolve(listOf(update), emptyMap()).isEmpty())
        }
    }

    @Test fun realHeadersAndDiagramsPaintInDarkAndLightGrids() = measured {
        val text = "~~~table\n- - Name\n  - Visual\n- - **grow**\n  - ```mermaid\n    graph LR\n    a-->b\n    ```\n~~~\nend"
        WritingSession(text).use { session ->
            val table = session.show(0, 0, false).tables.single()
            val key = table.cells.last().blocks.single().asset!!
            val asset = renderAsset(key)
            assertNotNull(asset.image)
            for (theme in listOf(colors, androidx.compose.material3.darkColorScheme())) {
                val layout = LiveTable(table, 600, 8, lineHeight, style, measurer, mapOf(table.cells.last().blocks.single() to asset), em, density, theme, 12)
                val grid = layout.grid
                val image = androidx.compose.ui.graphics.ImageBitmap(612, grid.height + 2)
                val surface = androidx.compose.ui.graphics.Canvas(image)
                androidx.compose.ui.graphics.drawscope.CanvasDrawScope().draw(
                    blank.layoutInput.density, androidx.compose.ui.unit.LayoutDirection.Ltr, surface,
                    androidx.compose.ui.geometry.Size(612f, grid.height + 2f),
                ) {
                    drawRect(theme.surface)
                    layout.paint(this, theme, 0f)
                }
                val pixels = image.toPixelMap()
                val header = grid.cells.first().bounds
                val body = grid.cells[2].bounds
                val x = header.left.toInt() + layout.inset
                assertNotEquals(pixels[x + 4, 4], pixels[x + 4, body.top.toInt() + 4])
                assertNotEquals(pixels[x, 4], pixels[x + 4, 4])
                val last = grid.cells.last()
                val part = last.parts.single()
                val origin = last.bounds.topLeft + part.origin
                val inks = mutableSetOf<androidx.compose.ui.graphics.Color>()
                for (y in 0 until part.height) for (pixel in 0 until part.width) {
                    inks.add(pixels[layout.inset + origin.x.toInt() + pixel, origin.y.toInt() + y])
                }
                assertTrue("expected diagram pixels", inks.size > 2)
            }
        }
    }

    @Test fun offlineMathAndMermaidDecodeAndFitTheAvailableWidth() = measured {
        for (key in listOf("inline/x^2", "display/x^2", "diagram/graph LR\na-->b")) {
            val asset = renderAsset(key)
            assertNull(asset.error)
            val bitmap = checkNotNull(asset.image)
            val fit = asset.fit(124, drawingScale(key, em, density))
            assertTrue(fit.width in 1..124)
            assertEquals(bitmap.height.toFloat() * fit.width / bitmap.width, fit.height.toFloat(), 1f)
            assertEquals(drawingScale("inline/x", em, density), drawingScale("display/x", em, density))
        }
        assertNotNull(renderAsset("diagram/not a diagram").error)
    }
}
