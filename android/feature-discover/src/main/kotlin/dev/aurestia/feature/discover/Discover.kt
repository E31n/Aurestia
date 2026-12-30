package dev.aurestia.feature.discover

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import dev.aurestia.bridge.*
import dev.aurestia.design.*
import kotlinx.coroutines.CancellationException

private val tabs = listOf(RouteKind.Mixes to R.string.disc_mixes, RouteKind.Recent to R.string.disc_recent,
    RouteKind.Stats to R.string.disc_stats, RouteKind.Bookmarks to R.string.disc_bookmarks)

fun registerDiscover(registry: ScreenRegistry) {
    for ((kind, _) in tabs) registry.register(kind) { core, route, open, back ->
        key(route) { Discover(core, route, open, back) }
    }
}

internal fun CoreClient.play(target: PlayTarget) =
    dispatch(Intent.Queue(QueueIntent.Play(target, Start.First, null)))

@Composable
private fun Discover(core: CoreClient, route: Route, open: (Route) -> Unit, back: () -> Unit) {
    val current = tabs.indexOfFirst { it.first == route.kind }
    val library by core.library.collectAsState()
    var recent by rememberSaveable { mutableStateOf(RecentKind.entries.firstOrNull { it.name == route.text } ?: RecentKind.Played) }
    var range by rememberSaveable { mutableStateOf(StatsRange.Week) }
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
        PageHeader(stringResource(tabs[current].second), back) {
            if (route.kind == RouteKind.Mixes) {
                IconButton({ open(RouteKind.Stats.route()) }) {
                    AppIcon("chart-2", stringResource(R.string.disc_stats))
                }
            }
            var expanded by remember { mutableStateOf(false) }
            Box {
                IconButton({ expanded = true }) { AppIcon("menu-dots", stringResource(R.string.disc_more)) }
                DropdownMenu(expanded, { expanded = false }) {
                    for ((kind, label) in tabs) if (kind != route.kind) {
                        DropdownMenuItem({ Text(stringResource(label)) }, {
                            expanded = false
                            open(kind.route())
                        })
                    }
                }
            }
        }
        when (route.kind) {
            RouteKind.Recent -> Dropdown(listOf(stringResource(R.string.disc_added), stringResource(R.string.disc_played),
                stringResource(R.string.disc_today), stringResource(R.string.disc_liked)), recent.ordinal, Modifier.padding(start = 12.dp)) { recent = RecentKind.entries[it] }
            RouteKind.Stats -> StatsRanges(range) { range = it }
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
            data is QueryResult.Stats -> if (data.value.plays == 0 && data.value.listenedMs == 0L) empty()
                else Statistics(core, data.value, range, open)
            data is QueryResult.Bookmarks -> if (data.value.isEmpty()) empty() else Bookmarks(core, data.value)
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
    LazyColumn {
        items(marks, key = { it.id }) { mark ->
            Row(Modifier.fillMaxWidth().heightIn(min = 68.dp).clickable {
                core.bookmarkPlayback.play(mark)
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
