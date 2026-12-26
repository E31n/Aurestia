package dev.aurestia.playback

import android.content.Context
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import dev.aurestia.bridge.*
import java.io.File
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.CopyOnWriteArrayList
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class TwoFilesTest {
    // Silent PCM fixtures exercise the decoder and real output clock without packaged audio.
    private fun fixture(app: Context, token: Long): PlayItem {
        val file = File.createTempFile("handoff", ".wav", app.cacheDir)
        val data = ByteBuffer.allocate(44100 * 2 + 44).order(ByteOrder.LITTLE_ENDIAN)
        data.put("RIFF".toByteArray()).putInt(data.capacity() - 8).put("WAVEfmt ".toByteArray())
            .putInt(16).putShort(1).putShort(1).putInt(44100).putInt(88200).putShort(2).putShort(16)
            .put("data".toByteArray()).putInt(data.capacity() - 44)
        file.writeBytes(data.array())
        return PlayItem(token, token, StreamSource.File(file.path), AudioFormat(Codec.Wav, 44100, 16, 1, null),
            ReplayGain(null, null, null, null), Trim(0, null), 1000, 1, null)
    }

    @Test fun short_sounds() {
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        val app = instrumentation.targetContext
        val music = fixture(app, 12)
        val path = (music.source as StreamSource.File).path
        val received = CopyOnWriteArrayList<AudioEvent>()
        val ended = CountDownLatch(1)
        lateinit var backend: ExoAudioBackend
        instrumentation.runOnMainSync {
            backend = ExoAudioBackend(app, startSession = {})
            backend.start { event ->
                received += event
                if (event is AudioEvent.Started) backend.sound(path, .5f)
                if (event is AudioEvent.Ended || event is AudioEvent.Failed) ended.countDown()
            }
            backend.load(music, 0, true)
        }
        try {
            assertTrue(ended.await(15, TimeUnit.SECONDS))
            assertFalse(received.any { it is AudioEvent.Paused || it is AudioEvent.Failed })
            assertEquals(12L, received.filterIsInstance<AudioEvent.Ended>().single().token)
        } finally {
            backend.close()
            instrumentation.waitForIdleSync()
            File(path).delete()
        }
    }

    @Test fun gapless_two_files() {
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        val app = instrumentation.targetContext
        val first = fixture(app, 10)
        val second = fixture(app, 11)
        val received = CopyOnWriteArrayList<AudioEvent>()
        val ended = CountDownLatch(1)
        lateinit var backend: ExoAudioBackend
        instrumentation.runOnMainSync {
            backend = ExoAudioBackend(app, startSession = {})
            backend.start {
                received += it
                if (it is AudioEvent.Ended || it is AudioEvent.Failed) ended.countDown()
            }
            backend.load(first, 0, true)
            backend.preloadNext(second)
            backend.seek(99, 800, 1)
        }
        try {
            assertTrue(ended.await(15, TimeUnit.SECONDS))
            val handoff = received.filterIsInstance<AudioEvent.Advanced>().single()
            assertEquals(10L, handoff.from)
            assertEquals(11L, handoff.to)
            assertTrue(handoff.heardMs in 900..1100)
            assertEquals(11L, received.filterIsInstance<AudioEvent.Ended>().single().token)
        } finally {
            backend.close()
            instrumentation.waitForIdleSync()
            for (item in listOf(first, second)) File((item.source as StreamSource.File).path).delete()
        }
    }
}
