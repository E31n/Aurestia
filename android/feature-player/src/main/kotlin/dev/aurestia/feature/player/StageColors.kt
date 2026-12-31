// Adapted from sympHH, Copyright (c) Ichi-Kawaii, GPL-3.0-only. See android/feature-player/NOTICE.md.
package dev.aurestia.feature.player

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.luminance
import dev.aurestia.live.SpectrumColorStyle
import dev.aurestia.live.SpectrumColors
import dev.aurestia.design.musicColors
import dev.aurestia.design.musicHue
import kotlin.math.exp
import kotlin.math.max
import kotlin.math.pow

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
        val bin = (c.musicHue() / 15f).toInt()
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

internal fun stageColors(seed: Color, style: SpectrumColorStyle, dark: Boolean): SpectrumColors =
    musicColors(seed, style, dark)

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
