package dev.aurestia.home.blocks

import dev.aurestia.bridge.*
import org.junit.Assert.*
import org.junit.Test

class SizingTest {
    @Test
    fun actionStripLeavesMixedAndExplicitlySizedRowsAlone() {
        val action = Node(Block.Button("search", null, ButtonLook.Plain), Common(grow = 1f))
        val strip = Block.Row(0f, Align.Stretch, Justify.Start, List(5) { action })
        assertTrue(strip.equalButtons())
        for (other in listOf(
            action.copy(common = Common(w = 7f, grow = 1f)),
            action.copy(common = Common(grow = 2f)),
            action.copy(block = Block.Space),
        )) {
            assertFalse(strip.copy(children = listOf(action, other)).equalButtons())
        }
    }

    @Test
    fun stackHonoursExplicitArtworkSizesButStillFillsBackgrounds() {
        assertTrue(Block.Cover(null, 14f).hasIntrinsicSize())
        assertTrue(Block.Emblem(4f).hasIntrinsicSize())
        assertFalse(Block.Cover(null, 0f).hasIntrinsicSize())
        assertFalse(Block.Stack(emptyList()).hasIntrinsicSize())
    }

    @Test
    fun smallProjectionsKeepTextHierarchyAndLargerSkinsKeepTheirScale() {
        assertEquals(12f, fontSizeFor(TextRole.Label, 6f), .001f)
        assertEquals(14f, fontSizeFor(TextRole.Body, 7f), .001f)
        assertEquals(16f, fontSizeFor(TextRole.Title, 11f), .001f)
        assertEquals(34f, fontSizeFor(TextRole.Title, 34f), .001f)
        assertEquals("tuning-3", iconName("tuning-2"))
    }
}
