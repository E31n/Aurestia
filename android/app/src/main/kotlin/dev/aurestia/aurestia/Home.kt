package dev.aurestia.aurestia

import androidx.compose.animation.core.*
import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalConfiguration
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
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.aurestia.home.blocks.Blocks
import dev.aurestia.home.stage.LobbyStage
import dev.aurestia.home.stage.visibleTiles
import dev.aurestia.home.stage.preferSpacious
import androidx.compose.foundation.shape.RoundedCornerShape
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
    val home by core.home.collectAsStateWithLifecycle()
    val lifecycle by LocalLifecycleOwner.current.lifecycle.currentStateFlow.collectAsState()
    val active = lifecycle.isAtLeast(Lifecycle.State.RESUMED)
    var simple by rememberSaveable { mutableStateOf(false) }
    var hidden by rememberSaveable(home.doc.id) { mutableStateOf(false) }
    // The shell owns request acknowledgment. React only to the front request
    // and honor the same app grant as the desktop command.
    val pending by core.requests.collectAsStateWithLifecycle()
    val first = pending.firstOrNull()
    LaunchedEffect(first?.id) {
        val command = first?.value as? UiRequest.Command ?: return@LaunchedEffect
        if (command.id == "home.hideTiles" && command.grants?.contains(Permission.Do("app")) != false) {
            hidden = true
        }
    }
    val scale = LocalDensity.current.fontScale
    BoxWithConstraints(Modifier.fillMaxSize()) {
        val portrait = maxHeight > maxWidth
        val wide = !portrait && maxWidth >= 600.dp
        val layout = if (portrait) home.doc.layouts.portrait else home.doc.layouts.landscape
        val usable = remember(layout, home.doc.schema) {
            home.doc.schema == 1 && layout.visibleTiles().isNotEmpty()
        }
        val barHeight = if (wide) 56f else 124f
        val tight = preferSpacious(layout, portrait, maxWidth.value,
            (maxHeight.value - barHeight).coerceAtLeast(1f), scale)
        var spacious by rememberSaveable(home.doc.id, portrait, tight) { mutableStateOf(tight) }
        var options by remember { mutableStateOf(false) }
        val menu: @Composable () -> Unit = {
            Box {
                IconButton({ options = true }) {
                    AppIcon("widget-5", stringResource(R.string.lobby_options))
                }
                DropdownMenu(options, { options = false }) {
                    DropdownMenuItem(text = { Text(stringResource(R.string.shell_page_recent)) },
                        leadingIcon = { AppIcon("history") }, onClick = {
                            options = false
                            open(RouteKind.Recent.route())
                        })
                    DropdownMenuItem(text = { Text(stringResource(R.string.lobby_customise)) },
                        leadingIcon = { AppIcon("tuning-3") }, onClick = {
                            options = false
                            open(RouteKind.Customise.route())
                        })
                    if (usable && !simple) {
                        if (!hidden) DropdownMenuItem(
                            text = { Text(stringResource(if (spacious) R.string.lobby_original else R.string.lobby_spacious)) },
                            leadingIcon = { AppIcon(if (spacious) "widget-5" else "list") },
                            onClick = { spacious = !spacious; options = false })
                        DropdownMenuItem(
                            text = { Text(stringResource(if (hidden) R.string.lobby_show else R.string.lobby_hide)) },
                            leadingIcon = { AppIcon(if (hidden) "eye" else "eye-closed") },
                            onClick = { hidden = !hidden; options = false })
                        DropdownMenuItem(
                            text = { Text(stringResource(R.string.lobby_simple)) }, leadingIcon = { AppIcon("vinyl") },
                            onClick = { simple = true; options = false })
                    } else if (usable) {
                        DropdownMenuItem(text = { Text(stringResource(R.string.lobby_return)) },
                            leadingIcon = { AppIcon("home-smile") }, onClick = { simple = false; options = false })
                    }
                    if (home.scene is ArtState.Fallback || home.hero is ArtState.Fallback ||
                        home.pictures.values.any { it is ArtState.Fallback }) {
                        DropdownMenuItem(text = { Text(stringResource(R.string.lobby_retry)) },
                            leadingIcon = { AppIcon("refresh") }, onClick = {
                                options = false
                                core.dispatch(Intent.Home(HomeIntent.RetryArt))
                            })
                    }
                    if (home.presets.isNotEmpty()) HorizontalDivider()
                    for (preset in home.presets) {
                        DropdownMenuItem(text = { Text(preset.name) },
                            leadingIcon = { if (preset.active) AppIcon("check", tint = Tokens.colors.accent) },
                            onClick = {
                                options = false
                                simple = false
                                hidden = false
                                if (!preset.active) core.dispatch(Intent.Home(HomeIntent.Apply(preset.id)))
                            })
                    }
                }
            }
        }
        if (simple || !usable) {
            FallbackLobby(core, open, menu)
        } else {
            Column(Modifier.fillMaxSize()) {
                Row(Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 4.dp),
                    verticalAlignment = Alignment.CenterVertically) {
                    AppIcon("aurestia-star", modifier = Modifier.size(28.dp), tint = Tokens.colors.accent)
                    Text(stringResource(R.string.app_name),
                        Modifier.then(if (wide) Modifier.widthIn(max = 180.dp) else Modifier.weight(1f)).padding(start = 10.dp),
                        style = Tokens.type.titleLarge, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    if (wide) LobbyTransport(core, open, Modifier.weight(1f).padding(horizontal = 12.dp))
                    if (hidden) IconButton({ hidden = false }) {
                        AppIcon("eye", stringResource(R.string.lobby_show))
                    }
                    menu()
                    IconButton({ open(RouteKind.Settings.route()) }) {
                        AppIcon("settings", stringResource(R.string.shell_page_settings))
                    }
                }
                LobbyStage(core, home, portrait, spacious, hidden, active,
                    Modifier.fillMaxWidth().weight(1f)) { context, frame -> Blocks(context, frame) }
                if (!wide) {
                    Surface(
                        modifier = Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 6.dp),
                        shape = RoundedCornerShape(18.dp),
                        color = Tokens.colors.accentSoft,
                    ) {
                        LobbyTransport(core, open, Modifier.fillMaxWidth().padding(start = 10.dp, end = 4.dp, top = 4.dp, bottom = 4.dp))
                    }
                }
            }
        }
    }
}

@Composable
private fun LobbyTransport(core: CoreClient, open: (Route) -> Unit, modifier: Modifier) {
    val playback by core.playback.collectAsStateWithLifecycle()
    val track = playback.track
    Row(modifier.heightIn(min = 48.dp), verticalAlignment = Alignment.CenterVertically) {
        if (track == null) {
            val library by core.library.collectAsStateWithLifecycle()
            val empty = library.tracks == 0
            TextButton({ open(if (empty) RouteKind.Onboarding.route() else RouteKind.Tracks.route(text = "library")) },
                Modifier.weight(1f)) {
                AppIcon(if (empty) "add" else "music-library-2")
                Spacer(Modifier.width(8.dp))
                Text(stringResource(if (empty) R.string.shell_add else R.string.shell_nav_library),
                    maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
            if (!empty) PlayButton(core, false, large = false)
        } else {
            Row(Modifier.weight(1f).heightIn(min = 48.dp).clickable(role = Role.Button,
                onClickLabel = stringResource(R.string.shell_page_player)) { open(RouteKind.Player.route()) },
                verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                Cover(core, track.cover, Modifier.size(42.dp).clip(RoundedCornerShape(9.dp)))
                Column(Modifier.weight(1f)) {
                    Text(track.title, maxLines = 1, overflow = TextOverflow.Ellipsis, style = Tokens.type.titleSmall)
                    if (LocalDensity.current.fontScale < 1.4f) Text(track.artists.joinToString { it.name },
                        color = Tokens.colors.inkMuted, maxLines = 1, overflow = TextOverflow.Ellipsis, style = Tokens.type.bodySmall)
                }
            }
            if (LocalConfiguration.current.screenWidthDp >= 360) LikeButton(core, track)
            PlayButton(core, playback.status in listOf(PlayStatus.Playing, PlayStatus.Buffering, PlayStatus.Loading), large = false)
            IconButton({ core.control(PlaybackIntent.Next) }) { AppIcon("skip-next", stringResource(R.string.lobby_next)) }
        }
    }
}

@Composable
private fun FallbackLobby(core: CoreClient, open: (Route) -> Unit, menu: @Composable () -> Unit) {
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
                menu()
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
