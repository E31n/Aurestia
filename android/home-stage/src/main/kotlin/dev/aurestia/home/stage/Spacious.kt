package dev.aurestia.home.stage

import dev.aurestia.bridge.Rect
import dev.aurestia.bridge.Tile
import dev.aurestia.bridge.Variant

// Draw the featured tile immediately below the controls, before secondary
// widgets such as the clock. This changes only the scrollable presentation.
internal fun spaciousOrder(tiles: List<IndexedValue<Tile>>): List<Tile> {
    val visible = tiles.map { it.value }
    val controls = visible.takeWhile { it.widget == "hud-actions" || it.widget == "hud-status" }
    val (featured, rest) = visible.drop(controls.size).partition { it.style.variant == Variant.Hero }
    return controls + featured + rest
}

internal data class SpaciousLayout(
    val artwork: Rect,
    val grid: Rect,
    val inset: Float,
    val gap: Float,
    val columns: Int,
) {
    val cellWidth get() = (grid.w - inset * 2 - gap * (columns - 1)) / columns
}

// Keep the artwork reachable, even after the list has scrolled. Anchors are
// physical coordinates, independent of the reading direction of the controls.
internal fun spaciousLayout(
    portrait: Boolean,
    width: Float,
    height: Float,
    anchorX: Float,
    fontScale: Float,
): SpaciousLayout {
    val artwork: Rect
    val grid: Rect
    if (portrait || width < 460f) {
        val top = minOf(height * .35f, width * .76f)
        artwork = Rect(0f, 0f, width, top)
        grid = Rect(0f, top, width, height - top)
    } else {
        val left = anchorX <= .5f
        val rail = maxOf(320f, width * .58f)
        artwork = Rect(if (left) 0f else rail, 0f, width - rail, height)
        grid = Rect(if (left) width - rail else 0f, 0f, rail, height)
    }
    val inset = if (grid.w >= 600f) 20f else 12f
    val gap = if (grid.w >= 600f) 14f else 10f
    val minCell = 292f * fontScale.coerceIn(1f, 1.5f)
    val columns = ((grid.w - inset * 2 + gap) / (minCell + gap)).toInt().coerceIn(1, 3)
    return SpaciousLayout(artwork, grid, inset, gap, columns)
}

internal data class CardSize(val unit: Float, val height: Float)

internal fun spaciousCard(tile: Tile, defaultHeight: Float?, width: Float, fontScale: Float): CardSize {
    val extra = fontScale.coerceIn(1f, 2f) - 1f
    // Keep the compact player view (30 x 14) available on phones. The clock
    // has its own display-size breakpoints. Extra text space belongs in the
    // height, since Compose already applies the system scale to sp.
    val unit = when (tile.widget) {
        "hud-actions" -> 11f
        "now-playing" -> (width / 36f).coerceIn(8f, 10f)
        else -> 8f
    }
    val content = when (tile.widget) {
        "hud-actions" -> 64f
        "hud-status" -> 64f + 16f * extra
        "clock" -> 112f + 60f * extra
        "now-playing" -> unit * 16f + 36f * extra
        else -> (defaultHeight ?: tile.rect.h).coerceIn(12f, 22f) * unit * (1f + extra * .6f)
    }
    val pad = (tile.style.pad ?: 0f).coerceAtLeast(0f) * unit
    return CardSize(unit, content + minOf(pad, width / 4, content / 2) * 2)
}
