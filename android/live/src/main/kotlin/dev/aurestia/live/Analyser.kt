package dev.aurestia.live

import kotlin.math.*

/** One audio writer, one display-clock reader shared by all visible visualizers. */
class Analyser {
    private val ring = FloatArray(32768)
    @Volatile private var written = 0L
    @Volatile private var streamStart = 0L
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
    private var lastFrame = Long.MIN_VALUE
    private var lastAudio = Long.MIN_VALUE

    fun accept(mono: FloatArray, count: Int, sampleRate: Int) {
        if (count <= 0 || sampleRate <= 0) return
        val start = written
        if (sampleRate != rate) {
            streamStart = start
            rate = sampleRate
        }
        val skip = (count - ring.size).coerceAtLeast(0)
        val offset = (start.toInt() + skip) and ring.lastIndex
        val first = min(count - skip, ring.size - offset)
        mono.copyInto(ring, offset, skip, skip + first)
        if (skip + first < count) mono.copyInto(ring, 0, skip + first, count)
        written = start + count
    }

    /** On the audio thread, discard buffered samples before a seek or discontinuity. */
    fun flush() {
        streamStart = written
    }

    /** Walk through Media3's bursts at playback speed. Only the UI thread does FFT work. */
    fun read(frameNanos: Long, speed: Float = 1f): FloatArray {
        if (lastFrame == frameNanos) return levels
        val elapsed = if (lastFrame == Long.MIN_VALUE) 0L else frameNanos - lastFrame
        lastFrame = frameNanos
        val available = written
        val origin = streamStart
        val hz = rate
        if (available <= origin || hz <= 0) {
            levels.fill(0f)
            return levels
        }
        // Keep at most 200 ms queued, leaving room for an in-flight 1024-frame tap write.
        val backlog = min(hz / 5, ring.size - 2 * n)
        val next = if (last <= origin) origin + n else
            last + (elapsed * 1e-9 * hz * speed).roundToLong().coerceAtLeast(1L)
        val end = next.coerceIn(available - backlog, available)
        if (end == last) {
            if (frameNanos - lastAudio >= 60_000_000L) levels.fill(0f)
            return levels
        }
        if (hz != lastRate) {
            // A logarithmic grid alone repeats the first few FFT bins across
            // dozens of bars. Reserve a distinct bin for every visible band.
            val first = (40.0 * n / hz).roundToInt().coerceIn(1, n / 2 - levels.size)
            val end = (18000.0 * n / hz).roundToInt().coerceIn(first + levels.size, n / 2)
            val extra = end - first - levels.size
            for (i in indices.indices) {
                val t = i.toDouble() / levels.size
                indices[i] = first + i + (extra * expm1(4.5 * t) / expm1(4.5)).roundToInt()
            }
            lastRate = hz
        }
        for (i in 0 until n) {
            val bin = Integer.reverse(i) ushr 22
            val index = end - n + i
            re[bin] = if (index < origin) 0f else ring[index.toInt() and ring.lastIndex] * window[i]
            im[bin] = 0f
        }
        if (written - end > ring.size - 2 * n || streamStart != origin) return levels
        last = end
        lastAudio = frameNanos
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
            for (k in indices[i] until indices[i + 1]) {
                peak = max(peak, re[k] * re[k] + im[k] * im[k])
            }
            levels[i] = (1f + log10(max(peak / (n * n / 16f), 1e-7f)) / 7f).coerceIn(0f, 1f)
        }
        return levels
    }
}
