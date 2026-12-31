// Adapted from sympHH and symphh-engine, Copyright (c) Ichi-Kawaii, GPL-3.0-only. See android/live/NOTICE.md.
package dev.aurestia.live

import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.setValue
import kotlin.math.PI
import kotlin.math.abs
import kotlin.math.max
import kotlin.math.min

/** Advanced by the single resumed playback tap. Only the drawing and backdrop layers read it. */
@Stable
class SpectrumClock {
    var radians by mutableFloatStateOf(0f)
        private set

    internal fun advance(energy: Float, seconds: Float) {
        radians = (radians + seconds.coerceIn(0f, .1f) * (.08f + .25f * energy)) % (2 * PI).toFloat()
    }

    internal fun degrees(settings: SpectrumSettings): Float =
        if (settings.style.circular && settings.rotate) radians * (180 / PI).toFloat() else 0f
}

// The engine tunes its gravity and memory at 66 Hz. Tabulate a unit peak falling to silence,
// then sample by elapsed time so high-refresh screens get the same response. The tap already
// supplies normalized levels, so give the memory filter unity gain and omit automatic gain.
private class Release(calm: Float, drop: Float) {
    private val curve = FloatArray(67)

    init {
        curve[0] = 1f
        for (tick in 1..curve.lastIndex) {
            val fall = tick * drop
            val value = max(0f, 1f - fall * fall * 2f / calm)
            curve[tick] = value * (1f - calm) + curve[tick - 1] * calm
        }
    }

    fun at(seconds: Float): Float {
        val tick = seconds * 66f
        val i = tick.toInt()
        if (i >= curve.lastIndex) return 0f
        return curve[i] + (curve[i + 1] - curve[i]) * (tick - i)
    }
}

private val quickRelease = Release(.5f, .05f)
private val calmRelease = Release(.77f, .028f)

internal class SpectrumFrame(size: Int, style: SpectrumStyle = SpectrumStyle.Bars) {
    val bins = FloatArray(size)
    val peaks = FloatArray(size)
    val trail = if (style == SpectrumStyle.Halo) SpectrumTrail(size) else null
    val wave = if (style == SpectrumStyle.Wave) SpectrumWave() else null
    private val waveInput = if (wave != null) FloatArray(size) else null
    private val fallFrom = FloatArray(size)
    private val fallTime = FloatArray(size)
    private val peakAge = FloatArray(size)
    var bass = 0f
        private set
    var energy = 0f
        private set

    fun update(input: FloatArray, settings: SpectrumSettings, seconds: Float) {
        val dt = seconds.coerceIn(0f, .1f)
        val release = if (settings.style.circular) quickRelease else calmRelease
        val centred = settings.look.centred
        val bands = if (centred) (bins.size + 1) / 2 else bins.size
        var sum = 0f
        for (i in bins.indices) {
            val band = if (centred) abs(2 * i - bins.lastIndex) / 2 else i
            val from = band * input.size / bands
            val end = max(from + 1, (band + 1) * input.size / bands).coerceAtMost(input.size)
            var value = 0f
            for (k in from until end) value = max(value, input[k])
            val target = (value * settings.sensitivity).coerceIn(0f, 1f)
            // Wave has its own three response rates, independent of the meter's fall.
            waveInput?.set(i, target)
            fallTime[i] += dt
            val falling = fallFrom[i] * release.at(fallTime[i])
            if (target >= falling) {
                fallFrom[i] = target
                fallTime[i] = 0f
            }
            bins[i] = max(target, falling)
            sum += bins[i]
            updatePeak(i, dt)
        }
        energy = sum / bins.size
        val low = min(8, bands)
        var bassSum = 0f
        for (i in 0 until low) bassSum += bins[if (centred) bins.lastIndex / 2 - i else i]
        bass = bassSum / low
        trail?.advance(bins, dt)
        if (waveInput != null) wave?.update(waveInput, dt)
    }

    private fun updatePeak(i: Int, dt: Float) {
        if (bins[i] >= peaks[i]) {
            peaks[i] = bins[i]
            peakAge[i] = 0f
            return
        }
        // Hold for half a second, then integrate the engine's 3.5 units/s² pull across this frame.
        val before = max(0f, peakAge[i] - .5f)
        peakAge[i] += dt
        val after = max(0f, peakAge[i] - .5f)
        peaks[i] = max(bins[i], peaks[i] - 1.75f * (after * after - before * before))
    }
}
