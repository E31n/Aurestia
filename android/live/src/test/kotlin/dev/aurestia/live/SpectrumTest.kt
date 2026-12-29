package dev.aurestia.live

import kotlin.math.PI
import kotlin.math.sin
import org.junit.Assert.*
import org.junit.Test

class SpectrumTest {
    private val tone = FloatArray(1024) { sin(2 * PI * it / 32).toFloat() }
    private val silence = FloatArray(1024)

    @Test fun one_pcm_burst_drives_several_display_frames() {
        val analyser = Analyser()
        // Each block is exactly 32 ms. A latest-window reader misses both tones.
        for (block in listOf(tone, silence, tone, silence)) analyser.accept(block, block.size, 32000)
        assertTrue(analyser.read(0).max() > .95f)
        assertEquals(0f, analyser.read(32_000_000).max(), .001f)
        assertTrue(analyser.read(64_000_000).max() > .95f)
        assertEquals(0f, analyser.read(96_000_000).max(), .001f)
    }

    @Test fun readers_share_the_frame_and_a_stalled_tap_goes_quiet() {
        val analyser = Analyser()
        analyser.accept(tone, tone.size, 32000)
        assertTrue(analyser.read(0).max() > .95f)
        analyser.accept(silence, silence.size, 32000)
        assertTrue(analyser.read(0).max() > .95f)
        assertEquals(0f, analyser.read(16_000_000, speed = 2f).max(), .001f)
        analyser.accept(tone, tone.size, 32000)
        assertTrue(analyser.read(48_000_000).max() > .95f)
        assertEquals(0f, analyser.read(300_000_000).max(), .001f)
    }

    @Test fun a_large_backlog_and_format_changes_drop_old_audio() {
        val analyser = Analyser()
        repeat(40) { analyser.accept(tone, tone.size, 32000) }
        repeat(10) { analyser.accept(silence, silence.size, 32000) }
        assertEquals(0f, analyser.read(0).max(), .001f)
        analyser.accept(tone, tone.size, 48000)
        assertTrue(analyser.read(16_000_000).max() > .95f)
        analyser.accept(tone, tone.size, 48000)
        analyser.flush()
        assertEquals(0f, analyser.read(32_000_000).max(), .001f)
        analyser.accept(silence, silence.size, 48000)
        assertEquals(0f, analyser.read(48_000_000).max(), .001f)
    }

    @Test fun narrow_peaks_survive_downsampling_and_motion_is_refresh_rate_independent() {
        val input = FloatArray(128).apply { this[15] = 1f }
        val settings = SpectrumSettings(bars = 8)
        fun envelope(frames: Int): SpectrumFrame {
            val frame = SpectrumFrame(settings.bars)
            repeat(frames) { frame.update(input, settings, .05f / frames) }
            assertTrue(frame.bins.first() > .8f)
            repeat(frames) { frame.update(silence, settings, .05f / frames) }
            return frame
        }
        val slow = envelope(3)
        val fast = envelope(6)
        assertEquals(slow.bins.first(), fast.bins.first(), .001f)
        assertEquals(slow.peaks.first(), fast.peaks.first(), .001f)
        assertTrue(slow.bins.first() < slow.peaks.first())
    }
}
