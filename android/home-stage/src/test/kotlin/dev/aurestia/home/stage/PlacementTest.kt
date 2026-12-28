package dev.aurestia.home.stage

import dev.aurestia.bridge.*
import org.junit.Assert.*
import org.junit.Test

class PlacementTest {
    private val actions = Tile("actions", "hud-actions", Rect(3f, 3f, 40f, 8f))
    private val player = Tile("np", "now-playing", Rect(3f, 76f, 84f, 28f))

    @Test
    fun signalUsesActualCanvasUnitsAndSwitchesWhenFiveActionsCannotFit() {
        val layout = Layout(listOf(actions, player))
        val unit = projectionUnit(true, 360f, 640f)
        assertEquals(4f, unit, .001f)
        val projected = project(layout, true, 360f, 640f)
        assertEquals(40f, projected.first().bounds.w / unit, .001f)
        assertTrue(preferSpacious(layout, true, 360f, 640f, 1f))
        assertFalse(preferSpacious(layout, true, 720f, 1280f, 1f))
        assertTrue(preferSpacious(layout, true, 720f, 1280f, 1.6f))
        val landscape = actions.copy(rect = Rect(5f, 3f, 22f, 5f))
        assertTrue(preferSpacious(Layout(listOf(landscape)), false, 1280f, 720f, 1f))
    }

    @Test
    fun reflowOnlyForNewCollisionsBetweenIndependentlyPinnedTiles() {
        val a = player.copy(id = "a", rect = Rect(4f, 4f, 40f, 20f), pin = Pin(PinX.Right, PinY.Top))
        val b = player.copy(id = "b", rect = Rect(50f, 4f, 40f, 20f), pin = Pin(PinX.Left, PinY.Top))
        assertFalse(preferSpacious(Layout(listOf(a, b)), false, 1280f, 720f, 1f))
        assertTrue(preferSpacious(Layout(listOf(a, b)), false, 1440f, 720f, 1f))
        assertFalse(preferSpacious(Layout(listOf(a, b.copy(rect = a.rect))), false, 1440f, 720f, 1f))
        assertFalse(preferSpacious(Layout(listOf(a, b.copy(hidden = true))), false, 1440f, 720f, 1f))
    }

    @Test
    fun featuredTileFollowsControlsWithoutChangingClassicOrder() {
        val clock = Tile("clock", "clock", Rect(4f, 14f, 46f, 18f))
        val featured = player.copy(style = TileStyle(variant = Variant.Hero))
        val layout = Layout(listOf(actions, clock, featured))
        assertEquals(listOf(actions, featured, clock), spaciousOrder(layout.visibleTiles()))
        assertEquals(listOf(actions, clock, featured), layout.tiles)
    }

    @Test
    fun portraitKeepsTheArtworkClearAndPhoneControlsReachable() {
        val layout = spaciousLayout(true, 320f, 530f, .33f, 1f)
        assertEquals(layout.artwork.h, layout.grid.y, .001f)
        assertEquals(530f, layout.grid.h + layout.grid.y, .001f)
        assertEquals(1, layout.columns)
        val card = spaciousCard(actions, 5f, layout.cellWidth, 1f)
        assertTrue(card.height >= 48f && layout.cellWidth >= 5 * 48f)
        assertTrue(layout.cellWidth / card.unit >= 22f)
        val now = spaciousCard(player, 24f, layout.cellWidth, 1f)
        assertTrue(layout.cellWidth / now.unit >= 30f && now.height / now.unit >= 14f)
    }

    @Test
    fun landscapeReservesTheAuthoredSideAndLargeTypeGetsWiderCells() {
        val left = spaciousLayout(false, 740f, 292f, .33f, 1f)
        val right = spaciousLayout(false, 740f, 292f, .72f, 1f)
        assertEquals(left.artwork.w, left.grid.x, .001f)
        assertEquals(right.grid.w, right.artwork.x, .001f)
        assertEquals(left.cellWidth, right.cellWidth, .001f)
        assertTrue(left.cellWidth >= 5 * 48f)
        val tablet = spaciousLayout(false, 1280f, 720f, .33f, 1f)
        val large = spaciousLayout(false, 1280f, 720f, .33f, 2f)
        assertEquals(2, tablet.columns)
        assertEquals(1, large.columns)
        val padded = player.copy(style = TileStyle(pad = 1.4f))
        val card = spaciousCard(padded, 24f, tablet.cellWidth, 1f)
        val bigger = spaciousCard(padded, 24f, tablet.cellWidth, 2f)
        assertEquals(card.unit, bigger.unit, .001f)
        assertTrue(bigger.height > card.height)
        assertEquals(16f, card.height / card.unit - 2.8f, .001f)
    }
}
