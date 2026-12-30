package dev.aurestia.feature.discover

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.aurestia.bridge.*
import dev.aurestia.design.*
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.firstOrNull
import kotlinx.coroutines.flow.takeWhile
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull

private val tabs = listOf(RouteKind.Mixes to R.string.disc_mixes, RouteKind.Recent to R.string.disc_recent,
    RouteKind.Stats to R.string.disc_stats, RouteKind.Bookmarks to R.string.disc_bookmarks)

fun registerDiscover(registry: ScreenRegistry) {
    for ((kind, _) in tabs) registry.register(kind) { core, route, open, back ->
        key(route) { Discover(core, route, open, back) }
    }
}

private fun CoreClient.play(target: PlayTarget) =
    dispatch(Intent.Queue(QueueIntent.Play(target, Start.First, null)))

@Composable
private fun Discover(core: CoreClient, route: Route, open: (Route) -> Unit, back: () -> Unit) {
    val current = tabs.indexOfFirst { it.first == route.kind }
    val library by core.library.collectAsState()
    var recent by rememberSaveable { mutableStateOf(RecentKind.entries.firstOrNull { it.name == route.text } ?: RecentKind.Played) }
    var range by rememberSaveable { mutableStateOf(StatsRange.Month) }
    var retry by remember { mutableIntStateOf(0) }
    val query = when (route.kind) {
        RouteKind.Mixes -> Query.Mixes
        RouteKind.Recent -> Query.Recent(recent, 200)
        RouteKind.Stats -> Query.Stats(range)
        else -> Query.Bookmarks(route.id)
    }
    var answer by remember(query, retry) { mutableStateOf<QueryResult?>(null) }
    var failed by remember(query, retry) { mutableStateOf(false) }
    LaunchedEffect(query, retry, library.revision) {
        try {
            answer = core.query(query)
            failed = false
        } catch (cancelled: CancellationException) { throw cancelled }
        catch (_: Exception) { failed = true }
    }
    Column {
        PageHeader(stringResource(tabs[current].second), back)
        Segmented(tabs.map { stringResource(it.second) }, current, Modifier.padding(horizontal = 12.dp)) {
            if (it != current) open(tabs[it].first.route())
        }
        when (route.kind) {
            RouteKind.Recent -> Dropdown(listOf(stringResource(R.string.disc_added), stringResource(R.string.disc_played),
                stringResource(R.string.disc_today), stringResource(R.string.disc_liked)), recent.ordinal, Modifier.padding(start = 12.dp)) { recent = RecentKind.entries[it] }
            RouteKind.Stats -> Dropdown(listOf(stringResource(R.string.disc_week), stringResource(R.string.disc_month),
                stringResource(R.string.disc_year), stringResource(R.string.disc_all)), range.ordinal,
                Modifier.padding(start = 12.dp)) { range = StatsRange.entries[it] }
            RouteKind.Bookmarks -> {
                val player by core.playback.collectAsState()
                val label = stringResource(R.string.disc_default)
                player.track?.takeIf { route.id == null || route.id == it.id }?.let { track ->
                    TextButton({
                        val currentPlay = core.playback.value
                        if (currentPlay.track?.id == track.id) {
                            core.dispatch(Intent.Library(LibraryIntent.AddBookmark(track.id,
                                currentPlay.positionAt(core.monoMs()), null, track.title.ifBlank { label }, "")))
                        }
                    }, Modifier.padding(start = 12.dp)) { Text(stringResource(R.string.disc_save)) }
                }
            }
            else -> Unit
        }
        val data = answer
        val empty: @Composable () -> Unit = {
            EmptyState(stringResource(if (route.kind == RouteKind.Bookmarks) R.string.disc_empty_bookmarks else R.string.disc_empty)) {
                Button({ open(RouteKind.Search.route()) }) { Text(stringResource(R.string.disc_pick)) }
            }
        }
        when {
            failed -> EmptyState(stringResource(R.string.disc_error)) {
                Button({ retry++ }) { Text(stringResource(R.string.disc_retry)) }
            }
            data == null -> LinearProgressIndicator()
            data is QueryResult.Mixes -> if (data.value.isEmpty()) empty() else Mixes(core, data.value)
            data is QueryResult.Recent -> if (data.value.isEmpty()) empty() else Recent(core, data.value, open)
            data is QueryResult.Stats -> if (data.value.plays == 0) empty() else Statistics(core, data.value, open)
            data is QueryResult.Bookmarks -> if (data.value.isEmpty()) empty() else Bookmarks(core, data.value)
        }
    }
}

@Composable
private fun Mixes(core: CoreClient, mixes: List<MixCard>) {
    LazyColumn(contentPadding = PaddingValues(20.dp), verticalArrangement = Arrangement.spacedBy(20.dp)) {
        items(mixes) { mix ->
            val title = when (mix.kind) {
                MixKind.ForYou -> R.string.disc_for_you
                MixKind.ForgottenFavorites -> R.string.disc_forgotten
                MixKind.MostPlayed -> R.string.disc_most
                MixKind.OnThisDay -> R.string.disc_today
                MixKind.RecentlyAdded -> R.string.disc_added
                is MixKind.SongRadio -> R.string.disc_radio
                is MixKind.VibeRadio -> R.string.disc_vibe
            }
            Row(Modifier.fillMaxWidth().clickable { core.play(PlayTarget.Mix(mix.kind)) },
                verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(16.dp)) {
                if (mix.covers.size < 4) Cover(core, mix.covers.firstOrNull(), Modifier.size(100.dp))
                else Column {
                    repeat(2) { row -> Row {
                        repeat(2) { col -> Cover(core, mix.covers[row * 2 + col], Modifier.size(50.dp)) }
                    } }
                }
                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    Text(stringResource(title), style = Tokens.type.titleLarge)
                    val because = mix.because
                    if (because != null) {
                        Text(stringResource(R.string.disc_because, because), color = Tokens.colors.inkMuted)
                    } else if (mix.kind == MixKind.ForYou) {
                        Text(stringResource(R.string.disc_for_you_why), color = Tokens.colors.inkMuted)
                    }
                    Text(stringResource(R.string.disc_songs, mix.count), color = Tokens.colors.inkMuted)
                }
                AppIcon("play", stringResource(R.string.disc_play), tint = Tokens.colors.accent)
            }
        }
    }
}

@Composable
private fun Recent(core: CoreClient, recent: List<RecentItem>, open: (Route) -> Unit) {
    LazyColumn {
        items(recent) { item ->
            val song = item.track
            val album = item.album
            if (song != null) TrackRow(core, song, { core.play(PlayTarget.Tracks(listOf(song.id))) })
            else if (album != null) Row(Modifier.fillMaxWidth().clickable { open(RouteKind.Album.route(album.id)) }
                .padding(horizontal = 20.dp, vertical = 8.dp), verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                Cover(core, album.cover, Modifier.size(52.dp))
                Text(album.title)
            }
        }
    }
}

@Composable
private fun Bookmarks(core: CoreClient, marks: List<Bookmark>) {
    val scope = rememberCoroutineScope()
    var pendingLoop by remember { mutableStateOf<Job?>(null) }
    LazyColumn {
        items(marks, key = { it.id }) { mark ->
            Row(Modifier.fillMaxWidth().heightIn(min = 68.dp).clickable {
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
                    pendingLoop = scope.launch {
                        core.loopWhenPlaying(mark.track, previous.play, Span(mark.startMs, end))
                    }
                }
            }.padding(horizontal = 20.dp), verticalAlignment = Alignment.CenterVertically) {
                Column(Modifier.weight(1f)) {
                    Text(mark.label.ifBlank { stringResource(R.string.disc_default) }, style = Tokens.type.titleMedium)
                    Text(trackTime(mark.startMs) + " " + mark.note, color = Tokens.colors.inkMuted)
                }
                IconButton({ core.dispatch(Intent.Library(LibraryIntent.RemoveBookmark(mark.id))) }) {
                    AppIcon("trash-bin-trash", stringResource(R.string.disc_delete))
                }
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

@Composable
private fun Statistics(core: CoreClient, stats: StatsReport, open: (Route) -> Unit) {
    LazyColumn(contentPadding = PaddingValues(20.dp)) {
        item {
            val counts = stats.totals()
            val totals = stringResource(R.string.disc_summary, counts.plays, counts.minutes)
            val streak = stringResource(R.string.disc_streak, counts.streak, counts.discovered)
            Text(totals, style = Tokens.type.titleLarge)
            Text(streak, color = Tokens.colors.inkMuted)
            ShareTotals(totals, streak)
            if (stats.byDay.isNotEmpty()) Bars(R.string.disc_days, stats.byDay.map { it.listenedMs })
            if (stats.byHour.isNotEmpty()) Bars(R.string.disc_hours, stats.byHour)
        }
        val groups = listOf(Triple(R.string.disc_tracks, RouteKind.Tracks, stats.topTracks),
            Triple(R.string.disc_artists, RouteKind.Artist, stats.topArtists),
            Triple(R.string.disc_albums, RouteKind.Album, stats.topAlbums))
        for ((label, kind, ranked) in groups) {
            if (ranked.isNotEmpty()) item { Text(stringResource(label), Modifier.padding(vertical = 12.dp), style = Tokens.type.titleLarge) }
            items(ranked) { entry ->
                Row(Modifier.fillMaxWidth().heightIn(min = 60.dp).clickable {
                    if (kind == RouteKind.Tracks) core.play(PlayTarget.Tracks(listOf(entry.id))) else open(kind.route(entry.id))
                }, verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    Cover(core, entry.cover, Modifier.size(48.dp))
                    Text(entry.name, Modifier.weight(1f), maxLines = 2, overflow = TextOverflow.Ellipsis)
                    Text(stringResource(R.string.disc_plays, entry.plays), color = Tokens.colors.inkMuted)
                }
            }
        }
    }
}

@Composable
private fun Bars(label: Int, values: List<Long>) {
    val title = stringResource(label)
    val color = Tokens.colors.accent
    val peak = values.maxOrNull()?.coerceAtLeast(1) ?: 1
    Text(title, Modifier.padding(vertical = 8.dp))
    Canvas(Modifier.fillMaxWidth().height(76.dp).semantics { contentDescription = title }) {
        val width = size.width / values.size
        values.forEachIndexed { i, amount ->
            val height = size.height * amount / peak
            drawRect(color, Offset(i * width, size.height - height), Size(width * .8f, height))
        }
    }
}
