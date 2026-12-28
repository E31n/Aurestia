package dev.aurestia.playback

import dev.aurestia.bridge.EqBand
import dev.aurestia.bridge.EqCurve
import dev.aurestia.bridge.EqShape
import kotlin.math.PI
import kotlin.math.cos
import kotlin.math.pow
import kotlin.math.sin
import kotlin.math.sqrt

/** PCM16 equalizer. Only the playback thread reads or updates filter history. */
internal class Equalizer(curve: EqCurve, rate: Int, channels: Int) {
    private val preamp = 10.0.pow(curve.preampDb.takeIf { it.isFinite() }?.coerceIn(-15f, 15f)?.toDouble()?.div(20.0) ?: 0.0)
    private val filters = curve.bands.filter {
        it.on && it.gainDb.isFinite() && it.gainDb != 0f && it.q.isFinite() &&
            it.freqHz.isFinite() && it.freqHz >= 10f && it.freqHz < rate * .5
    }.map { Filter(it, rate, channels) }.toTypedArray()

    fun apply(value: Float, channel: Int): Float {
        var x = value * preamp
        for (filter in filters) x = filter.step(x, channel)
        return x.toFloat()
    }

    // RBJ peaking and shelving biquads, transposed direct form II.
    private class Filter(band: EqBand, rate: Int, channels: Int) {
        private val z1 = DoubleArray(channels)
        private val z2 = DoubleArray(channels)
        private val b0: Double
        private val b1: Double
        private val b2: Double
        private val a1: Double
        private val a2: Double

        init {
            val w = 2.0 * PI * band.freqHz / rate
            val c = cos(w)
            val alpha = sin(w) / (2.0 * band.q.coerceIn(.1f, 20f))
            val a = 10.0.pow(band.gainDb.coerceIn(-15f, 15f) / 40.0)
            val p = a + 1
            val m = a - 1
            val k = 2 * sqrt(a) * alpha
            val coef = when (band.shape) {
                EqShape.Peak -> doubleArrayOf(1 + alpha*a, -2*c, 1 - alpha*a, 1 + alpha/a, -2*c, 1 - alpha/a)
                EqShape.LowShelf -> doubleArrayOf(a*(p-m*c+k), 2*a*(m-p*c), a*(p-m*c-k),
                    p+m*c+k, -2*(m+p*c), p+m*c-k)
                EqShape.HighShelf -> doubleArrayOf(a*(p+m*c+k), -2*a*(m+p*c), a*(p+m*c-k),
                    p-m*c+k, 2*(m-p*c), p-m*c-k)
            }
            b0 = coef[0] / coef[3]
            b1 = coef[1] / coef[3]
            b2 = coef[2] / coef[3]
            a1 = coef[4] / coef[3]
            a2 = coef[5] / coef[3]
        }

        fun step(x: Double, channel: Int): Double {
            val y = b0 * x + z1[channel]
            z1[channel] = b1 * x - a1 * y + z2[channel]
            z2[channel] = b2 * x - a2 * y
            return y
        }
    }
}
