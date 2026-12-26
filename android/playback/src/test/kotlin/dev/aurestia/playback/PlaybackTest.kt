package dev.aurestia.playback

import android.content.Intent as Broadcast
import android.media.AudioManager
import android.os.Looper
import androidx.media3.common.Player
import androidx.media3.test.utils.FakeMediaSource
import androidx.media3.common.C
import androidx.media3.common.audio.AudioProcessor
import androidx.media3.common.util.UnstableApi
import androidx.media3.exoplayer.ExoPlayer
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

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [36])
@androidx.annotation.OptIn(UnstableApi::class)
class PlaybackTest {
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
            main.idle()
            val focus = manager.lastAudioFocusRequest.listener
            // The player handles the focus on its own thread and reports back to this one.
            fun until(done: () -> Boolean) {
                val end = System.nanoTime() + 5_000_000_000
                while (!done() && System.nanoTime() < end) { main.idle(); Thread.sleep(5) }
                assertTrue(done())
            }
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
