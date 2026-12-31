package dev.aurestia.feature.player

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.aurestia.bridge.*
import dev.aurestia.design.*

@Composable
internal fun FormatButton(playback: PlaybackSlice, modifier: Modifier, showInfo: () -> Unit) {
    val format = playback.format
    val title = if (format == null) stringResource(R.string.player_title)
        else formatParts(format).joinToString(stringResource(R.string.player_format_separator))
    Row(
        modifier.clip(CircleShape).clickable(
            role = Role.Button, onClickLabel = stringResource(R.string.player_audio_info), onClick = showInfo,
        ).heightIn(min = 48.dp).padding(horizontal = 8.dp),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Text(title, Modifier.weight(1f, fill = false), style = Tokens.type.labelMedium,
            maxLines = 1, overflow = TextOverflow.Ellipsis)
        AppIcon("info-circle", modifier = Modifier.size(15.dp), tint = Tokens.colors.inkMuted)
    }
}

@Composable
private fun sourceLabel(core: CoreClient, version: TrackVersion): String? {
    val sources by core.sources.collectAsStateWithLifecycle()
    val name = sources.sources.find { it.config.id == version.source }?.config?.name
    if (!name.isNullOrBlank()) return name
    return when (version.availability) {
        Availability.Local -> stringResource(R.string.now_playing_nerds_local)
        Availability.Online -> stringResource(R.string.now_playing_nerds_stream)
        Availability.Downloaded -> stringResource(R.string.player_downloaded)
        Availability.Missing -> null
    }
}

private fun Modifier.link(route: Route?, open: ((Route) -> Unit)?): Modifier =
    if (route != null && open != null) clickable(role = Role.Button) { open(route) } else this

@Composable
internal fun TrackDetails(
    core: CoreClient, track: Track, versionId: VersionId?, compact: Boolean, poster: Boolean,
    open: ((Route) -> Unit)?,
) {
    val c = Tokens.colors
    val version = track.versions.find { it.id == versionId }
    val album = version?.album ?: track.album
    val artist = track.artists.singleOrNull()
    val style = when {
        compact -> Tokens.type.titleMedium
        poster -> Tokens.type.displayLarge
        else -> Tokens.type.headlineLarge
    }
    Column(Modifier.fillMaxWidth().padding(start = 24.dp, end = 18.dp, top = if (compact) 0.dp else 8.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Text(track.title, style = style, maxLines = 1, overflow = TextOverflow.Ellipsis)
                if (track.artists.isNotEmpty()) {
                    Text(track.artists.joinToString { it.name },
                        Modifier.link(artist?.let { RouteKind.Artist.route(it.id) }, open).padding(vertical = 3.dp),
                        color = c.accent, style = if (compact) Tokens.type.bodySmall else Tokens.type.titleMedium,
                        maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
            }
            LikeButton(core, track)
        }
        if (!compact) {
            val source = version?.let { sourceLabel(core, it) }
            Row(Modifier.fillMaxWidth().padding(end = 6.dp), verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.SpaceBetween) {
                if (album != null) {
                    Text(album.title, Modifier.weight(1f).link(RouteKind.Album.route(album.id), open)
                        .padding(vertical = 4.dp), color = c.inkMuted, style = Tokens.type.bodyMedium,
                        maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
                if (source != null) {
                    Row(Modifier.fillMaxWidth(if (album == null) 1f else .46f),
                        horizontalArrangement = Arrangement.spacedBy(5.dp, Alignment.End),
                        verticalAlignment = Alignment.CenterVertically) {
                        if (version?.availability == Availability.Online) {
                            AppIcon("server", modifier = Modifier.size(15.dp), tint = c.inkMuted)
                        }
                        Text(source, style = Tokens.type.labelSmall, color = c.inkMuted,
                            maxLines = 1, overflow = TextOverflow.Ellipsis)
                    }
                }
            }
        }
    }
}

@Composable
internal fun PlayingHeader(core: CoreClient, track: Track, modifier: Modifier, showPlayer: () -> Unit) {
    Row(modifier.clip(Tokens.shapes.medium).clickable(
        onClickLabel = stringResource(R.string.player_title), role = Role.Button, onClick = showPlayer,
    ).heightIn(min = 48.dp), verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(10.dp)) {
        Cover(core, track.cover, Modifier.size(42.dp))
        Column(Modifier.weight(1f)) {
            Text(track.title, style = Tokens.type.titleMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(track.artists.joinToString { it.name }, style = Tokens.type.bodySmall, color = Tokens.colors.inkMuted,
                maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
    }
}

private enum class PlayerTab(val layout: PlayerLayout, val icon: String, val label: Int) {
    Player(PlayerLayout.Focus, "vinyl", R.string.player_tab),
    Lyrics(PlayerLayout.Lyrics, "microphone-2", R.string.now_playing_lyrics),
    Queue(PlayerLayout.Queue, "playlist", R.string.queue_title),
    Visualizer(PlayerLayout.Stage, "soundwave", R.string.now_playing_open_visualiser),
}

@Composable
internal fun PlayerSwitcher(layout: PlayerLayout, choose: (PlayerLayout) -> Unit) {
    val c = Tokens.colors
    // Poster is an alternate artwork layout. The Player tab brings it back to Focus.
    val current = if (layout == PlayerLayout.Poster) PlayerLayout.Focus else layout
    Row(Modifier.padding(horizontal = 16.dp, vertical = 8.dp).fillMaxWidth()
        .background(c.surfaceRaised, CircleShape).padding(4.dp).selectableGroup()) {
        for (tab in PlayerTab.entries) {
            val selected = tab.layout == current
            val label = stringResource(tab.label)
            val color = if (selected) c.accentInk else c.inkMuted
            Row(
                Modifier.weight(if (selected) 2f else 1f).heightIn(min = 48.dp).clip(CircleShape)
                    .then(if (selected) Modifier.background(c.accent) else Modifier)
                    .selectable(selected, role = Role.Tab) { if (layout != tab.layout) choose(tab.layout) }
                    .padding(horizontal = 6.dp),
                horizontalArrangement = Arrangement.spacedBy(7.dp, Alignment.CenterHorizontally),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                AppIcon(tab.icon, if (selected) null else label, Modifier.size(21.dp), tint = color)
                if (selected) Text(label, style = Tokens.type.labelLarge, color = color,
                    maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
        }
    }
}
