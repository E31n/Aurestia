package dev.aurestia.home.blocks

import dev.aurestia.bridge.Align
import dev.aurestia.bridge.Block
import dev.aurestia.bridge.TextRole

internal fun Block.Row.equalButtons(): Boolean {
    val weight = children.firstOrNull()?.common?.grow ?: return false
    return align == Align.Stretch && weight > 0f && children.all {
        it.block is Block.Button && it.common.grow == weight && it.common.w == null && it.common.h == null
    }
}

// Containers and pictures fill an unspecified stack axis. A cover, emblem or
// icon carries its own authored size and should stay centred in that space.
internal fun Block.hasIntrinsicSize() =
    this is Block.Icon || this is Block.Emblem || this is Block.Ring || (this is Block.Cover && size > 0f)

internal fun fontSizeFor(role: TextRole, requested: Float): Float {
    val minimum = when (role) {
        TextRole.Display -> 20f
        TextRole.Title -> 16f
        TextRole.Body -> 14f
        else -> 12f
    }
    return requested.coerceIn(minimum, 120f)
}
