package dev.aurestia.aurestia

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.*
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.aurestia.bridge.*
import dev.aurestia.design.*
import kotlinx.coroutines.CancellationException

private val newest = TrackSort(TrackSortKey.Added, descending = true)
private data class RecentMusic(val albums: List<Album>, val tracks: List<Track>)

@Composable
internal fun LobbyMusic(core: CoreClient, open: (Route) -> Unit, showShortcuts: () -> Unit) {
    val library by core.library.collectAsStateWithLifecycle()
    val sources by core.sources.collectAsStateWithLifecycle()
    val active = sources.sources.count { it.config.enabled }
    val c = Tokens.colors
    var retry by remember { mutableIntStateOf(0) }
    var music by remember(core) { mutableStateOf<RecentMusic?>(null) }
    var failed by remember(core) { mutableStateOf(false) }
    LaunchedEffect(core, library.revision, retry) {
        failed = false
        if (library.tracks == 0) {
            music = null
            return@LaunchedEffect
        }
        try {
            val albums = core.query(Query.Albums(AlbumFilter.All, AlbumSort(AlbumSortKey.Added, true), 0, 12))
            val tracks = core.query(Query.Tracks(TrackFilter.All, newest, 0, 12))
            music = RecentMusic((albums as QueryResult.Albums).value.items, (tracks as QueryResult.Tracks).value.items)
        } catch (e: CancellationException) {
            throw e
        } catch (_: Exception) {
            failed = true
        }
    }
    val recent = music
    LazyColumn(Modifier.fillMaxSize().background(Brush.verticalGradient(
        0f to c.accentSoft.copy(alpha = .38f), .40f to c.background,
    )), contentPadding = PaddingValues(bottom = 12.dp)) {
        item {
            Row(Modifier.fillMaxWidth().padding(start = 18.dp, end = 10.dp, top = 8.dp),
                verticalAlignment = Alignment.CenterVertically) {
                AppIcon("aurestia-star", modifier = Modifier.size(34.dp), tint = c.accent)
                Text(stringResource(R.string.app_name), Modifier.weight(1f).padding(start = 8.dp),
                    style = Tokens.type.headlineLarge, maxLines = 1, overflow = TextOverflow.Ellipsis)
                IconButton(showShortcuts) { AppIcon("widget-5", stringResource(R.string.lobby_options)) }
                IconButton({ open(RouteKind.Sources.route()) }) { AppIcon("server", stringResource(R.string.shell_nav_sources)) }
                IconButton({ open(RouteKind.Settings.route()) }) { AppIcon("settings", stringResource(R.string.shell_page_settings)) }
            }
            Text(stringResource(R.string.lobby_music_counts,
                pluralStringResource(R.plurals.lobby_music_sources, active, active),
                pluralStringResource(R.plurals.lobby_music_albums, library.albums, library.albums),
                pluralStringResource(R.plurals.lobby_music_count, library.tracks, library.tracks)),
                Modifier.padding(horizontal = 21.dp, vertical = 6.dp), color = c.inkMuted, style = Tokens.type.bodyMedium)
        }
        if (library.tracks == 0) {
            item {
                EmptyState(stringResource(R.string.lobby_music_empty), stringResource(R.string.lobby_music_empty_help)) {
                    Button({ open(RouteKind.Sources.route()) }) { Text(stringResource(R.string.shell_nav_sources)) }
                }
            }
        } else if (failed) {
            item {
                Column(Modifier.padding(20.dp)) {
                    Text(stringResource(R.string.lobby_music_error))
                    TextButton({ retry++ }) { Text(stringResource(R.string.lobby_music_retry)) }
                }
            }
        } else if (recent == null) {
            item { LinearProgressIndicator(Modifier.fillMaxWidth().padding(20.dp)) }
        } else {
            if (recent.albums.isNotEmpty()) {
                item {
                    LobbyHeading(R.string.lobby_music_added) { open(RouteKind.Albums.route()) }
                    LazyRow(contentPadding = PaddingValues(horizontal = 21.dp),
                        horizontalArrangement = Arrangement.spacedBy(13.dp)) {
                        items(recent.albums, key = { it.id }) { album ->
                            CoverCard(core, album.cover, album.title, album.artist?.name.orEmpty(), Modifier.width(141.dp)) {
                                open(RouteKind.Album.route(album.id))
                            }
                        }
                    }
                }
            }
            item { LobbyHeading(R.string.lobby_music_tracks) { open(RouteKind.Tracks.route(text = "newest")) } }
            items(recent.tracks, key = { it.id }) { song ->
                LobbyTrack(core, song)
            }
        }
    }
}

@Composable
private fun LobbyHeading(label: Int, more: () -> Unit) {
    Row(Modifier.fillMaxWidth().padding(start = 21.dp, end = 10.dp, top = 10.dp),
        verticalAlignment = Alignment.CenterVertically) {
        Text(stringResource(label), Modifier.weight(1f).semantics { heading() }, style = Tokens.type.titleLarge)
        TextButton(more) {
            Text(stringResource(R.string.lobby_music_all))
            AppIcon("alt-arrow-right", modifier = Modifier.size(16.dp))
        }
    }
}

@Composable
private fun LobbyTrack(core: CoreClient, song: Track) {
    val playback by core.playback.collectAsStateWithLifecycle()
    val current = playback.track?.id == song.id
    val c = Tokens.colors
    Row(Modifier.padding(horizontal = 12.dp).fillMaxWidth().heightIn(min = 64.dp).clip(Tokens.shapes.large)
        .then(if (current) Modifier.background(c.selection) else Modifier)
        .semantics { selected = current }
        .clickable(role = Role.Button) {
            val target = PlayTarget.List(TrackFilter.All, newest)
            core.dispatch(Intent.Queue(QueueIntent.Play(target, Start.Song(song.id), null)))
        }.padding(horizontal = 10.dp, vertical = 7.dp),
        horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
        Cover(core, song.cover, Modifier.size(48.dp))
        Column(Modifier.weight(1f)) {
            Text(song.title, style = Tokens.type.titleMedium, color = if (current) c.accent else c.ink,
                maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(song.artists.joinToString { it.name }, style = Tokens.type.bodySmall, color = c.inkMuted,
                maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
        if (current && playback.status == PlayStatus.Playing) {
            AppIcon("soundwave", modifier = Modifier.size(18.dp), tint = c.accent)
        }
        Text(trackTime(song.durationMs), style = Tokens.type.labelMedium, color = c.inkMuted)
    }
}
