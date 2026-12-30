package dev.aurestia.feature.library

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.aurestia.bridge.*
import dev.aurestia.design.*

internal fun artistTracks(id: ArtistId) =
    PlayTarget.List(TrackFilter.Artist(id), TrackSort(TrackSortKey.PlayCount, true))

@Composable
internal fun ArtistScreen(model: LibraryModel, detail: ArtistDetail, top: TrackPage, back: () -> Unit) {
    val artist = detail.artist
    val target = PlayTarget.Artist(artist.id)
    val sources by model.core.sources.collectAsState()
    val source = remember(top, sources) {
        val id = top.items.flatMap { it.versions }.map { it.source }.distinct().singleOrNull()
        sources.sources.firstOrNull { it.config.id == id }?.config?.name
    }
    var like by remember { mutableStateOf(false) }
    // ArtistDetail.top can include album-artist appearances outside the credited tracks queue.
    val count = minOf(3, top.items.size)
    SongList(model, artist.name, back, artistTracks(artist.id), count, { top.items[it] }, showEmpty = false,
        intro = { leave, add ->
            CollectionArt(model.core, artist.cover ?: detail.albums.firstOrNull()?.cover, Modifier.fillMaxWidth()) {
                Column(Modifier.fillMaxWidth().heightIn(min = 230.dp).padding(horizontal = 8.dp),
                    verticalArrangement = Arrangement.SpaceBetween) {
                    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.SpaceBetween) {
                        CollectionBack(leave)
                        Box(Modifier.weight(1f), contentAlignment = Alignment.Center) { ArtistBio(model.core, artist) }
                        if (top.total > 0) {
                            val shuffle = stringResource(R.string.lib_shuffle) to { model.play(target, shuffle = true) }
                            val favorite = stringResource(R.string.lib_like_tracks) to { like = true }
                            SongActions(artist.name, "", listOf(shuffle, favorite) + collectionActions(model, target, add))
                        }
                    }
                    Row(Modifier.fillMaxWidth().padding(12.dp), verticalAlignment = Alignment.Bottom) {
                        Column(Modifier.weight(1f)) {
                            Text(artist.name, Modifier.semantics { heading() }, style = Tokens.type.headlineLarge,
                                fontSize = 34.sp, lineHeight = 38.sp, maxLines = 3, overflow = TextOverflow.Ellipsis)
                            Text(listOfNotNull(source, trackCount(top.total)).joinToString(" · "),
                                color = Tokens.colors.inkMuted, style = Tokens.type.labelLarge)
                        }
                        if (top.total > 0) {
                            FilledIconButton({ model.play(target, shuffle = false) }, Modifier.size(52.dp)) {
                                AppIcon("play", stringResource(R.string.lib_play))
                            }
                        }
                    }
                }
            }
            if (count > 0) {
                Section(stringResource(R.string.lib_top)) {
                    if (top.total > count) {
                        ViewAll { model.go(RouteKind.Tracks, artist.id, "artistTracks") }
                    }
                }
            }
        }, footer = {
            Releases(model, R.string.lib_releases, detail.albums)
            Releases(model, R.string.lib_appears, detail.appearsOn)
        })
    if (like) Confirm(stringResource(R.string.lib_like_artist, artist.name), R.string.lib_like, { like = false }) {
        model.like(target)
    }
}

@Composable
internal fun ViewAll(open: () -> Unit) {
    TextButton(open) {
        Text(stringResource(R.string.lib_view_all))
        AppIcon("alt-arrow-right", modifier = Modifier.size(16.dp))
    }
}

@Composable
private fun Releases(model: LibraryModel, label: Int, albums: List<Album>) {
    if (albums.isEmpty()) return
    Section(stringResource(label))
    BoxWithConstraints(Modifier.fillMaxWidth()) {
        val width = ((maxWidth - 64.dp) / 3).coerceIn(96.dp, 168.dp)
        LazyRow(contentPadding = PaddingValues(horizontal = 20.dp), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            items(albums) { AlbumCard(model, it, Modifier.width(width)) }
        }
    }
}
