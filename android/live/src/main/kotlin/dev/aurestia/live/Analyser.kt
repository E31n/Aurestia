package dev.aurestia.live

import kotlin.math.*

/** One writer on the audio thread. The screen takes the latest complete window on demand. */
class Analyser {
    private val ring = FloatArray(4096)
    @Volatile private var written = 0L
    @Volatile private var rate = 0
    private val n = 1024
    private val re = FloatArray(n)
    private val im = FloatArray(n)
    private val window = FloatArray(n) { (.5 - .5 * cos(2.0 * PI * it / n)).toFloat() }
    private val cosine = FloatArray(n / 2) { cos(2.0 * PI * it / n).toFloat() }
    private val sine = FloatArray(n / 2) { -sin(2.0 * PI * it / n).toFloat() }
    private val levels = FloatArray(128)
    private val indices = IntArray(levels.size + 1)
    private var lastRate = 0
    private var last = 0L

    fun accept(mono: FloatArray, count: Int, sampleRate: Int) {
        val start = written
        for (i in 0 until count) ring[(start.toInt() + i) and ring.lastIndex] = mono[i]
        rate = sampleRate
        written = start + count
    }

    /** Radix-two FFT with a Hann window and logarithmic frequency buckets. UI thread only. */
    fun read(): FloatArray {
        val end = written
        val hz = rate
        if (end == last || hz <= 0) return levels
        if (hz != lastRate) {
            for (i in indices.indices) {
                val frequency = 40.0 * (min(18000.0, hz / 2.0) / 40.0).pow(i.toDouble() / levels.size)
                indices[i] = (frequency * n / hz).roundToInt().coerceIn(1, n / 2 - 1)
            }
            lastRate = hz
        }
        for (i in 0 until n) {
            val bin = Integer.reverse(i) ushr 22
            re[bin] = ring[(end.toInt() - n + i) and ring.lastIndex] * window[i]
            im[bin] = 0f
        }
        if (written - end > ring.size - n) return levels
        last = end
        var span = 2
        while (span <= n) {
            val half = span / 2
            for (start in 0 until n step span) {
                for (i in 0 until half) {
                    val a = start + i
                    val b = a + half
                    val angle = i * (n / span)
                    val r = re[b] * cosine[angle] - im[b] * sine[angle]
                    val j = re[b] * sine[angle] + im[b] * cosine[angle]
                    re[b] = re[a] - r
                    im[b] = im[a] - j
                    re[a] += r
                    im[a] += j
                }
            }
            span *= 2
        }
        for (i in levels.indices) {
            var peak = 0f
            for (k in indices[i] until max(indices[i] + 1, indices[i + 1])) {
                peak = max(peak, re[k] * re[k] + im[k] * im[k])
            }
            levels[i] = (1f + log10(max(peak / (n * n / 16f), 1e-7f)) / 7f).coerceIn(0f, 1f)
        }
        return levels
    }
}
