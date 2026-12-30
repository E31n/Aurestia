package dev.aurestia.feature.library

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.aurestia.bridge.*
import dev.aurestia.design.*

internal fun Track.displayVersion(albumId: AlbumId?): TrackVersion? {
    val candidates = if (albumId == null) versions else versions.filter { it.album?.id == albumId }
    return candidates.firstOrNull { it.availability != Availability.Missing } ?: candidates.firstOrNull()
}

@Composable
internal fun AlbumScreen(model: LibraryModel, detail: AlbumDetail, back: () -> Unit) {
    val album = detail.album
    val songs = remember(detail) { detail.discs.flatten() }
    val target = PlayTarget.Album(album.id)
    val sources by model.core.sources.collectAsState()
    // Show common source and format once. Mixed releases retain each track's version details.
    val common = remember(songs) {
        songs.map { it.displayVersion(album.id)?.let { version -> version.source to version.format.codec } }
            .distinct().singleOrNull()
    }
    SongList(model, album.title, back, target, songs.size, { songs[it] },
        discLabels = detail.discs.size > 1, versionLabels = common == null, intro = { leave, add ->
            Row(Modifier.fillMaxWidth().padding(horizontal = 8.dp, vertical = 4.dp),
                horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
                CollectionBack(leave)
                if (songs.isNotEmpty()) SongActions(album.title, album.artist?.name.orEmpty(),
                    collectionActions(model, target, add))
            }
            BoxWithConstraints(Modifier.fillMaxWidth().padding(horizontal = 20.dp, vertical = 6.dp)) {
                val size = (maxWidth * .44f).coerceAtMost(224.dp)
                Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.Bottom,
                    horizontalArrangement = Arrangement.spacedBy(16.dp)) {
                    Cover(model.core, album.cover, Modifier.size(size).clip(Tokens.shapes.medium), px = 512)
                    Column(Modifier.weight(1f)) {
                        Text(album.title, Modifier.semantics { heading() }, style = Tokens.type.headlineLarge,
                            fontSize = 24.sp, lineHeight = 28.sp, maxLines = 3, overflow = TextOverflow.Ellipsis)
                        album.artist?.let { artist ->
                            Box(Modifier.fillMaxWidth().heightIn(min = 48.dp)
                                .clickable { model.go(RouteKind.Artist, artist.id) }, contentAlignment = Alignment.CenterStart) {
                                Text(artist.name, style = Tokens.type.titleMedium, color = Tokens.colors.accent,
                                    maxLines = 2, overflow = TextOverflow.Ellipsis)
                            }
                        }
                        val info = collectionInfo(songs.size, album.durationMs)
                        Text(listOfNotNull(album.year?.toString(), info).joinToString(" · "),
                            style = Tokens.type.bodySmall, color = Tokens.colors.inkMuted)
                        common?.let { (sourceId, codec) ->
                            val source = sources.sources.firstOrNull { it.config.id == sourceId }?.config?.name
                            Text(listOfNotNull(source, codec.name.uppercase()).joinToString(" · "),
                                Modifier.padding(top = 4.dp), style = Tokens.type.bodySmall, color = Tokens.colors.inkMuted,
                                maxLines = 2, overflow = TextOverflow.Ellipsis)
                        }
                    }
                }
            }
            if (songs.isNotEmpty()) PlaybackButtons(model, target)
        })
}
