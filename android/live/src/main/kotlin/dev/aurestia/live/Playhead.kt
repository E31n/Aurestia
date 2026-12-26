package dev.aurestia.live

import androidx.compose.runtime.*
import dev.aurestia.bridge.*
import java.util.concurrent.atomic.AtomicLong

fun PlaybackSlice.positionAt(now: Long): Int {
    if (status != PlayStatus.Playing) return positionMs
    val at = positionMs + (now - atMonoMs).coerceAtLeast(0) * dsp.speed.toDouble()
    val loop = loopRange
    if (loop != null && loop.startMs < loop.endMs && loop.endMs <= durationMs &&
        positionMs <= loop.endMs && at >= loop.endMs) {
        return loop.startMs + ((at - loop.endMs) % (loop.endMs - loop.startMs)).toInt()
    }
    return at.toInt().coerceAtMost(maxOf(durationMs, positionMs))
}

// A frame clock pauses with its window. Only the draw nodes observing the clock invalidate.
@Composable
fun rememberPlayhead(core: CoreClient, playback: PlaybackSlice): State<Int> {
    val latest by rememberUpdatedState(playback)
    val now = remember(core) { mutableLongStateOf(core.monoMs()) }
    LaunchedEffect(core, playback.status) {
        if (playback.status == PlayStatus.Playing) while (true) withFrameNanos { now.longValue = core.monoMs() }
    }
    return remember(core) { derivedStateOf { latest.positionAt(now.longValue) } }
}

private val sequence = AtomicLong()

fun CoreClient.seek(playback: PlaybackSlice, ms: Int): PlaybackIntent.SeekTo {
    val id = sequence.updateAndGet { maxOf(it, playback.seekSequence) + 1 }
    val request = PlaybackIntent.SeekTo(ms.coerceIn(0, playback.durationMs), playback.play, id)
    dispatch(Intent.Playback(request))
    return request
}
