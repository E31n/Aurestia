package dev.aurestia.feature.library

import dev.aurestia.bridge.*
import kotlinx.coroutines.CancellationException
import kotlinx.serialization.json.*

internal class LibraryModel(val core: CoreClient, val open: (Route) -> Unit) {
    fun go(kind: RouteKind, id: Long? = null, text: String? = null) = open(Route(kind, id, text))

    fun play(target: PlayTarget, start: Start = Start.First, shuffle: Boolean? = null) =
        core.dispatch(Intent.Queue(QueueIntent.Play(target, start,
            shuffle?.let { if (it) ShuffleMode.Tracks else ShuffleMode.Off })))

    fun append(target: PlayTarget) = core.dispatch(Intent.Queue(QueueIntent.Append(target)))
    fun like(target: PlayTarget, on: Boolean = true) = core.dispatch(Intent.Library(LibraryIntent.SetLiked(target, on)))
    fun playlist(intent: PlaylistIntent) = core.dispatch(Intent.Playlist(intent))
    fun download(target: PlayTarget) {
        val raw = core.settings.value.values[SettingKey.DownloadsQuality] as? JsonPrimitive
        val quality = Quality.entries.firstOrNull { it.name.equals(raw?.content, true) } ?: Quality.Original
        core.dispatch(Intent.Download(DownloadIntent.Add(target, quality)))
    }

    suspend fun batch(target: PlayTarget, offset: Int, limit: Int = PAGE): Batch<Track> {
        val q = when (target) {
            PlayTarget.Liked -> Query.Tracks(TrackFilter.Liked, TrackSort(TrackSortKey.Title, false), offset, limit)
            is PlayTarget.List -> Query.Tracks(target.filter, target.sort, offset, limit)
            is PlayTarget.Playlist -> Query.PlaylistItems(target.value, offset, limit)
            is PlayTarget.Folder -> Query.Folder(target.source, target.path, offset, limit)
            else -> error("No track page for this target")
        }
        val page = when (val answer = core.query(q)) {
            is QueryResult.Tracks -> answer.value
            is QueryResult.Folder -> answer.value.tracks
            else -> error("Expected a track page")
        }
        return Batch(page.items, page.total)
    }

    fun swipe(action: Swipe, track: Track) = when (action) {
        Swipe.Queue -> append(track.target())
        Swipe.Like -> like(track.target(), !track.state.liked)
    }

    fun saveRecent(terms: List<String>) {
        val value = buildJsonObject { put("recent", JsonArray(terms.map { JsonPrimitive(it) })) }
        core.dispatch(Intent.Settings(SettingsIntent.Set(SettingKey.Ui("search"), value)))
    }

    fun playLine(hit: LyricHit) {
        val current = core.playback.value
        if (hit.startMs != null && current.track?.id == hit.track.id && current.loopRange != null) {
            core.dispatch(Intent.Playback(PlaybackIntent.SetLoop(null)))
        }
        // Opening the song and seeking are one operation, independent of the screen lifetime.
        play(hit.track.target(), hit.startMs?.let { Start.Bookmark(it) } ?: Start.First)
    }
}

internal fun Track.target() = PlayTarget.Tracks(listOf(id))

internal fun SettingsSlice.swipes() = Swipes(
    (values[SettingKey.Ui("swipeQueue")] as? JsonPrimitive)?.booleanOrNull ?: true,
    (values[SettingKey.Ui("swipeLike")] as? JsonPrimitive)?.booleanOrNull ?: true,
)

internal fun SettingsSlice.recent(): List<String> {
    val saved = values[SettingKey.Ui("search")] as? JsonObject
    return (saved?.get("recent") as? JsonArray)?.mapNotNull { (it as? JsonPrimitive)?.contentOrNull }
        ?.take(10).orEmpty()
}

internal suspend fun <T> attempt(read: suspend () -> T): Result<T> = try {
    Result.success(read())
} catch (cancelled: CancellationException) {
    throw cancelled
} catch (failure: Exception) {
    Result.failure(failure)
}
