package dev.aurestia.feature.player

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.graphics.toArgb
import dev.aurestia.live.SpectrumColorStyle
import org.junit.Assert.*
import org.junit.Test

class StageColorsTest {
    @Test
    fun aSmallSaturatedRegionBeatsAPlainBorderAndMonoIsNeutral() {
        val pixels = IntArray(100) { if (it < 20) Color.Red.toArgb() else Color.White.toArgb() }
        val seed = requireNotNull(coverSeed(pixels))
        assertTrue(seed.red > seed.blue)
        assertNull(coverSeed(IntArray(8)))
        val colors = SpectrumColorStyle.entries.map { stageColors(seed, it, dark = true) }
        assertEquals(5, colors.distinct().size)
        val mono = colors[SpectrumColorStyle.Mono.ordinal]
        for (color in listOf(mono.viz1, mono.viz2, mono.viz3)) {
            assertEquals(color.red, color.green, .001f)
            assertEquals(color.blue, color.green, .001f)
        }
        val faithful = colors[SpectrumColorStyle.Faithful.ordinal].viz1
        assertTrue(faithful.red > faithful.green && faithful.red > faithful.blue)
        assertNotEquals(colors.first(), stageColors(Color.Blue, SpectrumColorStyle.Tonal, dark = true))
    }

    @Test
    fun blurRetainsTheCoversSpatialColoursAndSoftensEdges() {
        val pixels = IntArray(48 * 48) { if (it % 48 < 24) Color.Red.toArgb() else Color.Blue.toArgb() }
        val soft = blurCover(pixels)
        assertEquals(Color.Red, Color(soft.first()))
        assertEquals(Color.Blue, Color(soft.last()))
        val seam = Color(soft[24])
        assertTrue(seam.red > .3f && seam.blue > .3f)
    }

    @Test
    fun backdropStaysReadableForLightAndDarkThemes() {
        for (style in SpectrumColorStyle.entries) {
            for (pixel in listOf(Color.Yellow, Color.Black, Color.White, Color.Blue, Color.Magenta)) {
                val dark = backdropTone(pixel, style, dark = true)
                assertTrue(dark.luminance() <= .06f)
                assertTrue(backdropTone(pixel, style, dark = false).luminance() > .55f)
                if (style == SpectrumColorStyle.Mono) assertEquals(dark.red, dark.blue, .001f)
            }
        }
    }
}
