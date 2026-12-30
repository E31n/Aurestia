package dev.aurestia.feature.library

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.rememberLazyGridState
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.aurestia.bridge.*
import dev.aurestia.design.*
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.collectLatest

fun registerLibrary(registry: ScreenRegistry) {
    for (kind in listOf(RouteKind.Tracks, RouteKind.Albums, RouteKind.Album, RouteKind.Artists,
        RouteKind.Artist, RouteKind.Playlists, RouteKind.Playlist, RouteKind.Folders, RouteKind.Search, RouteKind.Downloads)) {
        registry.register(kind) { core, route, open, back ->
            key(route) { LibraryPage(LibraryModel(core, open), route, back) }
        }
    }
}

@Composable
private fun LibraryPage(model: LibraryModel, route: Route, back: () -> Unit) {
    val parent = when (route.kind) {
        RouteKind.Album -> RouteKind.Albums
        RouteKind.Artist -> RouteKind.Artists
        RouteKind.Playlist -> RouteKind.Playlists
        else -> null
    }
    val id = route.id
    BoxWithConstraints(Modifier.fillMaxSize()) {
        if (maxWidth >= 840.dp && parent != null) {
            Row {
                Box(Modifier.weight(.42f)) { Browse(model, parent, back) }
                Box(Modifier.weight(.58f)) { Detail(model, route, back) }
            }
        } else when (route.kind) {
            RouteKind.Tracks -> when (route.text) {
                "library" -> LibraryHome(model)
                "versions" -> Versions(model, id, back)
                else -> Songs(model, back)
            }
            RouteKind.Albums, RouteKind.Artists, RouteKind.Playlists -> Browse(model, route.kind, back)
            RouteKind.Folders -> Folder(model, route, back)
            RouteKind.Search -> Search(model, route.text.orEmpty(), back)
            RouteKind.Downloads -> Downloads(model, back)
            else -> Detail(model, route, back)
        }
    }
}

@Composable
internal fun LibraryModel.Read(q: Query, debounce: Long = 0, content: @Composable (QueryResult) -> Unit) {
    // Local scans refresh indexed matches, never restart a live request for the same text.
    val revision = if (q is Query.SearchSource) null else core.library.collectAsState().value.revision
    var retry by remember(q) { mutableIntStateOf(0) }
    // Retire actionable search hits immediately, but keep detail pages mounted while refreshing.
    var result by remember(q, retry, if (q is Query.Search) revision else null) {
        mutableStateOf<Result<QueryResult>?>(null)
    }
    LaunchedEffect(q, retry, revision) {
        if (debounce > 0) delay(debounce)
        result = attempt { core.query(q) }
    }
    val loaded = result
    when {
        loaded == null -> LinearProgressIndicator(Modifier.fillMaxWidth())
        loaded.isFailure -> Retry { retry++ }
        else -> content(loaded.getOrThrow())
    }
}

@Composable
internal fun Retry(action: () -> Unit) {
    EmptyState(stringResource(R.string.lib_error), icon = "danger-circle") {
        Button(action) { Text(stringResource(R.string.lib_retry)) }
    }
}

@Composable
internal fun LibraryModel.Empty(label: Int = R.string.lib_none, action: Int = R.string.lib_add_source,
                                kind: RouteKind = RouteKind.Sources) {
    EmptyState(stringResource(label)) { Button({ go(kind) }) { Text(stringResource(action)) } }
}

@Composable
internal fun Link(title: String, icon: String, subtitle: String = "", click: () -> Unit) {
    Row(Modifier.fillMaxWidth().heightIn(min = 54.dp).clickable(onClick = click)
        .padding(horizontal = 24.dp, vertical = 6.dp), verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(16.dp)) {
        AppIcon(icon, tint = Tokens.colors.accent)
        Text(title, Modifier.weight(1f), style = Tokens.type.titleMedium, maxLines = 2, overflow = TextOverflow.Ellipsis)
        if (subtitle.isNotBlank()) Text(subtitle, color = Tokens.colors.inkMuted, style = Tokens.type.bodyMedium)
    }
}

@Composable
private fun LibraryHome(model: LibraryModel) {
    val slice by model.core.library.collectAsState()
    val downloads by model.core.downloads.collectAsState()
    LazyColumn {
        item {
            PageHeader(stringResource(R.string.lib_title)) {
                IconButton({ model.go(RouteKind.Search) }) { AppIcon("search", stringResource(R.string.lib_search)) }
            }
            Link(stringResource(R.string.lib_songs), "music-note", slice.tracks.toString()) { model.go(RouteKind.Tracks) }
            Link(stringResource(R.string.lib_albums), "vinyl", slice.albums.toString()) { model.go(RouteKind.Albums) }
            Link(stringResource(R.string.lib_artists), "users-group-rounded", slice.artists.toString()) { model.go(RouteKind.Artists) }
            Link(stringResource(R.string.lib_playlists), "playlist") { model.go(RouteKind.Playlists) }
            Link(stringResource(R.string.lib_liked), "heart") { model.go(RouteKind.Playlist) }
            Link(stringResource(R.string.lib_folders), "folder") { model.go(RouteKind.Folders) }
            Link(stringResource(R.string.lib_downloads), "cloud-download", downloads.items.size.toString()) {
                model.go(RouteKind.Downloads)
            }
        }
        if (slice.tracks == 0) item { model.Empty(kind = RouteKind.Onboarding) }
        else items(listOf(RecentKind.Added, RecentKind.Played)) { kind ->
            Link(stringResource(if (kind == RecentKind.Added) R.string.lib_recent else R.string.lib_history), "history") {
                model.go(RouteKind.Recent, text = kind.name)
            }
            model.Read(Query.Recent(kind, 12)) { result ->
                val recent = (result as QueryResult.Recent).value
                if (recent.isEmpty()) Link(stringResource(R.string.lib_pick), "search") { model.go(RouteKind.Search) }
                LazyRow(contentPadding = PaddingValues(horizontal = 24.dp), horizontalArrangement = Arrangement.spacedBy(16.dp)) {
                    items(recent) { entry ->
                        val album = entry.album
                        val song = entry.track
                        if (album != null) AlbumCard(model, album, Modifier.width(148.dp))
                        else if (song != null) CoverCard(model.core, song.cover, song.title,
                            song.artists.joinToString { it.name }, Modifier.width(148.dp)) { model.play(song.target()) }
                    }
                }
            }
        }
    }
}

@Composable
internal fun AlbumCard(model: LibraryModel, album: Album, modifier: Modifier = Modifier) {
    CoverCard(model.core, album.cover, album.title, album.artist?.name.orEmpty(), modifier) {
        model.go(RouteKind.Album, album.id)
    }
}

@Composable
private fun Browse(model: LibraryModel, kind: RouteKind, back: () -> Unit) {
    if (kind == RouteKind.Playlists) {
        Playlists(model, back)
        return
    }
    val albums = kind == RouteKind.Albums
    val library by model.core.library.collectAsState()
    var sort by rememberSaveable { mutableIntStateOf(0) }
    val options = listOf(R.string.lib_sort_title, R.string.lib_sort_artist, R.string.lib_sort_year, R.string.lib_recent)
    val grid = rememberLazyGridState()
    var retry by remember { mutableIntStateOf(0) }
    val pages = remember(library.revision, kind, sort, retry) {
        val order = AlbumSort(AlbumSortKey.entries[sort], sort >= 2)
        Pages<Any> { offset ->
            if (albums) {
                val result = model.core.query(Query.Albums(AlbumFilter.All, order, offset, PAGE)) as QueryResult.Albums
                Batch<Any>(result.value.items, result.value.total)
            } else {
                val result = model.core.query(Query.Artists(offset, PAGE)) as QueryResult.Artists
                Batch<Any>(result.value.items, result.value.total)
            }
        }
    }
    LaunchedEffect(pages) {
        snapshotFlow { grid.firstVisibleItemIndex / PAGE }.collectLatest { pages.show(it * PAGE) }
    }
    Column {
        PageHeader(stringResource(if (albums) R.string.lib_albums else R.string.lib_artists), back)
        if (albums) Dropdown(options.map { stringResource(it) }, sort, Modifier.padding(start = 12.dp)) {
            sort = it
            grid.requestScrollToItem(0)
        }
        when {
            pages.failed -> Retry { retry++ }
            pages.total == null -> LinearProgressIndicator()
            pages.total == 0 -> model.Empty()
            else -> LazyVerticalGrid(GridCells.Adaptive(140.dp), state = grid, contentPadding = PaddingValues(20.dp),
                verticalArrangement = Arrangement.spacedBy(18.dp), horizontalArrangement = Arrangement.spacedBy(16.dp)) {
                items(pages.total ?: 0) { i ->
                    when (val entry = pages[i]) {
                        is Album -> AlbumCard(model, entry)
                        is Artist -> CoverCard(model.core, entry.cover, entry.name,
                            stringResource(R.string.lib_count, entry.trackCount)) { model.go(RouteKind.Artist, entry.id) }
                        else -> Spacer(Modifier.aspectRatio(1f))
                    }
                }
            }
        }
    }
}

@Composable
private fun Detail(model: LibraryModel, route: Route, back: () -> Unit) {
    val id = route.id
    when {
        route.kind == RouteKind.Playlist -> PlaylistDetail(model, id, back)
        id == null -> model.Empty()
        route.kind == RouteKind.Album -> model.Read(Query.Album(id)) { result ->
            val detail = (result as QueryResult.Album).value
            val songs = remember(detail) { detail.discs.flatten() }
            val target = PlayTarget.Album(id)
            SongList(model, detail.album.title, back, target, songs.size, { songs[it] }, header = {
                Cover(model.core, detail.album.cover, Modifier.width(168.dp), px = 512)
                detail.album.artist?.let { artist ->
                    TextButton({ model.go(RouteKind.Artist, artist.id) }) { Text(artist.name) }
                }
            }, discLabels = detail.discs.size > 1)
        }
        else -> model.Read(Query.Artist(id)) { result ->
            val detail = (result as QueryResult.Artist).value
            SongList(model, detail.artist.name, back, PlayTarget.Artist(id), detail.top.size,
                { detail.top[it] }, header = {
                    ArtistBio(model.core, detail.artist)
                    for ((label, albums) in listOf(R.string.lib_albums to detail.albums, R.string.lib_appears to detail.appearsOn)) {
                        if (albums.isNotEmpty()) {
                            Text(stringResource(label), style = Tokens.type.titleLarge, modifier = Modifier.padding(16.dp))
                            LazyRow(contentPadding = PaddingValues(horizontal = 20.dp),
                                horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                                items(albums) { AlbumCard(model, it, Modifier.width(132.dp)) }
                            }
                        }
                    }
                    if (detail.top.isNotEmpty()) Text(stringResource(R.string.lib_top), Modifier.padding(16.dp))
                })
        }
    }
}
