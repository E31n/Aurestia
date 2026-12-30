package dev.aurestia.bridge

import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.firstOrNull
import kotlinx.coroutines.flow.takeWhile
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull

/** Owned by the player so leaving Bookmarks while a stream loads cannot lose the selected range. */
class BookmarkPlayback(private val core: CoreClient, private val scope: CoroutineScope) {
    private var pendingLoop: Job? = null

    fun play(mark: Bookmark) {
        pendingLoop?.cancel()
        val previous = core.playback.value
        // Start at the mark on first load. The core seeks in place for the current song,
        // preserving the rest of its queue even if the play ID doesn't change.
        if (previous.track?.id == mark.track && previous.loopRange != null) {
            core.dispatch(Intent.Playback(PlaybackIntent.SetLoop(null)))
        }
        core.dispatch(Intent.Queue(QueueIntent.Play(
            PlayTarget.Tracks(listOf(mark.track)), Start.Bookmark(mark.startMs), null
        )))
        mark.endMs?.let { end ->
            pendingLoop = scope.launch(start = CoroutineStart.UNDISPATCHED) {
                core.loopWhenPlaying(mark.track, previous.play, Span(mark.startMs, end))
            }
        }
    }
}

private suspend fun CoreClient.loopWhenPlaying(track: TrackId, previousPlay: Long, range: Span) {
    val ready = withTimeoutOrNull(8000) {
        // An in-place seek keeps its play ID. A new source can have a duration before
        // loading finishes, and loading clears any loop sent to the backend too early.
        val target = playback.first { it.track?.id == track || it.play != previousPlay }
        playback.takeWhile { it.play == target.play && (it.track == null || it.track?.id == track) }
            .firstOrNull { it.track?.id == track && it.status == PlayStatus.Playing && it.durationMs > 0 }
    } ?: return
    val current = playback.value
    if (current.play == ready.play && current.track?.id == track &&
        current.status == PlayStatus.Playing && range.endMs <= current.durationMs) {
        dispatch(Intent.Playback(PlaybackIntent.SetLoop(range)))
    }
}
