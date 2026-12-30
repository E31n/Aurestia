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

    // Only the test APK permits a cleartext loopback connection. Exercise
    // Media3's complete stream -> extractor -> PCM -> playback event path.
    @Test fun authenticated_extensionless_stream_reaches_the_output() {
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        val app = instrumentation.targetContext
        val template = fixture(app, 42)
        val file = File((template.source as StreamSource.File).path)
        val bytes = try { file.readBytes() } finally { file.delete() }
        val loopback = java.net.InetAddress.getByName("127.0.0.1")
        java.net.ServerSocket(0, 1, loopback).use { server ->
            server.soTimeout = 12000
            val served = java.util.concurrent.FutureTask {
                server.accept().use { client ->
                    client.soTimeout = 5000
                    val reader = client.getInputStream().bufferedReader()
                    val request = generateSequence { reader.readLine() }.takeWhile { it.isNotBlank() }.toList()
                    val authorized = request.any { it.equals("Authorization: Bearer test-only", true) }
                    val response = if (authorized) {
                        "HTTP/1.1 200 OK\r\nContent-Type: audio/wav\r\nContent-Length: ${bytes.size}\r\nConnection: close\r\n\r\n"
                    } else "HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\n\r\n"
                    client.getOutputStream().use { out ->
                        out.write(response.toByteArray())
                        if (authorized) out.write(bytes)
                    }
                    authorized
                }
            }
            Thread(served, "fixture-server").start()
            val stream = StreamSource.Http(Private("http://127.0.0.1:${server.localPort}/stream"),
                listOf(Header("Authorization", Private("Bearer test-only"))), false, bytes.size.toLong(), null, template.format)
            val received = CopyOnWriteArrayList<AudioEvent>()
            val ended = CountDownLatch(1)
            lateinit var backend: ExoAudioBackend
            instrumentation.runOnMainSync {
                backend = ExoAudioBackend(app, startSession = {})
                backend.start {
                    received += it
                    if (it is AudioEvent.Failed || it is AudioEvent.Ended) ended.countDown()
                }
                backend.load(template.copy(source = stream), 0, true)
            }
            try {
                assertTrue(ended.await(15, TimeUnit.SECONDS))
                assertTrue(received.filterIsInstance<AudioEvent.Failed>().toString(), received.none { it is AudioEvent.Failed })
                assertTrue(served.get(2, TimeUnit.SECONDS))
                assertTrue(received.any { it is AudioEvent.Started })
                assertEquals(42L, received.filterIsInstance<AudioEvent.Ended>().single().token)
            } finally {
                backend.close()
                instrumentation.waitForIdleSync()
            }
        }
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
            backend.preloadNext(null)
            backend.preloadNext(second)
            backend.seek(99, 800, 1)
        }
        try {
            assertTrue(ended.await(15, TimeUnit.SECONDS))
            val handoff = received.filterIsInstance<AudioEvent.Advanced>().single()
            assertEquals(10L, handoff.from)
            assertEquals(11L, handoff.to)
            assertTrue(handoff.heardMs in 900..1100)
            assertEquals(listOf(10L, 11L), received.filterIsInstance<AudioEvent.Loaded>().map { it.token })
            assertEquals(listOf(10L, 11L), received.filterIsInstance<AudioEvent.Started>().map { it.token })
            assertEquals(11L, received.filterIsInstance<AudioEvent.Ended>().single().token)
        } finally {
            backend.close()
            instrumentation.waitForIdleSync()
            for (item in listOf(first, second)) File((item.source as StreamSource.File).path).delete()
        }
    }

    @Test fun rapid_switch_ignores_old_seeks_and_counts_only_the_unskipped_audio() {
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        val app = instrumentation.targetContext
        val first = fixture(app, 31)
        val second = fixture(app, 32)
        val received = CopyOnWriteArrayList<AudioEvent>()
        val ended = CountDownLatch(1)
        lateinit var backend: ExoAudioBackend
        instrumentation.runOnMainSync {
            backend = ExoAudioBackend(app, startSession = {})
            backend.start { event ->
                received += event
                if (event is AudioEvent.Loaded && event.token == second.token) {
                    backend.seek(second.token, 600, 2)
                    backend.seek(first.token, 900, 3)
                    backend.seek(second.token, 0, 1)
                    backend.play()
                }
                if (event is AudioEvent.Failed || event is AudioEvent.Ended) ended.countDown()
            }
            backend.load(first, 0, false)
            backend.load(second, 0, false)
        }
        try {
            assertTrue(ended.await(15, TimeUnit.SECONDS))
            assertTrue(received.none { it is AudioEvent.Failed || it is AudioEvent.Advanced })
            val positions = received.filterIsInstance<AudioEvent.Position>()
            val seek = positions.first { it.seq == 2 }
            assertEquals(second.token, seek.token)
            assertEquals(600, seek.ms)
            assertEquals(0, seek.heardMs)
            assertTrue(positions.none { it.seq == 1 || it.seq == 3 })
            val finish = received.filterIsInstance<AudioEvent.Ended>().single()
            assertEquals(second.token, finish.token)
            assertTrue(finish.heardMs in 300..500)
        } finally {
            backend.close()
            instrumentation.waitForIdleSync()
            for (item in listOf(first, second)) File((item.source as StreamSource.File).path).delete()
        }
    }

    @Test fun failed_preload_and_repeated_play_leave_current_file_running() {
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        val app = instrumentation.targetContext
        val current = fixture(app, 21)
        val bad = current.copy(token = 22, source = StreamSource.Blob("browser-only"))
        val received = CopyOnWriteArrayList<AudioEvent>()
        val ended = CountDownLatch(1)
        var starts = 0
        lateinit var backend: ExoAudioBackend
        instrumentation.runOnMainSync {
            backend = ExoAudioBackend(app, startSession = { starts++ })
            backend.start {
                received += it
                if (it is AudioEvent.Ended || it is AudioEvent.Failed && it.token == current.token) ended.countDown()
            }
            backend.load(current, 0, true)
            backend.play()
            backend.preloadNext(bad)
        }
        try {
            assertTrue(ended.await(15, TimeUnit.SECONDS))
            assertEquals(1, starts)
            assertEquals(bad.token, received.filterIsInstance<AudioEvent.Failed>().single().token)
            assertEquals(current.token, received.filterIsInstance<AudioEvent.Ended>().single().token)
        } finally {
            backend.close()
            instrumentation.waitForIdleSync()
            File((current.source as StreamSource.File).path).delete()
        }
    }
}
