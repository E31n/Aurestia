package dev.aurestia.feature.library

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.aurestia.bridge.*
import dev.aurestia.design.*
import kotlinx.coroutines.delay

private fun queryValue(text: String) = TextFieldValue(text, selection = TextRange(text.length))

@Composable
internal fun Search(model: LibraryModel, initial: String, back: () -> Unit) {
    var input by rememberSaveable(stateSaver = TextFieldValue.Saver) { mutableStateOf(queryValue(initial)) }
    val text = input.text.trim()
    val focus = remember { FocusRequester() }
    val focusManager = LocalFocusManager.current
    val keyboard = LocalSoftwareKeyboardController.current
    val settings by model.core.settings.collectAsState()
    val sources by model.core.sources.collectAsState()
    val library by model.core.library.collectAsState()
    // The tabs disappear for a blank query. Don't send the next search to a hidden live tab.
    var tab by rememberSaveable(text.isEmpty()) { mutableIntStateOf(0) }
    val selection = remember(tab, text, library.revision) { Selection<Long>() }
    val recent = settings.recent()
    fun edit(value: String) {
        input = queryValue(value)
        focus.requestFocus()
        keyboard?.show()
    }
    fun goBack() {
        if (!selection.empty) selection.clear() else {
            focusManager.clearFocus()
            back()
        }
    }
    fun keep() {
        keyboard?.hide()
        val next = rememberTerm(recent, text)
        if (next != recent) model.saveRecent(next)
    }
    LaunchedEffect(Unit) { focus.requestFocus(); keyboard?.show() }
    BackHandler(!selection.empty) { selection.clear() }
    Column(Modifier.fillMaxSize()) {
        val label = stringResource(R.string.lib_search)
        // Field accepts only a String. Keep the cursor and IME composition when editing a restored query.
        Row(Modifier.fillMaxWidth().padding(start = 4.dp, end = 16.dp, top = 6.dp, bottom = 6.dp),
            verticalAlignment = Alignment.CenterVertically) {
            CollectionBack(::goBack)
            val colors = Tokens.colors
            TextField(input, { input = it }, Modifier.weight(1f).focusRequester(focus)
                .semantics { contentDescription = label }, singleLine = true,
                keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search, autoCorrectEnabled = false),
                keyboardActions = KeyboardActions(onSearch = { keep() }),
                shape = CircleShape,
                colors = TextFieldDefaults.colors(
                    focusedContainerColor = colors.surfaceRaised, unfocusedContainerColor = colors.surfaceRaised,
                    focusedTextColor = colors.ink, unfocusedTextColor = colors.ink, cursorColor = colors.accent,
                    focusedIndicatorColor = Color.Transparent, unfocusedIndicatorColor = Color.Transparent,
                ),
                leadingIcon = { AppIcon("search", tint = colors.inkMuted) },
                placeholder = { Text(stringResource(R.string.lib_search_hint), maxLines = 1, overflow = TextOverflow.Ellipsis) },
                trailingIcon = {
                    Box(Modifier.size(48.dp), contentAlignment = Alignment.Center) {
                        if (input.text.isNotEmpty()) IconButton({ edit("") }) {
                            AppIcon("close", stringResource(R.string.lib_clear_search), tint = colors.inkMuted)
                        }
                    }
                })
        }
        if (text.isEmpty()) {
            LazyColumn(Modifier.weight(1f)) {
                if (recent.isNotEmpty()) item {
                    Row(Modifier.fillMaxWidth().padding(horizontal = 20.dp), verticalAlignment = Alignment.CenterVertically) {
                        Text(stringResource(R.string.lib_search_history), Modifier.weight(1f), style = Tokens.type.titleMedium)
                        TextButton({ model.saveRecent(emptyList()) }) { Text(stringResource(R.string.lib_clear)) }
                    }
                }
                items(recent) { term -> Link(term, "history") { edit(term) } }
                item { Link(stringResource(R.string.lib_sources), "server") { model.go(RouteKind.Sources) } }
            }
            return@Column
        }
        LibrarySegments(listOf(stringResource(R.string.lib_local), stringResource(R.string.lib_live),
            stringResource(R.string.lib_lyrics)), tab) { tab = it }
        key(tab, text) {
            if (tab == 1) {
                val live = sources.sources.filter { it.config.enabled && it.capabilities and 3L == 2L }
                LazyColumn(Modifier.weight(1f)) {
                    if (live.isEmpty()) item { model.Empty(R.string.lib_no_live) }
                    items(live, key = { it.config.id }) { source ->
                        Text(source.config.name, Modifier.padding(horizontal = 20.dp, vertical = 8.dp),
                            style = Tokens.type.titleMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                        model.Read(Query.SearchSource(source.config.id, text, 40), 300) {
                            val hits = (it as QueryResult.Live).value
                            if (hits.isEmpty()) NoResults { edit("") }
                            val (videos, songs) = remember(hits) { hits.partition { it.video } }
                            val likes = remember(hits) { mutableStateMapOf<String, Boolean>() }
                            // Reconcile changed songs locally. A revision must not resend the live query.
                            val initialRevision = remember(hits) { library.revision }
                            var edits by remember(hits) { mutableIntStateOf(0) }
                            val like: (LiveHit, Boolean) -> Unit = { hit, on ->
                                likes[hit.likeKey()] = on
                                edits++
                            }
                            LaunchedEffect(hits, library.revision, edits) {
                                if (hits.isEmpty() || (edits == 0 && initialRevision == library.revision)) {
                                    return@LaunchedEffect
                                }
                                delay(250)
                                val answer = attempt {
                                    model.core.query(Query.SourceLikes(source.config.id, hits.map { hit -> hit.track.item }))
                                }.getOrNull()
                                // A failed write may have no revision. Fall back to the provider snapshot
                                // when there is no matching local row, and reconcile again on a late commit.
                                likes.clear()
                                if (answer is QueryResult.SourceLikes) {
                                    for (hit in hits) {
                                        answer.value[hit.track.item]?.let { saved -> likes[hit.likeKey()] = saved }
                                    }
                                }
                            }
                            for (hit in songs) LiveResult(model, source.config.id, hit, likes, like, ::keep)
                            if (videos.isNotEmpty()) {
                                Text(stringResource(R.string.lib_videos), Modifier.padding(horizontal = 20.dp, vertical = 8.dp),
                                    style = Tokens.type.titleMedium)
                                for (hit in videos) LiveResult(model, source.config.id, hit, likes, like, ::keep)
                            }
                        }
                    }
                }
            } else model.Read(Query.Search(text, 80)) { answer ->
                val hits = (answer as QueryResult.Search).value
                if (tab == 2) {
                    LazyColumn(Modifier.weight(1f)) {
                        if (hits.lyrics.isEmpty()) item { NoResults { edit("") } }
                        items(hits.lyrics) { hit ->
                            Column(Modifier.fillMaxWidth().heightIn(min = 68.dp)
                                .clickable { keep(); model.playLine(hit) }.padding(20.dp, 10.dp)) {
                                Text(hit.track.title, style = Tokens.type.titleMedium)
                                Text(hit.line, color = Tokens.colors.inkMuted, maxLines = 3, overflow = TextOverflow.Ellipsis)
                            }
                        }
                    }
                } else {
                    var add by remember { mutableStateOf<PlayTarget?>(null) }
                    var all by rememberSaveable { mutableStateOf(false) }
                    LazyColumn(Modifier.weight(1f)) {
                        if (hits.tracks.isEmpty() && hits.artists.isEmpty() && hits.albums.isEmpty() && hits.playlists.isEmpty()) {
                            item { NoResults { edit("") } }
                        }
                        if (hits.tracks.isNotEmpty()) item {
                            Section(stringResource(R.string.lib_tracks)) {
                                if (!all && hits.tracks.size > 3) ViewAll { all = true }
                            }
                        }
                        items(if (all) hits.tracks.size else minOf(3, hits.tracks.size)) { index ->
                            val song = hits.tracks[index]
                            SongRow(model, song, settings.swipes(), selection, index, { add = it }, play = {
                                keep()
                                model.play(PlayTarget.Tracks(hits.tracks.map { it.id }), Start.Song(song.id))
                            })
                        }
                        if (hits.albums.isNotEmpty()) item {
                            Section(stringResource(R.string.lib_albums))
                            LazyRow(contentPadding = PaddingValues(horizontal = 20.dp),
                                horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                                items(hits.albums) { album ->
                                    AlbumCard(model, album, Modifier.width(116.dp), ::keep)
                                }
                            }
                        }
                        if (hits.artists.isNotEmpty()) item { Section(stringResource(R.string.lib_artists)) }
                        items(hits.artists) { artist ->
                            ArtistResult(model, artist) { keep(); model.go(RouteKind.Artist, artist.id) }
                        }
                        if (hits.playlists.isNotEmpty()) item { Section(stringResource(R.string.lib_playlists)) }
                        items(hits.playlists) { list ->
                            Link(list.name, "playlist") { keep(); model.go(RouteKind.Playlist, list.id) }
                        }
                    }
                    if (!selection.empty) SelectionBar(model, selection, null) { add = it }
                    add?.let { AddToPlaylist(model, it) { add = null } }
                }
            }
        }
    }
}

@Composable
private fun ArtistResult(model: LibraryModel, artist: Artist, open: () -> Unit) {
    Row(Modifier.fillMaxWidth().clickable(onClick = open).padding(horizontal = 20.dp, vertical = 6.dp),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        Cover(model.core, artist.cover, Modifier.size(44.dp).clip(CircleShape))
        Column(Modifier.weight(1f)) {
            Text(artist.name, style = Tokens.type.titleMedium, fontWeight = FontWeight.SemiBold,
                maxLines = 1, overflow = TextOverflow.Ellipsis)
            val albums = pluralStringResource(R.plurals.lib_albums_count, artist.albumCount, artist.albumCount)
            Text(listOf(albums, trackCount(artist.trackCount)).joinToString(" · "),
                style = Tokens.type.bodySmall, color = Tokens.colors.inkMuted)
        }
        AppIcon("alt-arrow-right", modifier = Modifier.size(18.dp), tint = Tokens.colors.inkMuted)
    }
}

@Composable
private fun NoResults(clear: () -> Unit) {
    EmptyState(stringResource(R.string.lib_no_hits), stringResource(R.string.lib_try), icon = "search") {
        TextButton(clear) { Text(stringResource(R.string.lib_clear)) }
    }
}

private fun LiveHit.likeKey() = known?.let { "track-${it.id}" } ?: "remote-${track.item}"

@Composable
private fun LiveResult(model: LibraryModel, id: Long, hit: LiveHit, likes: Map<String, Boolean>,
                       updateLike: (LiveHit, Boolean) -> Unit, keep: () -> Unit) {
    val target = hit.known?.target() ?: PlayTarget.Remote(id, listOf(hit.track))
    val liked = likes[hit.likeKey()] ?: hit.known?.state?.liked ?: hit.track.liked ?: false
    val artists = hit.track.artists.joinToString()
    var add by remember { mutableStateOf(false) }
    Row(Modifier.fillMaxWidth().heightIn(min = 64.dp).clickable { keep(); model.play(target) }
        .padding(start = 20.dp, end = 12.dp), verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        Column(Modifier.weight(1f)) {
            Text(hit.track.title, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(artists, maxLines = 1, overflow = TextOverflow.Ellipsis, color = Tokens.colors.inkMuted)
        }
        SongActions(hit.track.title, artists, listOf(
            stringResource(R.string.lib_add_queue) to { keep(); model.append(target) },
            stringResource(if (liked) R.string.lib_unlike else R.string.lib_like) to {
                keep()
                updateLike(hit, !liked)
                model.like(target, !liked)
            },
            stringResource(R.string.lib_add_playlist) to { keep(); add = true },
            stringResource(R.string.lib_download) to { keep(); model.download(target) },
        ))
    }
    if (add) AddToPlaylist(model, target) { add = false }
}
