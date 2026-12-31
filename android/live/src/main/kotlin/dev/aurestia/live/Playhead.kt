package dev.aurestia.live

import androidx.compose.runtime.*
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.compose.currentStateAsState
import dev.aurestia.bridge.*

// Read the monotonic clock once per published slice and advance locally with the display clock.
@Composable
fun rememberPlayhead(core: CoreClient, playback: PlaybackSlice, head: Playhead? = null, chosen: Int = 0): State<Int> {
    val latest by rememberUpdatedState(playback)
    val now = remember(core) { mutableLongStateOf(core.monoMs()) }
    val lifecycle by LocalLifecycleOwner.current.lifecycle.currentStateAsState()
    // Display frames can stop for minutes while the service and core clock keep running.
    LaunchedEffect(core, playback.status, playback.atMonoMs, lifecycle) {
        val start = core.monoMs()
        now.longValue = start
        if (playback.status == PlayStatus.Playing && lifecycle == Lifecycle.State.RESUMED) {
            val frame = withFrameNanos { it }
            while (true) withFrameNanos { now.longValue = start + (it - frame) / 1_000_000 }
        }
    }
    return remember(core, head, chosen) { derivedStateOf { head?.at(latest, now.longValue) ?: latest.positionAt(now.longValue) } }
}

val PlayStatus.canPause: Boolean
    get() = this == PlayStatus.Playing || this == PlayStatus.Buffering || this == PlayStatus.Loading

/** The loop end is exclusive. Seeking exactly to B would immediately wrap to A. */
fun PlaybackSlice.seekPosition(ms: Int): Int {
    val loop = loopRange
    if (loop != null && loop.startMs >= 0 && loop.startMs < loop.endMs && loop.endMs <= durationMs) {
        return ms.coerceIn(loop.startMs, loop.endMs - 1)
    }
    return ms.coerceIn(0, durationMs.coerceAtLeast(0))
}

fun CoreClient.seek(playback: PlaybackSlice, ms: Int) {
    val current = this.playback.value
    if (current.play == playback.play) Playhead().letGo(current.seekPosition(ms), this)
}
