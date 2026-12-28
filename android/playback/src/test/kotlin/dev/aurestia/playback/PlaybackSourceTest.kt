package dev.aurestia.playback

import android.net.Uri
import android.os.Looper
import androidx.media3.common.C
import androidx.media3.common.PlaybackException
import androidx.media3.common.util.UnstableApi
import androidx.media3.datasource.DataSpec
import dev.aurestia.bridge.*
import java.net.HttpURLConnection
import java.net.URL
import javax.net.ssl.SSLHandshakeException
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
class PlaybackSourceTest {
    private val format = AudioFormat(Codec.Wav, 44100, 16, 2, null)
    private val stream = StreamSource.Http(
        Private("https://music.invalid/stream?key=secret"),
        listOf(Header("Authorization", Private("secret")), Header("X-Api-Key", Private("secret"))),
        true, null, null, format,
    )
    private val item = PlayItem(8, 1, stream, format, ReplayGain(null, null, null, null), Trim(0, null), 1000, null, null)
    private val spec = DataSpec.Builder().setUri("https://playback.invalid/8").setPosition(2).build()

    private class Response(url: URL, val status: Int, val location: String? = null) : HttpURLConnection(url) {
        override fun connect() = Unit
        override fun usingProxy() = false
        override fun disconnect() = Unit
        override fun getResponseCode() = status
        override fun getInputStream() = byteArrayOf(1, 2, 3, 4).inputStream()
        override fun getHeaderField(name: String?) = when (name) {
            "Location" -> location
            "Content-Range" -> if (status == 206) "bytes 2-5/6" else null
            "Content-Length" -> "4"
            else -> null
        }
    }

    @Test fun progressive_source_keeps_credentials_out_of_the_timeline_and_preserves_trim() {
        val source = playbackSource(RuntimeEnvironment.getApplication(), item.copy(trim = Trim(100, 900)))
        val media = source.mediaItem
        assertEquals("8", media.mediaId)
        assertEquals(100L, media.clippingConfiguration.startPositionMs)
        assertEquals(900L, media.clippingConfiguration.endPositionMs)
        assertFalse(media.localConfiguration!!.uri.toString().contains("secret"))
        val local = playbackSource(RuntimeEnvironment.getApplication(), item.copy(source = StreamSource.File("content://music/1")))
        assertEquals(Uri.parse("content://music/1"), local.mediaItem.localConfiguration!!.uri)
    }

    @Test fun range_survives_redirects_but_credentials_never_cross_origins() {
        val requests = mutableListOf<Response>()
        val data = StreamDataSource(stream) { url ->
            when (requests.size) {
                0 -> Response(url, 307, "/same")
                1 -> Response(url, 302, "https://cdn.invalid/file")
                else -> Response(url, 206)
            }.also { requests += it }
        }
        try {
            assertEquals(4L, data.open(spec))
            assertEquals(3, requests.size)
            assertTrue(requests.none { it.instanceFollowRedirects })
            assertTrue(requests.all { it.getRequestProperty("Range") == "bytes=2-" })
            for (header in stream.headers) {
                assertEquals("secret", requests[1].getRequestProperty(header.name))
                assertNull(requests.last().getRequestProperty(header.name))
            }
            val bytes = ByteArray(4)
            assertEquals(4, data.read(bytes, 0, bytes.size))
            assertEquals(C.RESULT_END_OF_INPUT, data.read(bytes, 0, bytes.size))
        } finally {
            data.close()
        }
    }

    @Test fun server_ignoring_range_still_starts_at_requested_byte() {
        val data = StreamDataSource(stream) { Response(it, 200) }
        try {
            assertEquals(2L, data.open(spec))
            val bytes = ByteArray(4)
            assertEquals(2, data.read(bytes, 0, bytes.size))
            assertArrayEquals(byteArrayOf(3, 4, 0, 0), bytes)
        } finally {
            data.close()
        }
    }

    @Test fun successful_http_responses_can_contain_server_errors() {
        val json = """{"subsonic-response":{"status":"failed","error":{"code":40,"message":"private"}}}"""
        val xml = """<subsonic-response status="failed"><error code="50"/></subsonic-response>"""
        assertEquals(ErrorCode.Unauthorized, serverReplyError(json).code)
        assertFalse(serverReplyError(json).message.contains("private"))
        assertEquals(ErrorCode.PermissionDenied, serverReplyError(xml).code)
        assertEquals(ErrorCode.NotFound, serverReplyError(xml.replace("50", "70")).code)
        assertEquals(ErrorCode.Offline, serverReplyError("{}").code)
    }

    @Test fun errors_keep_only_safe_status_and_category() {
        fun failure(response: (URL) -> HttpURLConnection): CoreError {
            val data = StreamDataSource(stream, response)
            try {
                val cause = assertThrows(java.io.IOException::class.java) { data.open(spec) }
                assertFalse(cause.stackTraceToString().contains("secret"))
                val error = playbackError(PlaybackException("secret", cause, PlaybackException.ERROR_CODE_IO_UNSPECIFIED))
                assertFalse(error.message.contains("secret"))
                return error
            } finally {
                data.close()
            }
        }
        for ((status, code) in listOf(401 to ErrorCode.Unauthorized, 403 to ErrorCode.PermissionDenied,
            404 to ErrorCode.NotFound, 503 to ErrorCode.Offline)) {
            val error = failure { Response(it, status) }
            assertEquals(code, error.code)
            assertTrue(error.message.contains(status.toString()))
            if (status != 404) assertTrue(error.message.startsWith("android:"))
        }
        assertEquals(ErrorCode.PermissionDenied, failure { Response(it, 302, "http://music.invalid/") }.code)
        assertEquals(ErrorCode.PermissionDenied, failure { throw SSLHandshakeException("secret") }.code)
        assertEquals(ErrorCode.Timeout, failure { throw java.net.SocketTimeoutException("secret") }.code)
        fun mapped(code: Int) = playbackError(PlaybackException("secret", null, code)).code
        assertEquals(ErrorCode.DeviceUnavailable, mapped(PlaybackException.ERROR_CODE_AUDIO_TRACK_INIT_FAILED))
        assertEquals(ErrorCode.PermissionDenied, mapped(PlaybackException.ERROR_CODE_IO_NO_PERMISSION))
        assertEquals(ErrorCode.NotFound, mapped(PlaybackException.ERROR_CODE_IO_FILE_NOT_FOUND))
        assertEquals(ErrorCode.MediaUnplayable, mapped(PlaybackException.ERROR_CODE_DECODING_FAILED))
    }

    @Test fun service_failure_is_retryable_and_never_a_bad_track() {
        val main = shadowOf(Looper.getMainLooper())
        val events = mutableListOf<AudioEvent>()
        val backend = ExoAudioBackend(RuntimeEnvironment.getApplication(), startSession = { error("secret") })
        try {
            backend.start { events += it }
            backend.load(item, 0, true)
            main.idle()
            val failed = events.filterIsInstance<AudioEvent.Failed>().single()
            assertEquals(item.token, failed.token)
            assertEquals(ErrorCode.DeviceUnavailable, failed.error.code)
            assertTrue(failed.error.retryable)
            assertTrue(failed.error.message.startsWith("android:"))
            assertFalse(failed.error.message.contains("secret"))
            assertFalse(backend.player.playWhenReady)
        } finally {
            backend.close()
            main.idle()
        }
    }
}
