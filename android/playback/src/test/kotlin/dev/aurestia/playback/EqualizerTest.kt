package dev.aurestia.playback

import dev.aurestia.bridge.*
import org.junit.Assert.*
import org.junit.Test
import kotlin.math.*

class EqualizerTest {
    @Test fun flatPreampAndIndependentChannels() {
        val flat = Equalizer(EqCurve(-6f, emptyList()), 48000, 2)
        assertEquals(501.2f, flat.apply(1000f, 0), .1f)
        for (shape in EqShape.entries) {
            val eq = Equalizer(EqCurve(0f, listOf(EqBand(shape, 1000f, 6f, 1f, true))), 48000, 2)
            var peak = 0f
            repeat(480) { index ->
                val input = (sin(2 * PI * index / 48) * 1000).toFloat()
                val result = eq.apply(input, 0)
                assertTrue(result.isFinite())
                if (index > 240) peak = max(peak, abs(result))
                assertEquals(0f, eq.apply(0f, 1), 0f)
            }
            assertEquals(if (shape == EqShape.Peak) 1995f else 1413f, peak, 6f)
        }
    }
}
