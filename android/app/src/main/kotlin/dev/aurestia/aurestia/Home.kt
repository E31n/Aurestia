package dev.aurestia.aurestia

import androidx.compose.animation.core.*
import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.aurestia.bridge.*
import dev.aurestia.design.*
import dev.aurestia.feature.player.*
import kotlinx.coroutines.CancellationException

@Composable
internal fun StartPage(core: CoreClient, root: RouteKind, registry: ScreenRegistry, open: (Route) -> Unit, back: () -> Unit) {
    when (root) {
        RouteKind.Settings -> More(open)
        RouteKind.Tracks -> registry.Show(core, root.route(text = "library"), open, back)
        else -> registry.Show(core, root.route(), open, back)
    }
}

private data class Destination(val label: Int, val icon: String, val kind: RouteKind)

@Composable
private fun More(open: (Route) -> Unit) {
    val destinations = remember { listOf(
        Destination(R.string.shell_page_settings, "settings", RouteKind.Settings),
        Destination(R.string.shell_page_sound, "tuning-3", RouteKind.Sound),
        Destination(R.string.shell_page_queue, "playlist", RouteKind.Queue),
        Destination(R.string.shell_nav_sources, "server", RouteKind.Sources),
        Destination(R.string.shell_page_connect, "screencast", RouteKind.Connect),
        Destination(R.string.shell_nav_downloads, "cloud-download", RouteKind.Downloads),
        Destination(R.string.shell_nav_mixes, "stars-minimalistic", RouteKind.Mixes),
        Destination(R.string.shell_page_recent, "history", RouteKind.Recent),
        Destination(R.string.shell_page_stats, "chart-2", RouteKind.Stats),
        Destination(R.string.shell_page_bookmarks, "bookmark", RouteKind.Bookmarks),
    ) }
    LazyColumn {
        item { PageHeader(stringResource(R.string.shell_more)) }
        items(destinations) { entry ->
            Row(Modifier.fillMaxWidth().clickable(role = Role.Button) { open(entry.kind.route()) }
                .padding(horizontal = 24.dp, vertical = 16.dp), horizontalArrangement = Arrangement.spacedBy(16.dp),
                verticalAlignment = Alignment.CenterVertically) {
                AppIcon(entry.icon, tint = Tokens.colors.accent)
                Text(stringResource(entry.label), style = Tokens.type.titleMedium)
            }
        }
    }
}

@Composable
internal fun Lobby(core: CoreClient, open: (Route) -> Unit) {
    val playback by core.playback.collectAsStateWithLifecycle()
    val library by core.library.collectAsStateWithLifecycle()
    val c = Tokens.colors
    val track = playback.track
    val playing = playback.status == PlayStatus.Playing
    val recent by produceState<List<Track>>(emptyList(), core, library.revision, track?.id) {
        value = try {
            (core.query(Query.Recent(RecentKind.Played, 12)) as? QueryResult.Recent)?.value.orEmpty()
                .mapNotNull { it.track }.filter { it.id != track?.id }.distinctBy { it.id }
        } catch (e: CancellationException) { throw e }
        catch (_: Exception) { emptyList() }
    }
    val toPlayer = { open(RouteKind.Player.route()) }
    LazyColumn(Modifier.fillMaxSize().background(Brush.verticalGradient(listOf(c.accentSoft, c.background, c.background)))) {
        item {
            Row(Modifier.fillMaxWidth().padding(horizontal = 20.dp, vertical = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                AppIcon("aurestia-star", modifier = Modifier.size(32.dp))
                Text(stringResource(R.string.app_name), Modifier.weight(1f).padding(start = 10.dp),
                    style = Tokens.type.titleLarge, maxLines = 1, overflow = TextOverflow.Ellipsis)
                IconButton({ open(RouteKind.Settings.route()) }) { AppIcon("settings", stringResource(R.string.shell_page_settings)) }
            }
        }
        item {
            Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.Center) {
                BoxWithConstraints(Modifier.widthIn(max = 540.dp).fillMaxWidth().aspectRatio(1.15f)
                    .clickable(role = Role.Button, onClickLabel = stringResource(R.string.shell_page_player), onClick = toPlayer),
                    contentAlignment = Alignment.Center) {
                    val side = maxWidth
                    val cover = track?.cover ?: recent.firstOrNull()?.cover
                    val angle = if (playing && !Tokens.reduceMotion) {
                        rememberInfiniteTransition(label = "record").animateFloat(
                            initialValue = 0f, targetValue = 360f,
                            animationSpec = infiniteRepeatable(tween(18000, easing = LinearEasing)), label = "turn")
                    } else null
                    Box(Modifier.size(side * .73f).offset(x = side * .21f), contentAlignment = Alignment.Center) {
                        Canvas(Modifier.matchParentSize()) {
                            drawCircle(c.background)
                            for (i in 18..49) drawCircle(c.ink.copy(alpha = .13f), size.width * i / 100f, style = Stroke(1f))
                            drawCircle(Brush.sweepGradient(listOf(c.hover, c.press, c.hover, c.press, c.hover)))
                        }
                        Cover(core, cover, Modifier.fillMaxSize(.34f).graphicsLayer { rotationZ = angle?.value ?: 0f }.clip(CircleShape))
                    }
                    Cover(core, cover, Modifier.size(side * .62f).offset(x = -side * .13f)
                        .graphicsLayer { rotationZ = -5f; shadowElevation = 14.dp.toPx(); shape = androidx.compose.foundation.shape.RoundedCornerShape(12.dp) }
                        .clip(Tokens.shapes.medium), px = 768)
                }
            }
            if (track != null) {
                Row(Modifier.fillMaxWidth().padding(horizontal = 24.dp, vertical = 12.dp),
                    verticalAlignment = Alignment.CenterVertically) {
                    Column(Modifier.weight(1f).clickable(role = Role.Button, onClick = toPlayer)) {
                        Text(track.title, style = Tokens.type.displayMedium, maxLines = 2, overflow = TextOverflow.Ellipsis)
                        Text(track.artists.joinToString { it.name }, color = c.inkMuted, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    }
                    LikeButton(core, track)
                }
                Transport(core, playing, Modifier.padding(horizontal = 16.dp, vertical = 12.dp))
            } else {
                Column(Modifier.padding(horizontal = 24.dp, vertical = 16.dp), verticalArrangement = Arrangement.spacedBy(16.dp)) {
                    val empty = library.tracks == 0
                    Text(stringResource(if (empty) R.string.shell_start else R.string.shell_pick), style = Tokens.type.headlineLarge)
                    Button({ open(if (empty) RouteKind.Onboarding.route() else RouteKind.Tracks.route(text = "library")) }) {
                        Text(stringResource(if (empty) R.string.shell_add else R.string.shell_nav_library))
                    }
                }
            }
        }
        if (recent.isNotEmpty()) item {
            Text(stringResource(R.string.shell_rail_played), Modifier.padding(horizontal = 24.dp, vertical = 16.dp), style = Tokens.type.titleLarge)
            LazyRow(contentPadding = PaddingValues(horizontal = 24.dp, vertical = 8.dp), horizontalArrangement = Arrangement.spacedBy(14.dp)) {
                items(recent, key = { it.id }) { song ->
                    CoverCard(core, song.cover, song.title, song.artists.joinToString { it.name }, Modifier.width(124.dp)) {
                        core.dispatch(Intent.Queue(QueueIntent.Play(PlayTarget.Tracks(listOf(song.id)), Start.First, null)))
                    }
                }
            }
        }
    }
}
