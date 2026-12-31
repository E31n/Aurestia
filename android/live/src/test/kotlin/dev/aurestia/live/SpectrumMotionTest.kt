package dev.aurestia.live

import dev.aurestia.bridge.SpectrumLook
import kotlin.math.abs
import org.junit.Assert.*
import org.junit.Test

class SpectrumMotionTest {
    @Test
    fun mirroredCurveKeepsItsPeaksAndJoinsAtBothPoles() {
        val levels = floatArrayOf(1f, .1f, .6f, .4f, 0f, .7f, .9f, .2f)
        val curve = RingCurve(levels.size)
        curve.trace(levels, softness = 0)
        val half = curve.radius.lastIndex
        assertEquals(1f, curve.radius.first(), 0f)
        assertEquals(.2f, curve.radius.last(), .0001f)
        assertTrue(curve.radius.all { it in 0f..1f })
        assertEquals(0f, curve.x.first(), .0001f)
        assertEquals(-1f, curve.y.first(), .0001f)
        assertEquals(0f, curve.x[half], .0001f)
        assertEquals(1f, curve.y[half], .0001f)
        curve.trace(levels, softness = 5)
        assertTrue(curve.radius.max() < 1f)
        assertTrue(curve.radius.min() > 0f)
    }

    @Test
    fun haloDelaysAreInSecondsAndFramesAreOwned() {
        for (hz in listOf(30, 60, 120)) {
            val trail = SpectrumTrail(1)
            val input = FloatArray(1)
            repeat(hz) {
                input[0] = (it + 1f) / hz
                trail.advance(input, 1f / hz)
            }
            input[0] = 0f
            assertEquals(6, haloSoftness.size)
            for (layer in 1..5) {
                assertEquals(1f - .05f * layer, trail.behind(layer)[0], .0001f)
            }
        }
    }

    @Test
    fun fullBassLeavesRoomForTheCoverStrokeAndTipsAtEveryHoleSize() {
        for (style in listOf(SpectrumStyle.Ring, SpectrumStyle.Halo)) {
            for (hole in listOf(40, 100, 160)) {
                val settings = SpectrumSettings(style, look = SpectrumLook(hole = hole, thickness = 200, tipSize = 400))
                val bounds = RingBounds(settings)
                bounds.update(1f)
                if (style == SpectrumStyle.Halo) {
                    assertEquals(0f, bounds.stroke, 0f)
                    assertEquals(0f, bounds.tip, 0f)
                }
                assertTrue(bounds.inner > settings.ringDiameterFraction() / 2)
                assertTrue(bounds.base - bounds.stroke / 2 >= bounds.inner)
                assertTrue(bounds.outer > bounds.base)
                assertTrue(bounds.outer + maxOf(bounds.tip, bounds.stroke / 2) <= .5f)
                assertEquals(bounds.inner * 2, settings.ringDiameterFraction() * settings.coverScale(1f), .0001f)
            }
        }
    }

    @Test
    fun waveRespondsToFrequencyAndItsInvertedTraceArrivesLater() {
        fun pulse(band: Int): SpectrumWave {
            val wave = SpectrumWave()
            val bins = FloatArray(64).apply { this[band] = 1f }
            wave.update(bins, 1f / 60)
            assertTrue(wave.lines[0].any { abs(it) > .001f })
            assertTrue(wave.lines[2].all { it == 0f })
            repeat(5) { wave.update(bins, 1f / 60) }
            assertTrue(wave.lines[2].any { abs(it) > .001f })
            assertTrue(wave.lines[0].indices.sumOf { (wave.lines[0][it] * wave.lines[2][it]).toDouble() } < 0)
            return wave
        }
        val bass = pulse(1)
        val treble = pulse(60)
        assertFalse(bass.lines[0].contentEquals(treble.lines[0]))
        repeat(120) { bass.update(FloatArray(64), 1f / 60) }
        assertTrue(bass.lines.all { line -> line.all { abs(it) < .001f } })
    }
}
