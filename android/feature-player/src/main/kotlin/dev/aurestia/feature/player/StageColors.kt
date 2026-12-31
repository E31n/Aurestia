// Adapted from sympHH, Copyright (c) Ichi-Kawaii, GPL-3.0-only. See android/feature-player/NOTICE.md.
package dev.aurestia.feature.player

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.luminance
import dev.aurestia.live.SpectrumColorStyle
import dev.aurestia.live.SpectrumColors
import kotlin.math.exp
import kotlin.math.max
import kotlin.math.pow

private fun Color.hue(): Float {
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

/** Cluster by hue before averaging so opposing cover colours don't cancel to grey. */
internal fun coverSeed(pixels: IntArray): Color? {
    val votes = FloatArray(24)
    val red = FloatArray(24)
    val green = FloatArray(24)
    val blue = FloatArray(24)
    for (pixel in pixels) {
        val c = Color(pixel)
        val span = maxOf(c.red, c.green, c.blue) - minOf(c.red, c.green, c.blue)
        val weight = span * span * c.alpha
        val bin = (c.hue() / 15f).toInt()
        votes[bin] += weight
        red[bin] += weight * c.red
        green[bin] += weight * c.green
        blue[bin] += weight * c.blue
    }
    val best = votes.indices.maxBy { votes[it] }
    val n = votes[best]
    if (n < .01f) return null
    return Color(red[best] / n, green[best] / n, blue[best] / n)
}

// HSL approximations of the Material colour variants using only the existing Compose stack.
internal fun stageColors(seed: Color, style: SpectrumColorStyle, dark: Boolean): SpectrumColors {
    val hue = seed.hue()
    val strength = maxOf(seed.red, seed.green, seed.blue) - minOf(seed.red, seed.green, seed.blue)
    val tone = if (dark) .74f else .34f
    fun tint(offset: Float, saturation: Float, light: Float = tone) =
        Color.hsl((hue + offset + 360f) % 360f, saturation, light)
    val ink = if (dark) Color.White else Color.Black
    return when (style) {
        SpectrumColorStyle.Tonal -> SpectrumColors(tint(0f, .56f), tint(14f, .48f), tint(38f, .45f), ink)
        SpectrumColorStyle.Vibrant -> SpectrumColors(tint(0f, 1f), tint(32f, .95f), tint(-39f, 1f), ink)
        SpectrumColorStyle.Expressive -> SpectrumColors(tint(-120f, .85f), tint(28f, .78f), tint(84f, .9f), ink)
        SpectrumColorStyle.Faithful -> {
            val saturation = (strength * 1.4f).coerceAtMost(1f)
            SpectrumColors(tint(0f, saturation, if (dark) .6f else .4f), tint(0f, saturation), tint(0f, saturation * .65f), ink)
        }
        SpectrumColorStyle.Mono -> SpectrumColors(
            tint(0f, 0f, if (dark) .95f else .1f), tint(0f, 0f), tint(0f, 0f, if (dark) .57f else .46f), ink,
        )
    }
}

/** Keep the cover's local light and shade, with the same hue treatment as the spectrum. */
internal fun backdropTone(pixel: Color, style: SpectrumColorStyle, dark: Boolean): Color {
    val grey = .299f * pixel.red + .587f * pixel.green + .114f * pixel.blue
    val strength = when (style) {
        SpectrumColorStyle.Tonal -> 1.5f
        SpectrumColorStyle.Vibrant -> 2.4f
        SpectrumColorStyle.Expressive -> 2f
        SpectrumColorStyle.Faithful -> 1f
        SpectrumColorStyle.Mono -> 0f
    }
    fun channel(value: Float) = (grey + (value - grey) * strength).coerceIn(0f, 1f)
    val red = channel(pixel.red)
    val green = channel(pixel.green)
    val blue = channel(pixel.blue)
    // A -120 degree rotation sends red to blue, green to red and blue to green.
    val rich = if (style == SpectrumColorStyle.Expressive) Color(green, blue, red) else Color(red, green, blue)
    if (!dark) return Color(.78f + .2f * rich.red, .78f + .2f * rich.green, .78f + .2f * rich.blue)
    val light = rich.luminance()
    val cap = .058f
    val wanted = cap * (1f - exp(-light / (cap * 2.6f)))
    var scale = if (light > 0f) (wanted / light).pow(1f / 2.4f) else 0f
    fun shade() = Color(max(.045f, rich.red * scale), max(.045f, rich.green * scale), max(.045f, rich.blue * scale))
    var color = shade()
    while (color.luminance() > cap) {
        scale *= .97f
        color = shade()
    }
    return color
}
