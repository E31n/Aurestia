package dev.aurestia.playback

import android.content.Context
import android.net.Uri
import android.security.NetworkSecurityPolicy
import androidx.media3.common.C
import androidx.media3.common.MediaItem
import androidx.media3.common.MediaMetadata
import androidx.media3.common.util.UnstableApi
import androidx.media3.datasource.BaseDataSource
import androidx.media3.datasource.DataSource
import androidx.media3.datasource.DataSpec
import androidx.media3.datasource.DefaultDataSource
import androidx.media3.datasource.HttpUtil
import androidx.media3.exoplayer.source.ClippingMediaSource
import androidx.media3.exoplayer.source.LoadEventInfo
import androidx.media3.exoplayer.source.MediaLoadData
import androidx.media3.exoplayer.source.MediaSource
import androidx.media3.exoplayer.source.MediaSourceEventListener
import androidx.media3.exoplayer.source.ProgressiveMediaSource
import androidx.media3.exoplayer.upstream.DefaultLoadErrorHandlingPolicy
import androidx.media3.exoplayer.upstream.LoadErrorHandlingPolicy
import dev.aurestia.bridge.ErrorCode
import dev.aurestia.bridge.PlayItem
import dev.aurestia.bridge.StreamSource
import java.io.File
import java.io.IOException
import java.io.InputStream
import java.net.HttpURLConnection
import java.net.URL

@UnstableApi
internal fun playbackSource(context: Context, item: PlayItem, metadata: MediaMetadata = MediaMetadata.EMPTY): MediaSource {
    val factory: DataSource.Factory
    val uri = when (val stream = item.source) {
        is StreamSource.File -> {
            factory = DefaultDataSource.Factory(context)
            when {
                stream.path.startsWith("content://") || stream.path.startsWith("file://") -> Uri.parse(stream.path)
                else -> Uri.fromFile(File(stream.path))
            }
        }
        is StreamSource.Http -> {
            // Only this item's data source sees the signed URL and credentials. The player,
            // analytics and session see a stable ID, including when metadata is updated.
            factory = DataSource.Factory { StreamDataSource(stream) }
            Uri.parse("https://playback.invalid/${item.token}")
        }
        is StreamSource.Blob -> throw StreamFailure(itemError("unsupported browser stream"))
    }
    val trim = item.trim
    val clip = MediaItem.ClippingConfiguration.Builder().setStartPositionMs(trim.startMs.toLong())
    trim.endMs?.let { clip.setEndPositionMs(it.toLong()) }
    val media = MediaItem.Builder().setMediaId(item.token.toString()).setUri(uri)
        .setClippingConfiguration(clip.build()).setMediaMetadata(metadata).build()
    // Resolve returns audio bytes, including extensionless streams and signed URLs.
    val source = ProgressiveMediaSource.Factory(factory)
        .setLoadErrorHandlingPolicy(StreamRetryPolicy)
        .createMediaSource(media)
    if (trim.startMs == 0 && trim.endMs == null) return source
    return ClippingMediaSource.Builder(source).setClippingConfiguration(media.clippingConfiguration)
        .setAllowUnseekableMedia(true).build()
}

@UnstableApi
private object StreamRetryPolicy : DefaultLoadErrorHandlingPolicy() {
    override fun getRetryDelayMsFor(loadErrorInfo: LoadErrorHandlingPolicy.LoadErrorInfo): Long {
        val failure = loadErrorInfo.exception as? StreamFailure
        // Retrying the same expired credentials or missing file cannot refresh the URL.
        if (failure != null && !failure.problem.retryable) return C.TIME_UNSET
        return super.getRetryDelayMsFor(loadErrorInfo)
    }
}

// ExoPlayer can attribute a source exception to the playing period even when a
// different source was loading. Observe the successor directly, before handoff.
@UnstableApi
internal class PreloadListener(private val failed: (IOException) -> Unit) : MediaSourceEventListener {
    override fun onLoadError(
        windowIndex: Int,
        mediaPeriodId: MediaSource.MediaPeriodId?,
        loadEventInfo: LoadEventInfo,
        mediaLoadData: MediaLoadData,
        error: IOException,
        wasCanceled: Boolean,
    ) {
        if (wasCanceled) failed(error)
    }
}

/** Progressive GETs. Follow redirects explicitly because any provider
 * header, including nonstandard ones, may contain a credential. Use platform TLS and policy. */
@UnstableApi
internal class StreamDataSource(
    private val stream: StreamSource.Http,
    private val connect: (URL) -> HttpURLConnection = { it.openConnection() as HttpURLConnection },
) : BaseDataSource(true) {
    private var connection: HttpURLConnection? = null
    private var input: InputStream? = null
    private var opened: Uri? = null
    private var remaining = C.LENGTH_UNSET.toLong()
    private var continuation: DataSpec? = null
    private var documentSize: Long? = null
    private val bytesLeft get() = when (val pending = continuation?.length) {
        null -> remaining
        C.LENGTH_UNSET.toLong() -> pending
        else -> remaining + pending
    }

    override fun getUri(): Uri? = opened

    override fun getResponseHeaders(): Map<String, List<String>> {
        // Extractors use the MIME hint. Do not expose Set-Cookie or other private headers.
        val type = connection?.getHeaderField("Content-Type")?.substringBefore(';') ?: return emptyMap()
        return mapOf("Content-Type" to listOf(type))
    }

    override fun open(dataSpec: DataSpec): Long = safely {
        transferInitializing(dataSpec)
        openConnection(dataSpec)
        opened = dataSpec.uri
        transferStarted(dataSpec)
        if (dataSpec.length == C.LENGTH_UNSET.toLong()) bytesLeft else dataSpec.length
    }

    private fun openConnection(dataSpec: DataSpec) {
        continuation = null
        var url = URL(stream.url.value)
        var credentials = true
        var redirects = 0
        while (true) {
            if (url.protocol !in listOf("http", "https") || url.host.isEmpty() || url.userInfo != null) {
                denied("invalid stream address")
            }
            if (url.protocol == "http" && !NetworkSecurityPolicy.getInstance().isCleartextTrafficPermitted(url.host)) {
                denied("cleartext HTTP blocked")
            }
            val request = connect(url)
            connection = request
            request.instanceFollowRedirects = false
            request.useCaches = false
            request.connectTimeout = 10000
            request.readTimeout = 15000
            if (credentials) {
                for (header in stream.headers) {
                    if (!header.name.equals("Host", true) && !header.name.equals("Range", true) &&
                        (stream.supportsRange || !header.name.equals("If-Range", true))) {
                        request.addRequestProperty(header.name, header.value.value)
                    }
                }
            }
            request.setRequestProperty("Accept-Encoding", "identity")
            // Transcoding endpoints can reject ranges. For those, skip the prefix of the full response.
            if (stream.supportsRange) {
                HttpUtil.buildRangeRequestHeader(dataSpec.position, dataSpec.length)?.let {
                    request.setRequestProperty("Range", it)
                }
            }
            val status = request.responseCode
            if (status == 301 || status == 302 || status == 303 || status == 307 || status == 308) {
                if (++redirects > 5) denied("too many redirects")
                val location = request.getHeaderField("Location")?.trim()?.takeIf { it.isNotEmpty() }
                    ?: denied("missing redirect address")
                val target = URL(url, location)
                if (url.protocol == "https" && target.protocol != "https") denied("insecure redirect blocked")
                credentials = credentials && url.protocol == target.protocol && url.host.equals(target.host, true) &&
                    url.effectivePort == target.effectivePort
                request.disconnect()
                connection = null
                url = target
                continue
            }
            openResponse(request, status, dataSpec)
            return
        }
    }

    private fun openResponse(request: HttpURLConnection, status: Int, spec: DataSpec) {
        val contentRange = request.getHeaderField("Content-Range")
        if (status == 416) {
            val size = UNSATISFIED_RANGE.matchEntire(contentRange?.trim().orEmpty())?.groupValues?.get(1)?.toLongOrNull()
            if (size != spec.position) throw StreamFailure(httpError(status))
            remaining = 0
            return
        }
        if (status !in 200..299) throw StreamFailure(httpError(status))
        val type = request.getHeaderField("Content-Type")?.substringBefore(';')?.trim()?.lowercase().orEmpty()
        if (type == "text/html") throw StreamFailure(sharedError(ErrorCode.Offline, "server returned a web page"))
        if (type.endsWith("/json") || type.endsWith("+json") || type.endsWith("/xml") || type.endsWith("+xml")) {
            // Subsonic can return an error envelope with HTTP 200. Never feed it
            // to the decoder, log the server body, or read an unbounded response.
            val bytes = ByteArray(8192)
            var size = 0
            request.inputStream.use { body ->
                while (size < bytes.size) {
                    val count = body.read(bytes, size, bytes.size - size)
                    if (count <= 0) break
                    size += count
                }
            }
            throw StreamFailure(serverReplyError(String(bytes, 0, size, Charsets.UTF_8)))
        }
        val skip = if (status == 200) spec.position else 0L
        val declared = request.getHeaderField("Content-Length")?.trim()?.toLongOrNull()
        val length = declared ?: if (status == 200 && stream.supportsRange) stream.contentLength else null
        if (status == 200 && length != null) checkSize(length)
        remaining = when {
            status == 206 -> partialLength(contentRange, spec, declared)
            length == null -> spec.length
            length < skip -> throw StreamFailure(httpError(416))
            spec.length != C.LENGTH_UNSET.toLong() -> minOf(spec.length, length - skip)
            else -> length - skip
        }
        val body = request.inputStream
        input = body
        // A 200 response to a Range request begins at byte zero.
        if (skip > 0) {
            val scratch = ByteArray(8192)
            var pending = skip
            while (pending > 0) {
                if (Thread.currentThread().isInterrupted) throw java.io.InterruptedIOException()
                val n = body.read(scratch, 0, minOf(scratch.size.toLong(), pending).toInt())
                if (n <= 0) throw StreamFailure(httpError(416))
                pending -= n
            }
        }
    }

    private fun checkSize(size: Long) {
        if (documentSize != null && documentSize != size) {
            throw StreamFailure(sharedError(ErrorCode.Offline, "stream length changed"))
        }
        documentSize = size
    }

    // A chunked 206 may have no Content-Length. Its byte interval still promises a precise body size.
    private fun partialLength(header: String?, spec: DataSpec, declared: Long?): Long {
        fun invalid(): Nothing = throw StreamFailure(httpError(416))
        val match = BYTE_RANGE.matchEntire(header?.trim() ?: invalid()) ?: invalid()
        val (start, last, size) = match.destructured
        val position = spec.position
        val end = last.toLongOrNull() ?: invalid()
        if (start.toLongOrNull() != position || end < position || end == Long.MAX_VALUE) invalid()
        if (size != "*") {
            checkSize(size.toLongOrNull() ?: invalid())
        } else if (documentSize == null && stream.supportsRange) {
            stream.contentLength?.let(::checkSize)
        }
        val total = documentSize
        if (total != null && end >= total) invalid()
        val count = end - position + 1
        if (declared != null && declared != count) invalid()
        // Some servers cap each GET. Only continue after the entire advertised interval was read.
        val available = total?.minus(position)
        val wanted = when {
            spec.length == C.LENGTH_UNSET.toLong() -> available
            available == null -> spec.length
            else -> minOf(spec.length, available)
        }
        if (wanted == null) {
            // A wildcard total only describes this interval. Probe the next offset for data or EOF.
            continuation = spec.subrange(count)
            return count
        }
        if (wanted > count) continuation = spec.subrange(count, wanted - count)
        return minOf(count, wanted)
    }

    override fun read(buffer: ByteArray, offset: Int, length: Int): Int {
        if (length == 0) return 0
        if (remaining == 0L) {
            val next = continuation ?: return C.RESULT_END_OF_INPUT
            safely {
                disconnect()
                openConnection(next)
                if (next.length != C.LENGTH_UNSET.toLong() && bytesLeft != next.length) {
                    throw StreamFailure(sharedError(ErrorCode.Offline, "stream length changed"))
                }
            }
            if (remaining == 0L) return C.RESULT_END_OF_INPUT
        }
        val count = if (remaining < 0) length else minOf(length.toLong(), remaining).toInt()
        val n = safely { checkNotNull(input).read(buffer, offset, count) }
        if (n < 0) {
            if (remaining > 0) throw StreamFailure(sharedError(ErrorCode.Offline, "incomplete stream"))
            return C.RESULT_END_OF_INPUT
        }
        if (remaining > 0) remaining -= n
        bytesTransferred(n)
        return n
    }

    private fun disconnect() {
        try {
            input?.close()
        } finally {
            input = null
            connection?.disconnect()
            connection = null
        }
    }

    override fun close() {
        try {
            safely { disconnect() }
        } finally {
            continuation = null
            documentSize = null
            if (opened != null) {
                opened = null
                transferEnded()
            }
        }
    }

    private val URL.effectivePort get() = if (port == -1) defaultPort else port

    private companion object {
        val BYTE_RANGE = Regex("""bytes ([0-9]+)-([0-9]+)/([0-9]+|\*)""", RegexOption.IGNORE_CASE)
        val UNSATISFIED_RANGE = Regex("""bytes \*/([0-9]+)""", RegexOption.IGNORE_CASE)
    }

    private fun denied(reason: String): Nothing = throw StreamFailure(sharedError(ErrorCode.PermissionDenied, reason))

    // Media3 can log loader exceptions before Player.Listener sees them. Discard unsafe causes here.
    private inline fun <T> safely(block: () -> T): T = try {
        block()
    } catch (error: StreamFailure) {
        throw error
    } catch (error: IOException) {
        throw StreamFailure(playbackError(error))
    } catch (_: SecurityException) {
        denied("stream access denied")
    } catch (_: IllegalArgumentException) {
        denied("invalid stream request")
    }
}
