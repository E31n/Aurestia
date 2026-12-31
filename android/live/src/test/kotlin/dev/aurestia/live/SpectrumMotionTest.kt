package dev.aurestia.live

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.luminance
import dev.aurestia.bridge.SpectrumLook
import kotlin.math.PI
import kotlin.math.abs
import org.junit.Assert.*
import org.junit.Test

class SpectrumMotionTest {
    @Test
    fun tempoFollowsMeanEnergyAndCapsStallsWhileRotationIsOptional() {
        val clock = SpectrumClock()
        clock.advance(0f, 1f)
        assertEquals(.008f, clock.radians, .000001f)
        clock.advance(1f, .1f)
        assertEquals(.041f, clock.radians, .000001f)
        val ring = SpectrumSettings(style = SpectrumStyle.Ring)
        assertEquals(0f, clock.degrees(ring), 0f)
        assertEquals((.041 * 180 / PI).toFloat(), clock.degrees(ring.copy(rotate = true)), .0001f)
        assertEquals(0f, clock.degrees(SpectrumSettings(rotate = true)), 0f)
        for (hz in listOf(30, 60, 120)) {
            val running = SpectrumClock()
            repeat(40 * hz) { running.advance(.5f, 1f / hz) }
            assertEquals((40 * .205 - 2 * PI).toFloat(), running.radians, .001f)
        }
    }

    @Test
    fun radialStylesFallFasterWithoutChangingSteadyLevelsOrBassBandCount() {
        val input = FloatArray(64) { if (it < 4) .6f else 0f }
        fun after(style: SpectrumStyle, hz: Int): Float {
            val settings = SpectrumSettings(style)
            val frame = SpectrumFrame(64, style)
            repeat(hz) { frame.update(input, settings, 1f / hz) }
            assertEquals(.6f, frame.bins.first(), .0001f)
            assertEquals(.3f, frame.bass, .0001f)
            assertEquals(.0375f, frame.energy, .0001f)
            val silent = FloatArray(64)
            repeat(hz / 10) { frame.update(silent, settings, 1f / hz) }
            return frame.bins.first()
        }
        val quick = after(SpectrumStyle.Ring, 60)
        assertTrue(quick < .8f * after(SpectrumStyle.Bars, 60))
        assertEquals(quick, after(SpectrumStyle.Halo, 120), .0001f)
    }

    @Test
    fun peakWaitsHalfASecondThenAcceleratesAndCannotFallThroughTheLevel() {
        val settings = SpectrumSettings(bars = 8)
        val frame = SpectrumFrame(8)
        fun step(level: Float, seconds: Float) = frame.update(floatArrayOf(level), settings, seconds)
        step(.8f, .01f)
        repeat(5) { step(.2f, .1f) }
        assertEquals(.8f, frame.peaks.first(), .0001f)
        step(.2f, 10f)
        assertEquals(.8f - 3.5f * .1f * .1f / 2, frame.peaks.first(), .0001f)
        repeat(8) { step(.2f, .1f) }
        assertEquals(.2f, frame.peaks.first(), .0001f)
        step(.9f, .01f)
        assertEquals(.9f, frame.peaks.first(), .0001f)
    }

    @Test
    fun haloFrontUsesTheForegroundToneInBothThemes() {
        val light = SpectrumColors(Color.Blue, Color.Cyan, Color.Magenta, Color.Black)
        assertTrue(light.haloColor(0).luminance() < .1f)
        assertTrue(light.copy(ink = Color.White).haloColor(0).luminance() > .55f)
    }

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
