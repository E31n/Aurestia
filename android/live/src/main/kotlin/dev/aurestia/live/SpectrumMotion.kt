// Adapted from sympHH, Copyright (c) Ichi-Kawaii, GPL-3.0-only. See android/live/NOTICE.md.
package dev.aurestia.live

import kotlin.math.PI
import kotlin.math.abs
import kotlin.math.cos
import kotlin.math.exp
import kotlin.math.max
import kotlin.math.min
import kotlin.math.sin

/** Sample a 60 Hz history even on 90/120 Hz panels. Each Halo layer trails the previous by 50 ms. */
internal class SpectrumTrail(size: Int) {
    private val history = Array(17) { FloatArray(size) }
    private val previous = FloatArray(size)
    private val interpolated = FloatArray(size)
    private var head = 0
    private var fraction = 0f

    fun advance(bins: FloatArray, seconds: Float) {
        val ticks = (seconds * 60).coerceIn(0f, history.size.toFloat())
        var elapsed = 1f - fraction
        fraction += ticks
        while (fraction >= 1f) {
            head = (head + 1) % history.size
            val row = history[head]
            val part = (elapsed / ticks).coerceIn(0f, 1f)
            for (i in bins.indices) row[i] = previous[i] + (bins[i] - previous[i]) * part
            fraction -= 1f
            elapsed += 1f
        }
        bins.copyInto(previous)
    }

    /** Borrowed until the next lookup. Layer zero uses the current bins directly. */
    fun behind(layer: Int): FloatArray {
        val index = (head + history.size - layer * 3) % history.size
        val from = history[index]
        val to = history[(index + 1) % history.size]
        for (i in from.indices) interpolated[i] = from[i] + (to[i] - from[i]) * fraction
        return interpolated
    }
}

/** Distances are fractions of the shorter side. Reserve room for rounded strokes and peak markers. */
internal class RingBounds(private val settings: SpectrumSettings) {
    var inner = 0f
    var base = 0f
    var outer = 0f
    var stroke = 0f
    var tip = 0f

    fun update(bass: Float) {
        inner = settings.ringDiameterFraction() * settings.coverScale(bass) / 2
        if (settings.style == SpectrumStyle.Halo) {
            base = inner * 1.035f
            outer = .49f
            return
        }
        val room = .49f - inner
        stroke = min(.009f * settings.look.thickness.coerceIn(10, 200) / 100, room * .3f)
        tip = if (settings.look.tips) min(room * .33f, stroke * .45f * settings.look.tipSize.coerceIn(50, 400) / 100) else 0f
        base = inner + max(inner * .035f, stroke * .6f)
        outer = .49f - max(stroke / 2, tip)
    }
}

internal fun SpectrumSettings.coverScale(bass: Float): Float {
    val pulse = if (style == SpectrumStyle.Halo) .12f else .08f
    return min(1f + pulse * bass, .88f / ringDiameterFraction())
}

/** Trace just the right half, then reflect it when drawing. Reflected samples flatten both joins. */
internal class RingCurve(size: Int) {
    private val smooth = FloatArray(size)
    val radius = FloatArray(3 * (size - 1) + 1)
    val x = FloatArray(radius.size) { sin(PI * it / radius.lastIndex).toFloat() }
    val y = FloatArray(radius.size) { -cos(PI * it / radius.lastIndex).toFloat() }

    fun trace(levels: FloatArray, softness: Int) {
        val end = levels.lastIndex
        for (i in levels.indices) {
            var sum = 0f
            for (j in i - softness..i + softness) {
                val index = if (j > end) 2 * end - j else abs(j)
                sum += levels[index]
            }
            smooth[i] = sum / (2 * softness + 1)
        }
        for (i in 0 until end) {
            val a = smooth[abs(i - 1)]
            val b = smooth[i]
            val c = smooth[i + 1]
            val d = smooth[if (i + 2 > end) i else i + 2]
            // Catmull-Rom through band centres, bounded even at a sharp transient.
            for (step in 0..2) {
                val t = step / 3f
                radius[3 * i + step] = (b + .5f * t * (c - a + t *
                    (2 * a - 5 * b + 4 * c - d + t * (3 * (b - c) + d - a)))).coerceIn(0f, 1f)
            }
        }
        radius[radius.lastIndex] = smooth[end]
    }
}

/**
 * The shared tap exposes magnitudes without PCM phase. Project sixteen frequency groups onto
 * fixed harmonics so pitch changes the trace without a free-running oscillator. The main,
 * detail and delayed inverted traces follow sympHH's independent envelopes.
 */
internal class SpectrumWave {
    val lines = Array(3) { FloatArray(POINTS) }
    private val eased = Array(3) { FloatArray(POINTS) }
    private val peaks = FloatArray(3)
    private val bands = FloatArray(BANDS)
    private val trail = SpectrumTrail(BANDS)

    fun update(bins: FloatArray, seconds: Float) {
        bands.fill(0f)
        for (i in bins.indices) {
            val group = i * BANDS / bins.size
            bands[group] = max(bands[group], bins[i])
        }
        trail.advance(bands, seconds)
        val decay = exp(-seconds * .8f)
        for (layer in lines.indices) {
            val levels = if (layer == 2) trail.behind(1) else bands
            val pull = 1f - exp(-seconds * speed[layer])
            val shown = eased[layer]
            var peak = max(.65f, peaks[layer] * decay)
            for (i in shown.indices) {
                val basis = if (layer == 1) detail[i] else main[i]
                var target = 0f
                for (band in levels.indices) target += basis[band] * levels[band]
                shown[i] += (target - shown[i]) * pull
                peak = max(peak, abs(shown[i]))
            }
            peaks[layer] = peak
            for (i in shown.indices) lines[layer][i] = shown[i] * height[layer] / peak
        }
    }

    private companion object {
        const val POINTS = 256
        const val BANDS = 16
        val speed = floatArrayOf(16f, 22f, 10f)
        val height = floatArrayOf(.7f, .5f, -.4f)
        val main = harmonics(1.0)
        val detail = harmonics(.75)

        fun harmonics(span: Double) = Array(POINTS) { i ->
            FloatArray(BANDS) { band ->
                val x = (i.toDouble() / (POINTS - 1) - .5) * span
                sin(2 * PI * x * (band + 1) + band * band * 2.4).toFloat()
            }
        }
    }
}
