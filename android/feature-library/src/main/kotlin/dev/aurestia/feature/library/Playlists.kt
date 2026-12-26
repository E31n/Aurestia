package dev.aurestia.feature.library

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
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
import kotlinx.coroutines.launch

@Composable
internal fun Playlists(model: LibraryModel, back: () -> Unit) {
    var create by remember { mutableStateOf(false) }
    Column {
        PageHeader(stringResource(R.string.lib_playlists), back)
        Box(Modifier.weight(1f)) {
            model.Read(Query.Playlists) { result ->
                val lists = (result as QueryResult.Playlists).value
                LazyColumn {
                    item { Link(stringResource(R.string.lib_liked), "heart") { model.go(RouteKind.Playlist) } }
                    if (lists.isEmpty()) item { Text(stringResource(R.string.lib_playlists_empty), Modifier.padding(24.dp)) }
                    items(lists, key = { it.id }) { playlist ->
                        Row(Modifier.fillMaxWidth().clickable { model.go(RouteKind.Playlist, playlist.id) }
                            .padding(horizontal = 20.dp, vertical = 8.dp), verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                            Cover(model.core, playlist.cover, Modifier.size(52.dp))
                            Column(Modifier.weight(1f)) {
                                Text(playlist.name, style = Tokens.type.titleMedium)
                                Text(stringResource(R.string.lib_count, playlist.trackCount), color = Tokens.colors.inkMuted)
                            }
                            IconButton({ model.play(PlayTarget.Playlist(playlist.id)) }) {
                                AppIcon("play", stringResource(R.string.lib_play))
                            }
                        }
                    }
                }
            }
        }
        Button({ create = true }, Modifier.padding(16.dp).fillMaxWidth().heightIn(min = 48.dp)) {
            Text(stringResource(R.string.lib_new))
        }
    }
    if (create) NameDialog({ create = false }) { model.playlist(PlaylistIntent.Create(it, null, null)) }
}

@Composable
private fun NameDialog(close: () -> Unit, initial: String = "", save: (String) -> Unit) {
    var input by rememberSaveable { mutableStateOf(initial) }
    AlertDialog(close, confirmButton = {
        Button({ save(input.trim()); close() }, enabled = input.isNotBlank()) { Text(stringResource(R.string.lib_save)) }
    }, dismissButton = { TextButton(close) { Text(stringResource(R.string.lib_cancel)) } }, text = {
        OutlinedTextField(input, { input = it }, singleLine = true, label = { Text(stringResource(R.string.lib_name)) })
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
            PlayTarget.List(TrackFilter.Liked, TrackSort(TrackSortKey.Title, false)), back)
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
        PagedSongs(model, playlist.name, PlayTarget.Playlist(id), back, id.takeIf { playlist.kind == PlaylistKind.Manual },
            tools = {
                IconButton({ rename = true }) { AppIcon("pen", stringResource(R.string.lib_edit)) }
                IconButton({ delete = true }) { AppIcon("trash-bin-trash", stringResource(R.string.lib_delete)) }
            }, header = {
                if (playlist.sync == SyncState.Conflict) {
                    Text(stringResource(R.string.lib_sync))
                    TextButton({ model.playlist(PlaylistIntent.KeepMine(id)) }) { Text(stringResource(R.string.lib_keep)) }
                    TextButton({ model.playlist(PlaylistIntent.TakeTheirs(id)) }) { Text(stringResource(R.string.lib_take)) }
                }
            })
        if (rename) NameDialog({ rename = false }, playlist.name) { model.playlist(PlaylistIntent.Rename(id, it)) }
        if (delete) Confirm(stringResource(R.string.lib_confirm, playlist.name), R.string.lib_delete, { delete = false }) {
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
            folder.tracks.total, { pages[it] }, state, header = {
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
