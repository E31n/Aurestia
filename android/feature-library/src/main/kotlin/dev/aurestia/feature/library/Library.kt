package dev.aurestia.feature.library

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.rememberLazyGridState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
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
                "library" -> Browse(model, RouteKind.Albums, back, root = true)
                "artistTracks" -> if (id != null) {
                    PagedSongs(model, stringResource(R.string.lib_top), artistTracks(id), back)
                } else model.Empty()
                "newest" -> Songs(model, back, newest = true)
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
internal fun LibrarySegments(options: List<String>, selected: Int, choose: (Int) -> Unit) {
    Row(Modifier.fillMaxWidth().padding(horizontal = 20.dp).clip(CircleShape)
        .background(Tokens.colors.surfaceRaised).selectableGroup().padding(horizontal = 4.dp)) {
        options.forEachIndexed { index, label ->
            val active = index == selected
            Box(Modifier.weight(1f).heightIn(min = 48.dp).selectable(active, role = Role.Tab) { choose(index) }
                .padding(vertical = 4.dp), contentAlignment = Alignment.Center) {
                val color = if (active) Tokens.colors.accent else Tokens.colors.surfaceRaised
                Box(Modifier.fillMaxWidth().heightIn(min = 40.dp).background(color, CircleShape),
                    contentAlignment = Alignment.Center) {
                    Text(label, Modifier.padding(horizontal = 4.dp, vertical = 6.dp),
                        color = if (active) Tokens.colors.accentInk else Tokens.colors.ink,
                        style = Tokens.type.labelLarge, fontWeight = FontWeight.SemiBold,
                        maxLines = 2, overflow = TextOverflow.Ellipsis)
                }
            }
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun LibraryHeader(
    model: LibraryModel, kind: RouteKind, back: (() -> Unit)?, actions: @Composable RowScope.() -> Unit = {},
) {
    var browse by remember { mutableStateOf(false) }
    val kinds = listOf(RouteKind.Tracks, RouteKind.Albums, RouteKind.Artists)
    PageHeader(stringResource(R.string.lib_title), back) {
        actions()
        IconButton({ browse = true }) {
            AppIcon("menu-dots", stringResource(R.string.lib_browse), tint = Tokens.colors.inkMuted)
        }
    }
    LibrarySegments(listOf(stringResource(R.string.lib_tracks), stringResource(R.string.lib_albums),
        stringResource(R.string.lib_artists)), kinds.indexOf(kind)) { model.go(kinds[it]) }
    FlowRow(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceEvenly) {
        TextButton({ model.go(RouteKind.Playlists) }, Modifier.heightIn(min = 48.dp)) {
            AppIcon("playlist", modifier = Modifier.size(20.dp))
            Spacer(Modifier.width(8.dp))
            Text(stringResource(R.string.lib_playlists))
        }
        TextButton({ model.go(RouteKind.Playlist) }, Modifier.heightIn(min = 48.dp)) {
            AppIcon("heart", modifier = Modifier.size(20.dp))
            Spacer(Modifier.width(8.dp))
            Text(stringResource(R.string.lib_liked))
        }
    }
    if (browse) ModalBottomSheet(onDismissRequest = { browse = false }) {
        val links = LibraryModel(model.core) { route ->
            browse = false
            model.open(route)
        }
        LibraryLinks(links)
    }
}

@Composable
private fun LibraryLinks(model: LibraryModel) {
    val slice by model.core.library.collectAsState()
    val downloads by model.core.downloads.collectAsState()
    LazyColumn {
        item {
            Link(stringResource(R.string.lib_search), "search") { model.go(RouteKind.Search) }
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
internal fun AlbumCard(model: LibraryModel, album: Album, modifier: Modifier = Modifier, beforeOpen: () -> Unit = {}) {
    Column(modifier.clickable(role = Role.Button) {
        beforeOpen()
        model.go(RouteKind.Album, album.id)
    }) {
        Cover(model.core, album.cover, Modifier.fillMaxWidth().clip(Tokens.shapes.medium), px = 512)
        Spacer(Modifier.height(8.dp))
        Text(album.title, style = Tokens.type.titleMedium, fontWeight = FontWeight.SemiBold,
            maxLines = 1, overflow = TextOverflow.Ellipsis)
        album.artist?.let {
            Text(it.name, style = Tokens.type.bodySmall, color = Tokens.colors.inkMuted,
                maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
    }
}

@Composable
private fun Browse(model: LibraryModel, kind: RouteKind, back: () -> Unit, root: Boolean = false) {
    if (kind == RouteKind.Playlists) {
        Playlists(model, back)
        return
    }
    val albums = kind == RouteKind.Albums
    val library by model.core.library.collectAsState()
    var sort by rememberSaveable { mutableIntStateOf(AlbumSortKey.Added.ordinal) }
    var descending by rememberSaveable { mutableStateOf(true) }
    val options = listOf(R.string.lib_sort_title, R.string.lib_sort_artist, R.string.lib_sort_year, R.string.lib_recent)
    val grid = rememberLazyGridState()
    var retry by remember { mutableIntStateOf(0) }
    val pages = remember(library.revision, kind, sort, descending, retry) {
        val order = AlbumSort(AlbumSortKey.entries[sort], descending)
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
        snapshotFlow { (grid.firstVisibleItemIndex - 1).coerceAtLeast(0) / PAGE }.collectLatest { pages.show(it * PAGE) }
    }
    val heading: @Composable () -> Unit = {
        LibraryHeader(model, kind, if (root) null else back) {
            if (albums) IconButton({
                descending = !descending
                grid.requestScrollToItem(0)
            }) {
                AppIcon(if (descending) "list-arrow-down" else "list-arrow-up", stringResource(R.string.lib_reverse),
                    tint = Tokens.colors.inkMuted)
            }
        }
        Row(Modifier.fillMaxWidth().heightIn(min = 48.dp).padding(start = 20.dp, end = 8.dp),
            verticalAlignment = Alignment.CenterVertically) {
            val count = pages.total ?: if (albums) library.albums else library.artists
            Text(pluralStringResource(if (albums) R.plurals.lib_albums_count else R.plurals.lib_artists_count, count, count),
                Modifier.weight(1f), color = Tokens.colors.inkMuted, style = Tokens.type.bodyMedium)
            if (albums) Dropdown(options.map { stringResource(it) }, sort, Modifier.widthIn(max = 196.dp)) {
                sort = it
                descending = it >= 2
                grid.requestScrollToItem(0)
            }
        }
    }
    // Keep the grid reachable when a landscape phone has very little room above the dock.
    LazyVerticalGrid(GridCells.Adaptive(144.dp), state = grid,
        contentPadding = PaddingValues(start = 12.dp, end = 12.dp, bottom = 20.dp),
        verticalArrangement = Arrangement.spacedBy(16.dp)) {
        item(span = { GridItemSpan(maxLineSpan) }) { Column { heading() } }
        when {
            pages.failed -> item(span = { GridItemSpan(maxLineSpan) }) { Retry { retry++ } }
            pages.total == null -> item(span = { GridItemSpan(maxLineSpan) }) { LinearProgressIndicator() }
            pages.total == 0 -> item(span = { GridItemSpan(maxLineSpan) }) {
                model.Empty(kind = if (root) RouteKind.Onboarding else RouteKind.Sources)
            }
            else -> items(pages.total ?: 0) { i ->
                val cell = Modifier.padding(horizontal = 8.dp)
                when (val entry = pages[i]) {
                    is Album -> AlbumCard(model, entry, cell)
                    is Artist -> CoverCard(model.core, entry.cover, entry.name,
                        trackCount(entry.trackCount), cell) { model.go(RouteKind.Artist, entry.id) }
                    else -> Spacer(cell.aspectRatio(1f))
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
            AlbumScreen(model, (result as QueryResult.Album).value, back)
        }
        else -> model.Read(Query.Artist(id)) { result ->
            val target = artistTracks(id)
            model.Read(Query.Tracks(target.filter, target.sort, 0, 3)) { page ->
                ArtistScreen(model, (result as QueryResult.Artist).value, (page as QueryResult.Tracks).value, back)
            }
        }
    }
}
