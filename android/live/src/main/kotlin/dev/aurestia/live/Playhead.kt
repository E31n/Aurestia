package dev.aurestia.live

import androidx.compose.runtime.*
import dev.aurestia.bridge.*

// Read the monotonic clock once per published slice and advance locally with the display clock.
@Composable
fun rememberPlayhead(core: CoreClient, playback: PlaybackSlice, head: Playhead? = null, chosen: Int = 0): State<Int> {
    val latest by rememberUpdatedState(playback)
    val now = remember(core) { mutableLongStateOf(core.monoMs()) }
    LaunchedEffect(core, playback.status, playback.atMonoMs) {
        val start = core.monoMs()
        now.longValue = start
        if (playback.status == PlayStatus.Playing) {
            val frame = withFrameNanos { it }
            while (true) withFrameNanos { now.longValue = start + (it - frame) / 1_000_000 }
        }
    }
    return remember(core, head, chosen) { derivedStateOf { head?.at(latest, now.longValue) ?: latest.positionAt(now.longValue) } }
}

fun CoreClient.seek(playback: PlaybackSlice, ms: Int) {
    if (this.playback.value.play == playback.play) Playhead().letGo(ms.coerceIn(0, playback.durationMs), this)
}
