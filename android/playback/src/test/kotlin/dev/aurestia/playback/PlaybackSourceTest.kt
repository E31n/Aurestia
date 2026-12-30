package dev.aurestia.playback

import android.net.Uri
import android.os.Looper
import androidx.media3.common.C
import androidx.media3.common.PlaybackException
import androidx.media3.common.util.UnstableApi
import androidx.media3.datasource.DataSpec
import dev.aurestia.bridge.*
import dev.aurestia.testing.FakeCore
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

    private class Response(
        url: URL,
        val status: Int,
        val location: String? = null,
        val range: String? = if (status == 206) "bytes 2-5/6" else null,
        val length: String? = "4",
    ) : HttpURLConnection(url) {
        override fun connect() = Unit
        override fun usingProxy() = false
        override fun disconnect() = Unit
        override fun getResponseCode() = status
        override fun getInputStream() = byteArrayOf(1, 2, 3, 4).inputStream()
        override fun getHeaderField(name: String?) = when (name) {
            "Location" -> location
            "Content-Range" -> range
            "Content-Length" -> length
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

    @Test fun sequential_stream_seeks_without_requesting_a_range() {
        val sequential = stream.copy(
            supportsRange = false,
            headers = stream.headers + Header("If-Range", Private("old")),
        )
        val requests = mutableListOf<Response>()
        val data = StreamDataSource(sequential) { url ->
            (if (requests.isEmpty()) Response(url, 307, "/audio") else Response(url, 200)).also { requests += it }
        }
        try {
            assertEquals(2L, data.open(spec))
            for (request in requests) {
                assertNull(request.getRequestProperty("Range"))
                assertNull(request.getRequestProperty("If-Range"))
            }
            val bytes = ByteArray(2)
            assertEquals(2, data.read(bytes, 0, bytes.size))
            assertArrayEquals(byteArrayOf(3, 4), bytes)
        } finally {
            data.close()
        }
    }

    @Test fun partial_response_must_match_the_requested_offset_and_body_size() {
        for (range in listOf(null, "bytes 0-3/6", "bytes 2-1/6", "bytes 2-5/5", "bytes 2-4/6")) {
            val data = StreamDataSource(stream) { Response(it, 206, range = range) }
            try {
                val failure = assertThrows(StreamFailure::class.java) { data.open(spec) }
                assertEquals(ErrorCode.MediaUnplayable, failure.problem.code)
            } finally {
                data.close()
            }
        }
    }

    @Test fun chunked_range_does_not_treat_a_truncated_track_as_finished() {
        val data = StreamDataSource(stream) { Response(it, 206, range = "Bytes 2-6/7", length = null) }
        try {
            assertEquals(5L, data.open(spec))
            val bytes = ByteArray(5)
            assertEquals(4, data.read(bytes, 0, bytes.size))
            val failure = assertThrows(StreamFailure::class.java) { data.read(bytes, 0, bytes.size) }
            assertEquals(ErrorCode.Offline, failure.problem.code)
            assertTrue(failure.problem.retryable)
        } finally {
            data.close()
        }
    }

    @Test fun capped_ranges_continue_at_the_next_byte_without_an_early_end() {
        assertCappedRanges(stream, "10", "10", 8L, "bytes=6-9")
    }

    @Test fun wildcard_ranges_use_the_provider_length_to_finish_without_a_probe() {
        assertCappedRanges(stream.copy(contentLength = 10L), "*", "*", 8L, "bytes=6-9")
    }

    @Test fun wildcard_range_can_learn_the_total_from_the_next_response() {
        assertCappedRanges(stream, "*", "10", C.LENGTH_UNSET.toLong(), "bytes=6-")
    }

    private fun assertCappedRanges(
        source: StreamSource.Http,
        firstTotal: String,
        secondTotal: String,
        openLength: Long,
        nextRange: String,
    ) {
        val requests = mutableListOf<Response>()
        val data = StreamDataSource(source) { url ->
            val range = if (requests.isEmpty()) "bytes 2-5/$firstTotal" else "bytes 6-9/$secondTotal"
            Response(url, 206, range = range).also { requests += it }
        }
        try {
            assertEquals(openLength, data.open(spec))
            val bytes = ByteArray(8)
            assertEquals(4, data.read(bytes, 0, 8))
            assertEquals(4, data.read(bytes, 4, 4))
            assertEquals(C.RESULT_END_OF_INPUT, data.read(bytes, 0, 8))
            assertEquals(listOf("bytes=2-", nextRange), requests.map { it.getRequestProperty("Range") })
            assertArrayEquals(byteArrayOf(1, 2, 3, 4, 1, 2, 3, 4), bytes)
        } finally {
            data.close()
        }
    }

    @Test fun wildcard_ranges_continue_until_an_exact_end_of_document_response() {
        val requests = mutableListOf<Response>()
        val data = StreamDataSource(stream) { url ->
            when (requests.size) {
                0 -> Response(url, 206, range = "bytes 2-5/*", length = null)
                1 -> Response(url, 206, range = "bytes 6-9/*")
                else -> Response(url, 416, range = "bytes */10")
            }.also { requests += it }
        }
        try {
            assertEquals(C.LENGTH_UNSET.toLong(), data.open(spec))
            val bytes = ByteArray(8)
            assertEquals(4, data.read(bytes, 0, 8))
            assertEquals(4, data.read(bytes, 4, 4))
            repeat(2) { assertEquals(C.RESULT_END_OF_INPUT, data.read(bytes, 0, 8)) }
            assertEquals(listOf("bytes=2-", "bytes=6-", "bytes=10-"), requests.map { it.getRequestProperty("Range") })
        } finally {
            data.close()
        }
    }

    @Test fun wildcard_ranges_reject_an_invalid_end_of_document_response() {
        for (range in listOf(null, "bytes */7", "bytes 2-5/6")) {
            var requests = 0
            val data = StreamDataSource(stream) { url ->
                if (++requests == 1) Response(url, 206, range = "bytes 2-5/*") else Response(url, 416, range = range)
            }
            try {
                assertEquals(C.LENGTH_UNSET.toLong(), data.open(spec))
                val bytes = ByteArray(4)
                assertEquals(4, data.read(bytes, 0, 4))
                val failure = assertThrows(StreamFailure::class.java) { data.read(bytes, 0, 4) }
                assertEquals(ErrorCode.MediaUnplayable, failure.problem.code)
            } finally {
                data.close()
            }
        }
    }

    @Test fun bounded_wildcard_ranges_stop_at_the_requested_length() {
        val requests = mutableListOf<Response>()
        val data = StreamDataSource(stream) { url ->
            val range = if (requests.isEmpty()) "bytes 2-5/*" else "bytes 6-9/*"
            Response(url, 206, range = range).also { requests += it }
        }
        try {
            assertEquals(6L, data.open(spec.buildUpon().setLength(6).build()))
            val bytes = ByteArray(8)
            assertEquals(4, data.read(bytes, 0, 8))
            assertEquals(2, data.read(bytes, 4, 4))
            assertEquals(C.RESULT_END_OF_INPUT, data.read(bytes, 0, 8))
            assertEquals(listOf("bytes=2-7", "bytes=6-7"), requests.map { it.getRequestProperty("Range") })
        } finally {
            data.close()
        }
    }

    @Test fun capped_ranges_reject_a_changed_document_before_mixing_bytes() {
        var requests = 0
        val data = StreamDataSource(stream) { url ->
            Response(url, 206, range = if (++requests == 1) "bytes 2-5/10" else "bytes 6-9/11")
        }
        try {
            assertEquals(8L, data.open(spec))
            val bytes = ByteArray(8)
            assertEquals(4, data.read(bytes, 0, 8))
            val failure = assertThrows(StreamFailure::class.java) { data.read(bytes, 4, 4) }
            assertEquals(ErrorCode.Offline, failure.problem.code)
            assertTrue(failure.problem.retryable)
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

    @Test fun pause_and_resume_during_initial_buffering_toggle_waiting_for_the_current_token() {
        val main = shadowOf(Looper.getMainLooper())
        val events = mutableListOf<AudioEvent>()
        val backend = ExoAudioBackend(RuntimeEnvironment.getApplication(), startSession = {})
        try {
            backend.start { events += it }
            backend.load(item.copy(source = StreamSource.File("content://music/1")), 0, false)
            backend.play()
            backend.pause()
            backend.play()
            backend.stop()
            main.idle()
            assertEquals(
                listOf(AudioEvent.Waiting(8, true), AudioEvent.Waiting(8, false), AudioEvent.Waiting(8, true)),
                events.filterIsInstance<AudioEvent.Waiting>(),
            )
            assertEquals(listOf(AudioEvent.Paused(8)), events.filterIsInstance<AudioEvent.Paused>())
            assertFalse(backend.player.playWhenReady)
            assertEquals(0, backend.player.mediaItemCount)
        } finally {
            backend.close()
            main.idle()
        }
    }

    @Test fun metadata_arriving_before_load_is_bound_only_to_its_own_track() {
        val main = shadowOf(Looper.getMainLooper())
        val backend = ExoAudioBackend(RuntimeEnvironment.getApplication(), startSession = {})
        val track = FakeCore().tracks.first()
        val local = item.copy(track = track.id, source = StreamSource.File("content://music/1"))
        try {
            backend.metadata(track)
            backend.load(local, 0, false)
            backend.preloadNext(local.copy(track = track.id + 1, token = 9))
            main.idle()
            assertEquals(track.title, backend.player.getMediaItemAt(0).mediaMetadata.title)
            assertNull(backend.player.getMediaItemAt(1).mediaMetadata.title)
        } finally {
            backend.close()
            main.idle()
        }
    }
}
