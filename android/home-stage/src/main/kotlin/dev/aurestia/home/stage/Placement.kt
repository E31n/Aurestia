package dev.aurestia.home.stage

import dev.aurestia.bridge.*
import kotlin.math.abs

internal data class Placement(val tile: Tile, val index: Int, val bounds: Rect)

private fun Rect.near(b: Rect) =
    x <= b.x + b.w + 3 && b.x <= x + w + 3 && y <= b.y + b.h + 3 && b.y <= y + h + 3

fun Layout.visibleTiles() = tiles.withIndex().filter { (_, t) ->
    val r = t.rect
    !t.hidden && t.id.isNotBlank() && t.widget.isNotBlank() &&
        r.x.isFinite() && r.y.isFinite() && r.w > 0 && r.h > 0 && r.w.isFinite() && r.h.isFinite()
}.distinctBy { it.value.id }

// The Android bridge currently supplies Layout but no solved rectangles. Keep this
// projection isolated so the native solve result can replace it directly.
internal fun project(layout: Layout, portrait: Boolean, width: Float, height: Float): List<Placement> {
    val cw = if (portrait) 90f else 160f
    val ch = if (portrait) 160f else 90f
    val unit = minOf(width / cw, height / ch)
    val dx = (width - cw * unit).coerceAtLeast(0f)
    val dy = (height - ch * unit).coerceAtLeast(0f)
    val groups = mutableListOf<MutableList<IndexedValue<Tile>>>()
    for (item in layout.visibleTiles()) {
        val group = mutableListOf(item)
        if (item.value.pin == null) {
            val iterator = groups.iterator()
            while (iterator.hasNext()) {
                val previous = iterator.next()
                if (previous.any { it.value.pin == null && it.value.rect.near(item.value.rect) }) {
                    group.addAll(previous)
                    iterator.remove()
                }
            }
        }
        groups.add(group)
    }
    fun edge(before: Float, after: Float, tolerance: Float) = when {
        abs(before - after) <= tolerance -> .5f
        before < after -> 0f
        else -> 1f
    }
    return groups.flatMap { group ->
        val pin = group.first().value.pin
        val rects = group.map { it.value.rect }
        val x = when (pin?.x) {
            PinX.Right -> 1f
            PinX.Center -> .5f
            null -> edge(rects.minOf { it.x }, cw - rects.maxOf { it.x + it.w }, cw * .1f)
            else -> 0f
        }
        val y = when (pin?.y) {
            PinY.Bottom -> 1f
            PinY.Middle -> .5f
            null -> edge(rects.minOf { it.y }, ch - rects.maxOf { it.y + it.h }, ch * .15f)
            else -> 0f
        }
        fun offset(space: Float, short: Boolean, fraction: Float): Float {
            val shared = if (pin == null && short) minOf(space, unit * 13.5f) else 0f
            return shared / 2 + (space - shared) * fraction
        }
        group.map { (index, tile) ->
            val r = tile.rect
            Placement(tile, index, Rect(
                r.x * unit + offset(dx, portrait, x), r.y * unit + offset(dy, !portrait, y),
                r.w * unit + if (pin?.x == PinX.Stretch) dx else 0f,
                r.h * unit + if (pin?.y == PinY.Stretch) dy else 0f,
            ))
        }
    }.sortedBy { it.index }
}
