package dev.aurestia.playback

import androidx.media3.common.ParserException
import androidx.media3.common.PlaybackException
import androidx.media3.common.util.UnstableApi
import androidx.media3.datasource.DataSourceException
import androidx.media3.datasource.HttpDataSource
import dev.aurestia.bridge.CoreError
import dev.aurestia.bridge.ErrorCode
import java.io.FileNotFoundException
import java.io.IOException
import java.net.SocketTimeoutException
import javax.net.ssl.SSLException

// Keep exception text, request data, response bodies and local paths out of events and logs.
internal fun sharedError(code: ErrorCode, reason: String): CoreError =
    CoreError(code, "android: $reason", code == ErrorCode.Offline || code == ErrorCode.Timeout ||
        code == ErrorCode.DeviceUnavailable, null)

internal fun itemError(reason: String, code: ErrorCode = ErrorCode.MediaUnplayable) =
    CoreError(code, reason, false, null)

internal fun httpError(status: Int): CoreError {
    val reason = "HTTP $status"
    return when (status) {
        401, 407 -> sharedError(ErrorCode.Unauthorized, reason)
        403 -> sharedError(ErrorCode.PermissionDenied, reason)
        404, 410 -> itemError(reason, ErrorCode.NotFound)
        408 -> sharedError(ErrorCode.Timeout, reason)
        416 -> itemError("HTTP 416 range rejected")
        else -> sharedError(ErrorCode.Offline, reason)
    }
}

// Only classify the numeric code. Never evaluate an XML document or echo server text.
internal fun serverReplyError(body: String): CoreError {
    val code = if (body.contains("subsonic-response")) {
        Regex("""(?:"code"\s*:\s*"?|<error\b[^>]*?\bcode\s*=\s*["'])([0-9]{1,3})\b""")
            .find(body)?.groupValues?.get(1)?.toIntOrNull()
    } else null
    return when (code) {
        in 40..44 -> sharedError(ErrorCode.Unauthorized, "server login rejected")
        50, 60 -> sharedError(ErrorCode.PermissionDenied, "server denied streaming")
        70 -> itemError("server track missing", ErrorCode.NotFound)
        else -> sharedError(ErrorCode.Offline, "server returned an error document")
    }
}

internal class StreamFailure(val problem: CoreError) : IOException(problem.message)

@androidx.annotation.OptIn(UnstableApi::class)
internal fun playbackError(error: Throwable): CoreError {
    val causes = generateSequence(error) { it.cause }.take(12).toList()
    causes.filterIsInstance<StreamFailure>().firstOrNull()?.let { return it.problem }
    causes.filterIsInstance<HttpDataSource.InvalidResponseCodeException>().firstOrNull()?.let {
        return httpError(it.responseCode)
    }
    if (causes.any { it is SSLException || it is java.security.cert.CertificateException }) {
        return sharedError(ErrorCode.PermissionDenied, "TLS verification or handshake failed")
    }
    if (causes.any { it is SocketTimeoutException }) return sharedError(ErrorCode.Timeout, "stream timed out")
    if (causes.any { it is android.system.ErrnoException && it.errno == android.system.OsConstants.ENOSPC }) {
        return sharedError(ErrorCode.StorageFull, "storage full")
    }
    if (causes.any { it is SecurityException || it is android.system.ErrnoException &&
            (it.errno == android.system.OsConstants.EACCES || it.errno == android.system.OsConstants.EPERM) }) {
        return sharedError(ErrorCode.PermissionDenied, "access denied")
    }
    val code = (error as? PlaybackException)?.errorCode ?: (error as? DataSourceException)?.reason
    return when (code) {
        PlaybackException.ERROR_CODE_IO_CLEARTEXT_NOT_PERMITTED ->
            sharedError(ErrorCode.PermissionDenied, "cleartext HTTP blocked")
        PlaybackException.ERROR_CODE_IO_NO_PERMISSION, PlaybackException.ERROR_CODE_PERMISSION_DENIED ->
            sharedError(ErrorCode.PermissionDenied, "media access denied")
        PlaybackException.ERROR_CODE_IO_FILE_NOT_FOUND -> itemError("file not found", ErrorCode.NotFound)
        PlaybackException.ERROR_CODE_IO_NETWORK_CONNECTION_TIMEOUT, PlaybackException.ERROR_CODE_TIMEOUT ->
            sharedError(ErrorCode.Timeout, "playback timed out")
        PlaybackException.ERROR_CODE_IO_NETWORK_CONNECTION_FAILED,
        PlaybackException.ERROR_CODE_IO_BAD_HTTP_STATUS -> sharedError(ErrorCode.Offline, "stream connection failed")
        PlaybackException.ERROR_CODE_AUDIO_TRACK_INIT_FAILED, PlaybackException.ERROR_CODE_AUDIO_TRACK_WRITE_FAILED,
        PlaybackException.ERROR_CODE_AUDIO_TRACK_OFFLOAD_INIT_FAILED, PlaybackException.ERROR_CODE_AUDIO_TRACK_OFFLOAD_WRITE_FAILED ->
            sharedError(ErrorCode.DeviceUnavailable, "audio output failed ($code)")
        PlaybackException.ERROR_CODE_DECODING_RESOURCES_RECLAIMED, PlaybackException.ERROR_CODE_DECODER_QUERY_FAILED,
        PlaybackException.ERROR_CODE_DECODER_INIT_FAILED -> sharedError(ErrorCode.DeviceUnavailable, "decoder unavailable ($code)")
        PlaybackException.ERROR_CODE_DECODING_FAILED, PlaybackException.ERROR_CODE_DECODING_FORMAT_UNSUPPORTED,
        PlaybackException.ERROR_CODE_DECODING_FORMAT_EXCEEDS_CAPABILITIES -> itemError("cannot decode track ($code)")
        PlaybackException.ERROR_CODE_PARSING_CONTAINER_MALFORMED, PlaybackException.ERROR_CODE_PARSING_CONTAINER_UNSUPPORTED,
        PlaybackException.ERROR_CODE_PARSING_MANIFEST_MALFORMED, PlaybackException.ERROR_CODE_PARSING_MANIFEST_UNSUPPORTED,
        PlaybackException.ERROR_CODE_IO_READ_POSITION_OUT_OF_RANGE -> itemError("invalid or unsupported media ($code)")
        PlaybackException.ERROR_CODE_IO_INVALID_HTTP_CONTENT_TYPE -> sharedError(ErrorCode.Offline, "unexpected stream response")
        else -> when {
            causes.any { it is ParserException || it is java.io.EOFException } -> itemError("invalid media")
            causes.any { it is FileNotFoundException } -> itemError("file not found", ErrorCode.NotFound)
            causes.any { it is IOException } -> sharedError(ErrorCode.Offline, "media read failed")
            else -> sharedError(ErrorCode.DeviceUnavailable, "player failed" + (code?.let { " ($it)" } ?: ""))
        }
    }
}
