// Colour variants adapted from sympHH, GPL-3.0-only. See android/design/NOTICE.md.
package dev.aurestia.design

import androidx.compose.ui.graphics.Color
import dev.aurestia.bridge.SettingKey
import dev.aurestia.bridge.SettingsSlice
import kotlinx.serialization.json.*

enum class MusicColorStyle { Tonal, Vibrant, Expressive, Faithful, Mono }

data class MusicColors(val viz1: Color, val viz2: Color, val viz3: Color, val ink: Color)

fun SettingsSlice.musicColorStyle(): MusicColorStyle {
    val legacy = (values[SettingKey.Ui("visualizer")] as? JsonObject)?.get("colorStyle")
    val saved = values[SettingKey.Ui("appearance.colorStyle")] ?: legacy
    val name = (saved as? JsonPrimitive)?.contentOrNull
    return MusicColorStyle.entries.firstOrNull { it.name.equals(name, true) } ?: MusicColorStyle.Tonal
}

fun SettingsSlice.useGradients(): Boolean =
    (values[SettingKey.Ui("visualizer.gradient")] as? JsonPrimitive)?.booleanOrNull ?: true

fun Color.musicHue(): Float {
    val high = maxOf(red, green, blue)
    val span = high - minOf(red, green, blue)
    if (span == 0f) return 0f
    val sector = when (high) {
        red -> (green - blue) / span
        green -> 2f + (blue - red) / span
        else -> 4f + (red - green) / span
    }
    return (sector * 60f + 360f) % 360f
}

// HSL approximations of the Material colour variants using only the existing Compose stack.
fun musicColors(seed: Color, style: MusicColorStyle, dark: Boolean): MusicColors {
    val hue = seed.musicHue()
    val strength = maxOf(seed.red, seed.green, seed.blue) - minOf(seed.red, seed.green, seed.blue)
    val tone = if (dark) .74f else .34f
    fun tint(offset: Float, saturation: Float, light: Float = tone) =
        Color.hsl((hue + offset + 360f) % 360f, saturation, light)
    val ink = if (dark) Color.White else Color.Black
    return when (style) {
        MusicColorStyle.Tonal -> MusicColors(tint(0f, .56f), tint(14f, .48f), tint(38f, .45f), ink)
        MusicColorStyle.Vibrant -> MusicColors(tint(0f, 1f), tint(32f, .95f), tint(-39f, 1f), ink)
        MusicColorStyle.Expressive -> MusicColors(tint(-120f, .85f), tint(28f, .78f), tint(84f, .9f), ink)
        MusicColorStyle.Faithful -> {
            val saturation = (strength * 1.4f).coerceAtMost(1f)
            MusicColors(tint(0f, saturation, if (dark) .6f else .4f), tint(0f, saturation), tint(0f, saturation * .65f), ink)
        }
        MusicColorStyle.Mono -> MusicColors(
            tint(0f, 0f, if (dark) .95f else .1f), tint(0f, 0f), tint(0f, 0f, if (dark) .57f else .46f), ink,
        )
    }
}
