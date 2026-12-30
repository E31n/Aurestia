package dev.aurestia.feature.library

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.aurestia.bridge.*
import dev.aurestia.design.*
import kotlinx.coroutines.launch

private suspend fun LibraryModel.artwork(ids: List<Long>): List<PlaylistArtwork> {
    if (ids.isEmpty()) return emptyList()
    return (core.query(Query.PlaylistArtwork(ids)) as QueryResult.PlaylistArtwork).value
}

private fun PlaylistArtwork.cover(): CoverId? =
    custom ?: if (firstOnly) tracks.firstOrNull() else tracks.firstOrNull { it != null }

@Composable
internal fun Playlists(model: LibraryModel, back: () -> Unit) {
    var create by remember { mutableStateOf(false) }
    var sort by rememberSaveable { mutableIntStateOf(0) }
    val options = listOf(R.string.lib_updated, R.string.lib_sort_title, R.string.lib_sort_duration)
    Column {
        PageHeader(stringResource(R.string.lib_playlists), back) {
            IconButton({ create = true }) {
                AppIcon("add", stringResource(R.string.lib_new), Modifier.background(Tokens.colors.accent,
                    androidx.compose.foundation.shape.CircleShape).padding(4.dp).size(16.dp), Tokens.colors.accentInk)
            }
        }
        model.Read(Query.Playlists) { result ->
            val lists = (result as QueryResult.Playlists).value
            val ordered = remember(lists, sort) {
                when (sort) {
                    1 -> lists.sortedBy { it.name.lowercase() }
                    2 -> lists.sortedByDescending { it.durationMs }
                    else -> lists.sortedByDescending { it.updatedAt }
                }
            }
            val library by model.core.library.collectAsState()
            val state = rememberLazyListState()
            val art = rememberPages(ordered to library.revision, state, headerCount = 2) { offset ->
                val page = ordered.drop(offset).take(PAGE)
                val covers = model.artwork(page.filter { it.cover == null }.map { it.id }).associateBy { it.id }
                Batch(page.map { covers[it.id]?.cover() }, ordered.size)
            }
            LazyColumn(state = state) {
                item { Favorites(model) }
                item {
                    Section(stringResource(R.string.lib_my_playlists)) {
                        Dropdown(options.map { stringResource(it) }, sort, Modifier.widthIn(max = 170.dp)) { sort = it }
                    }
                }
                if (lists.isEmpty()) item { Text(stringResource(R.string.lib_playlists_empty), Modifier.padding(24.dp)) }
                itemsIndexed(ordered, key = { _, playlist -> playlist.id }) { index, playlist ->
                    val target = PlayTarget.Playlist(playlist.id)
                    Row(Modifier.fillMaxWidth().clickable { model.go(RouteKind.Playlist, playlist.id) }
                        .padding(start = 20.dp, end = 10.dp, top = 8.dp, bottom = 8.dp),
                        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                        val play = stringResource(R.string.lib_play)
                        Cover(model.core, playlist.cover ?: art[index], Modifier.size(54.dp).clip(Tokens.shapes.medium)
                            .clickable(enabled = playlist.trackCount > 0) { model.play(target, shuffle = false) }, description = play)
                        Column(Modifier.weight(1f)) {
                            Text(playlist.name, style = Tokens.type.titleMedium, fontWeight = FontWeight.SemiBold,
                                maxLines = 1, overflow = TextOverflow.Ellipsis)
                            Text(collectionInfo(playlist.trackCount, playlist.durationMs),
                                style = Tokens.type.bodySmall, color = Tokens.colors.inkMuted)
                        }
                        if (playlist.trackCount > 0) {
                            SongActions(playlist.name, "", listOf(
                                stringResource(R.string.lib_play) to { model.play(target, shuffle = false) },
                                stringResource(R.string.lib_shuffle) to { model.play(target, shuffle = true) },
                                stringResource(R.string.lib_add_queue) to { model.append(target) },
                                stringResource(R.string.lib_download) to { model.download(target) },
                            ))
                        }
                    }
                }
            }
        }
    }
    if (create) NameDialog({ create = false }) { model.playlist(PlaylistIntent.Create(it, null, null)) }
}

@Composable
private fun Favorites(model: LibraryModel) {
    val library by model.core.library.collectAsState()
    val count by produceState<Int?>(null, library.revision) {
        value = attempt { model.batch(PlayTarget.Liked, 0, 1).total }.getOrNull()
    }
    val colors = Tokens.colors
    Row(Modifier.fillMaxWidth().padding(12.dp).clip(Tokens.shapes.large).background(colors.surfaceRaised)
        .clickable { model.go(RouteKind.Playlist) }.padding(10.dp), verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(14.dp)) {
        Box(Modifier.size(54.dp).clip(Tokens.shapes.medium)
            .background(Brush.linearGradient(listOf(colors.accent, colors.accent.copy(alpha = .7f)))),
            contentAlignment = Alignment.Center) {
            AppIcon("heart", tint = colors.accentInk)
        }
        Column(Modifier.weight(1f)) {
            Text(stringResource(R.string.lib_favorites), style = Tokens.type.titleMedium, fontWeight = FontWeight.SemiBold)
            count?.let { Text(trackCount(it), style = Tokens.type.bodySmall, color = colors.inkMuted) }
        }
        AppIcon("alt-arrow-right", modifier = Modifier.size(18.dp), tint = colors.inkMuted)
    }
}

@Composable
private fun NameDialog(close: () -> Unit, initial: String = "", save: (String) -> Unit) {
    var input by rememberSaveable { mutableStateOf(initial) }
    AlertDialog(close, confirmButton = {
        Button({ save(input.trim()); close() }, enabled = input.isNotBlank()) { Text(stringResource(R.string.lib_save)) }
    }, dismissButton = { TextButton(close) { Text(stringResource(R.string.lib_cancel)) } }, text = {
        Field(input, { input = it }, singleLine = true, label = { Text(stringResource(R.string.lib_name)) })
    })
}

@Composable
internal fun AddToPlaylist(model: LibraryModel, target: PlayTarget, close: () -> Unit) {
    var create by remember { mutableStateOf(false) }
    if (create) {
        NameDialog(close) { model.playlist(PlaylistIntent.Create(it, target, null)) }
        return
    }
    AlertDialog(close, confirmButton = {
        TextButton({ create = true }) { Text(stringResource(R.string.lib_new)) }
    }, dismissButton = { TextButton(close) { Text(stringResource(R.string.lib_cancel)) } },
        title = { Text(stringResource(R.string.lib_add_playlist)) }, text = {
            model.Read(Query.Playlists) { result ->
                val lists = (result as QueryResult.Playlists).value.filter { it.kind == PlaylistKind.Manual }
                LazyColumn(Modifier.heightIn(max = 340.dp)) {
                    items(lists) { playlist ->
                        Link(playlist.name, "playlist") {
                            model.playlist(PlaylistIntent.Add(playlist.id, target))
                            close()
                        }
                    }
                    if (lists.isEmpty()) item { Text(stringResource(R.string.lib_playlists_empty)) }
                }
            }
        })
}

@Composable
internal fun PlaylistDetail(model: LibraryModel, id: Long?, back: () -> Unit) {
    if (id == null) {
        PagedSongs(model, stringResource(R.string.lib_liked),
            PlayTarget.Liked, back)
        return
    }
    model.Read(Query.Playlists) { result ->
        val playlist = (result as QueryResult.Playlists).value.firstOrNull { it.id == id }
        if (playlist == null) {
            model.Empty(R.string.lib_choose_playlist, R.string.lib_playlists, RouteKind.Playlists)
            return@Read
        }
        var rename by remember { mutableStateOf(false) }
        var delete by remember { mutableStateOf(false) }
        val target = PlayTarget.Playlist(id)
        val library by model.core.library.collectAsState()
        val art by produceState<PlaylistArtwork?>(null, id, library.revision) {
            value = attempt { model.artwork(listOf(id)).firstOrNull() }.getOrNull()
        }
        // The core copies a read-only playlist for edits. Deletion has no such fallback.
        val canDelete = playlist.source == null || art?.readOnly == false
        PagedSongs(model, playlist.name, target, back, id.takeIf { playlist.kind == PlaylistKind.Manual },
            intro = { leave, add ->
                PageHeader(stringResource(R.string.lib_playlist), leave) {
                    val actions = if (playlist.trackCount > 0) collectionActions(model, target, add) else emptyList()
                    val edits = listOfNotNull(
                        stringResource(R.string.lib_edit) to { rename = true },
                        if (canDelete) stringResource(R.string.lib_delete) to { delete = true } else null,
                    )
                    SongActions(playlist.name, "", actions + edits)
                }
                CollectionArt(model.core, playlist.cover ?: art?.cover(), Modifier.fillMaxWidth().padding(horizontal = 20.dp)
                    .clip(Tokens.shapes.large)) {
                    Column(Modifier.fillMaxWidth().heightIn(min = 184.dp).padding(18.dp),
                        verticalArrangement = Arrangement.Bottom) {
                        Text(playlist.name, Modifier.semantics { heading() }, style = Tokens.type.headlineLarge,
                            maxLines = 3, overflow = TextOverflow.Ellipsis)
                        Spacer(Modifier.height(4.dp))
                        Text(collectionInfo(playlist.trackCount, playlist.durationMs), style = Tokens.type.labelLarge)
                    }
                }
                if (playlist.trackCount > 0) PlaybackButtons(model, target)
            }, header = {
                if (playlist.sync == SyncState.Conflict) {
                    Text(stringResource(R.string.lib_sync))
                    TextButton({ model.playlist(PlaylistIntent.KeepMine(id)) }) { Text(stringResource(R.string.lib_keep)) }
                    TextButton({ model.playlist(PlaylistIntent.TakeTheirs(id)) }) { Text(stringResource(R.string.lib_take)) }
                }
            })
        if (rename) NameDialog({ rename = false }, playlist.name) { model.playlist(PlaylistIntent.Rename(id, it)) }
        if (delete && canDelete) Confirm(stringResource(R.string.lib_confirm, playlist.name), R.string.lib_delete, { delete = false }) {
            model.playlist(PlaylistIntent.Delete(id))
            back()
        }
    }
}

@Composable
internal fun Confirm(question: String, action: Int, close: () -> Unit, confirm: () -> Unit) {
    AlertDialog(close, title = { Text(question) }, confirmButton = {
        TextButton({ close(); confirm() }) { Text(stringResource(action)) }
    }, dismissButton = { TextButton(close) { Text(stringResource(R.string.lib_cancel)) } })
}

@Composable
internal fun Folder(model: LibraryModel, route: Route, back: () -> Unit) {
    val sources by model.core.sources.collectAsState()
    val enabled = sources.sources.filter { it.config.enabled }
    val active = enabled.firstOrNull { it.config.id == route.id }
    if (active == null) {
        Column {
            PageHeader(stringResource(R.string.lib_folders), back)
            if (enabled.isEmpty()) model.Empty()
            else LazyColumn {
                items(enabled) { source ->
                    Link(source.config.name, "folder", stringResource(R.string.lib_count, source.tracks)) {
                        model.go(RouteKind.Folders, source.config.id, "")
                    }
                }
            }
        }
        return
    }
    val source = active.config.id
    val path = route.text.orEmpty()
    model.Read(Query.Folder(source, path, 0, PAGE)) { answer ->
        val folder = (answer as QueryResult.Folder).value
        val target = PlayTarget.Folder(source, path)
        val state = rememberLazyListState()
        val pages = rememberPages(folder to target, state, 1) { offset ->
            if (offset == 0) Batch(folder.tracks.items, folder.tracks.total) else model.batch(target, offset)
        }
        val scope = rememberCoroutineScope()
        if (pages.failed) Retry { scope.launch { pages.show(state.firstVisibleItemIndex.coerceAtLeast(1) - 1) } }
        else SongList(model, path.ifBlank { active.config.name }, back, target,
            folder.tracks.total, { pages[it] }, state, showEmpty = folder.folders.isEmpty(), header = {
                folder.parent?.let { parent ->
                    Link(stringResource(R.string.lib_parent), "arrow-up") { model.go(RouteKind.Folders, source, parent) }
                }
                if (folder.folders.isNotEmpty()) {
                    LazyColumn(Modifier.heightIn(max = if (folder.tracks.total > 0) 240.dp else 440.dp)) {
                        items(folder.folders) { child ->
                            Link(child.name, "folder", child.tracks.toString()) {
                                model.go(RouteKind.Folders, source, child.path)
                            }
                        }
                    }
                }
            })
    }
}
