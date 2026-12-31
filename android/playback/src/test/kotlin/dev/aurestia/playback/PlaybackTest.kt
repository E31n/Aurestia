package dev.aurestia.playback

import android.content.Intent as Broadcast
import android.media.AudioDeviceInfo
import android.media.AudioManager
import android.os.Looper
import androidx.media3.common.Player
import androidx.media3.test.utils.FakeMediaSource
import androidx.media3.common.C
import androidx.media3.common.audio.AudioProcessor
import androidx.media3.common.util.UnstableApi
import androidx.media3.exoplayer.ExoPlayer
import com.google.common.collect.ImmutableList
import dev.aurestia.bridge.*
import dev.aurestia.testing.FakeCore
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.time.Duration
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.shadows.AudioDeviceInfoBuilder

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [36])
@androidx.annotation.OptIn(UnstableApi::class)
class PlaybackTest {
    @Test fun one_service_start_per_lifetime_and_prompt_failure_is_optional() {
        var starts = 0
        val session = PlaybackSession({ error("notification unavailable") }, { starts++ })
        session.begin()
        session.begin()
        assertEquals(1, starts)
        session.active = false
        session.begin()
        assertEquals(2, starts)
    }

    @Test fun pcm_gain_mono_and_balance_are_applied_before_tapping() {
        val tap = SampleTap()
        tap.configure(AudioProcessor.AudioFormat(44100, 2, C.ENCODING_PCM_16BIT))
        tap.flush(AudioProcessor.StreamMetadata.DEFAULT)
        tap.update(DspSettings(balance = 1f, mono = true), ReplayGain(-6.0206f, null, null, null), false)
        val input = ByteBuffer.allocateDirect(4).order(ByteOrder.nativeOrder())
            .putShort(16384).putShort(0).apply { flip() }
        var value = 0f
        tap.listener = SampleListener { mono, _, _ -> value = mono[0] }
        tap.queueInput(input)
        val output = tap.output.order(ByteOrder.nativeOrder())
        assertEquals(0, output.short.toInt())
        assertEquals(4096, output.short.toInt())
        assertEquals(0.0625f, value, 0.0001f)
        tap.update(DspSettings(gainMode = GainMode.Off), null, false)
        tap.listener = SampleListener { _, _, _ -> error("visualizer failed") }
        tap.queueInput(input.apply { rewind() })
        assertEquals(16384, tap.output.order(ByteOrder.nativeOrder()).short.toInt())
    }

    @Test fun contract_suite() {
        val clock = Heard(1000)
        clock.sample(1320, true)
        clock.sample(9000, false)
        clock.sample(9500, true)
        clock.sample(9400, false)
        clock.sample(9500, true)
        assertEquals(920, clock.total)

        val core = FakeCore()
        val head = Playhead()
        val state = core.playback.value.copy(status = PlayStatus.Playing, loopRange = Span(40000, 43000))
        assertEquals(40500, head.at(state, 1500))
        head.hold(11300)
        assertEquals(11300, head.at(state, 2000))
        head.letGo(10000, core)
        assertEquals(10000, head.at(state, 2000))
        val seek = (core.intents.single() as Intent.Playback).value as PlaybackIntent.SeekTo
        assertEquals(41000, head.at(state.copy(seekSequence = seek.sequence), 2000))
    }

    @Test fun session_buttons_become_intents() {
        val core = FakeCore()
        val engine = ExoPlayer.Builder(RuntimeEnvironment.getApplication()).build()
        val controls = Controls(engine, core)
        try {
            controls.play()
            controls.seekToNext()
            controls.seekToPrevious()
            core.likeCurrent()
            assertEquals(listOf(
                Intent.Playback(PlaybackIntent.Play),
                Intent.Playback(PlaybackIntent.Next),
                Intent.Playback(PlaybackIntent.Previous),
                Intent.Library(LibraryIntent.SetLiked(PlayTarget.Tracks(listOf(1L)), false)),
            ), core.intents)
        } finally {
            controls.release()
        }
    }

    @Test fun losing_the_system_bluetooth_route_pauses_once_and_reconnect_stays_paused() {
        val app = RuntimeEnvironment.getApplication()
        val main = shadowOf(Looper.getMainLooper())
        val manager = shadowOf(app.getSystemService(AudioManager::class.java)!!)
        val headset = AudioDeviceInfoBuilder.newBuilder().setType(AudioDeviceInfo.TYPE_BLUETOOTH_A2DP).build()
        val hdmi = AudioDeviceInfoBuilder.newBuilder().setType(AudioDeviceInfo.TYPE_HDMI).build()
        val backend = ExoAudioBackend(app, startSession = {})
        val events = mutableListOf<AudioEvent>()
        try {
            val attributes = backend.player.audioAttributes.platformAudioAttributes
            manager.setAudioDevicesForAttributes(attributes, ImmutableList.of(headset))
            manager.setOutputDevices(listOf(hdmi, headset))
            backend.start { events += it }
            main.idle()
            val route = backend.outputs().single { it.isDefault }
            assertEquals(OutputKind.Bluetooth, route.kind)
            assertNull("Route capabilities do not identify the active stream rate", route.sampleRateHz)
            backend.player.play()
            manager.removeOutputDevice(hdmi, true)
            main.idle()
            assertTrue(backend.player.playWhenReady)
            manager.setAudioDevicesForAttributes(attributes, ImmutableList.of())
            manager.removeOutputDevice(headset, true)
            main.idle()
            assertFalse(backend.player.playWhenReady)
            manager.addOutputDevice(headset, true)
            main.idle()
            assertFalse(backend.player.playWhenReady)
            assertEquals(listOf(AudioEvent.OutputLost(route.key)), events.filterIsInstance<AudioEvent.OutputLost>())
        } finally {
            backend.close()
            main.idle()
        }
    }

    @Test fun focus_and_noisy() {
        val app = RuntimeEnvironment.getApplication()
        val main = shadowOf(Looper.getMainLooper())
        val manager = shadowOf(app.getSystemService(AudioManager::class.java)!!)
        val backend = ExoAudioBackend(app, startSession = {})
        val player = backend.player
        try {
            player.setMediaSource(FakeMediaSource())
            player.prepare()
            player.play()
            // Both the initial request and subsequent changes cross the playback thread.
            fun until(done: () -> Boolean) {
                val end = System.nanoTime() + 5_000_000_000
                while (!done() && System.nanoTime() < end) { main.idle(); Thread.sleep(5) }
                assertTrue(done())
            }
            until { manager.lastAudioFocusRequest?.listener != null }
            val focus = checkNotNull(manager.lastAudioFocusRequest?.listener)
            focus.onAudioFocusChange(AudioManager.AUDIOFOCUS_LOSS_TRANSIENT)
            until { player.playbackSuppressionReason != Player.PLAYBACK_SUPPRESSION_REASON_NONE }
            focus.onAudioFocusChange(AudioManager.AUDIOFOCUS_GAIN)
            until { player.playbackSuppressionReason == Player.PLAYBACK_SUPPRESSION_REASON_NONE }
            assertTrue(player.playWhenReady)
            focus.onAudioFocusChange(AudioManager.AUDIOFOCUS_LOSS_TRANSIENT_CAN_DUCK)
            main.idle()
            assertTrue(player.playWhenReady)
            app.sendBroadcast(Broadcast(AudioManager.ACTION_AUDIO_BECOMING_NOISY))
            until { !player.playWhenReady }
        } finally {
            backend.close()
            main.idle()
        }
    }

    @Test fun empty_pipeline_polls_leave_the_next_audio_block_intact() {
        val processor = SampleTap()
        processor.configure(AudioProcessor.AudioFormat(44100, 2, C.ENCODING_PCM_16BIT))
        processor.flush(AudioProcessor.StreamMetadata.DEFAULT)
        processor.queueInput(AudioProcessor.EMPTY_BUFFER)
        assertFalse(processor.output.hasRemaining())
        val input = ByteBuffer.allocateDirect(4).order(ByteOrder.nativeOrder())
            .putShort(1234).putShort(-1234).apply { flip() }
        processor.queueInput(input)
        processor.queueInput(AudioProcessor.EMPTY_BUFFER)
        val output = processor.output.order(ByteOrder.nativeOrder())
        assertEquals(1234, output.short.toInt())
        assertEquals(-1234, output.short.toInt())
    }

    @Test fun tap_preserves_a_large_pcm_burst_and_signals_discontinuities() {
        val processor = SampleTap()
        processor.configure(AudioProcessor.AudioFormat(48000, 1, C.ENCODING_PCM_16BIT))
        processor.flush(AudioProcessor.StreamMetadata.DEFAULT)
        val input = ByteBuffer.allocateDirect(5000).order(ByteOrder.nativeOrder())
        repeat(2500) { input.putShort(it.toShort()) }
        input.flip()
        var frames = 0
        var flushed = false
        processor.listener = object : SampleListener {
            override fun samples(mono: FloatArray, count: Int, sampleRate: Int) {
                assertEquals(48000, sampleRate)
                repeat(count) { assertEquals(frames++ / 32768f, mono[it], 0f) }
            }
            override fun flush() { flushed = true }
        }
        processor.queueInput(input)
        assertEquals(2500, frames)
        val output = processor.output.order(ByteOrder.nativeOrder())
        repeat(2500) { assertEquals(it, output.short.toInt()) }
        processor.flush(AudioProcessor.StreamMetadata.DEFAULT)
        assertTrue(flushed)
    }

    @Test fun tap_delivers_samples() {
        val processor = SampleTap()
        processor.configure(AudioProcessor.AudioFormat(44100, 2, C.ENCODING_PCM_16BIT))
        processor.flush(AudioProcessor.StreamMetadata.DEFAULT)
        val received = mutableListOf<Float>()
        processor.listener = SampleListener { mono, count, rate ->
            assertEquals(44100, rate)
            received += mono.take(count)
        }
        val pcm = ByteBuffer.allocateDirect(8).order(ByteOrder.nativeOrder())
            .putShort(16384).putShort(16384).putShort(-8192).putShort(8192).apply { flip() }
        processor.queueInput(pcm)
        assertEquals(listOf(.5f, 0f), received)
        processor.listener = null
        processor.queueInput(pcm.apply { rewind() })
        assertEquals(2, received.size)
    }

    @Test fun service_stops_itself_after_ten_paused_minutes() {
        val main = shadowOf(Looper.getMainLooper())
        var stopped = false
        val timer = PauseTimer { stopped = true }
        timer.paused(true)
        main.idleFor(Duration.ofMinutes(9))
        assertFalse(stopped)
        timer.paused(false)
        main.idleFor(Duration.ofMinutes(2))
        assertFalse(stopped)
        timer.paused(true)
        main.idleFor(Duration.ofMinutes(10))
        assertTrue(stopped)
    }
}
