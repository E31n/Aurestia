package dev.aurestia.aurestia

import androidx.activity.compose.PredictiveBackHandler
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.*
import androidx.compose.foundation.gestures.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.blur
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.*
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.*
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.navigation3.runtime.NavEntry
import androidx.navigation3.ui.NavDisplay
import dev.aurestia.bridge.*
import dev.aurestia.design.*
import dev.aurestia.feature.lyrics.LyricsScreen
import dev.aurestia.feature.player.*
import kotlinx.coroutines.CancellationException

private enum class Tab(val icon: String, val label: Int, val root: RouteKind) {
    Lobby("home-smile", R.string.shell_nav_lobby, RouteKind.Home),
    Library("music-library-2", R.string.shell_nav_library, RouteKind.Tracks),
    Search("search", R.string.shell_nav_search, RouteKind.Search),
    More("menu-dots", R.string.shell_more, RouteKind.Settings)
}

private val playerRoutes = setOf(RouteKind.Player, RouteKind.Queue, RouteKind.Lyrics, RouteKind.Visualizer)

internal fun settlePlayer(progress: Float, velocity: Float) = when {
    velocity < -700f -> true
    velocity > 700f -> false
    else -> progress >= .5f
}

@Composable
fun AppScaffold(core: CoreClient, registry: ScreenRegistry, incoming: Route? = null, consumed: () -> Unit = {}) {
    val c = Tokens.colors
    val theme by core.theme.collectAsStateWithLifecycle()
    val playback by core.playback.collectAsStateWithLifecycle()
    val messages = remember { SnackbarHostState() }
    var tab by rememberSaveable { mutableStateOf(Tab.Lobby) }
    var history by rememberSaveable { mutableStateOf(arrayListOf<String>()) }
    var expanded by rememberSaveable { mutableStateOf(false) }
    var initial by rememberSaveable { mutableStateOf(RouteKind.Player) }
    var drag by remember { mutableStateOf<Float?>(null) }
    val progress by animateFloatAsState(drag ?: if (expanded) 1f else 0f,
        Tokens.Motion.Snappy.spec(Tokens.reduceMotion || drag != null), label = "player")
    val shown = drag ?: progress.coerceIn(0f, 1f)
    fun back() {
        if (expanded) expanded = false
        else if (history.isNotEmpty()) history = ArrayList(history.dropLast(1))
        else tab = Tab.Lobby
    }
    fun open(route: Route) {
        if (route.kind in playerRoutes) {
            initial = route.kind
            expanded = true
        } else {
            expanded = false
            if (route.kind == RouteKind.Home) {
                history = arrayListOf()
                tab = Tab.Lobby
            } else {
                val next = contractJson.encodeToString(route)
                if (history.lastOrNull() != next) history = ArrayList(history + next)
            }
        }
    }
    LaunchedEffect(incoming) { incoming?.let { open(it); consumed() } }
    Requests(core, messages, ::open)
    val root = tab.root
    val home = tab == Tab.Lobby && history.isEmpty()
    val track = playback.track
    val mini = !home && track != null
    val density = LocalDensity.current
    var dockHeight by remember { mutableIntStateOf(0) }
    var miniRect by remember { mutableStateOf(Rect.Zero) }
    var largeRect by remember { mutableStateOf(Rect.Zero) }
    val moving = shown > 0f && shown < 1f
    val shared = moving && mini && largeRect.width > 0 && miniRect.width > 0 && initial == RouteKind.Player
    BoxWithConstraints(Modifier.fillMaxSize().background(c.background)) {
        val height = constraints.maxHeight.toFloat().coerceAtLeast(1f)
        val wide = maxWidth >= 840.dp
        val dockDp = with(density) { dockHeight.toDp() }
        val dragState = rememberDraggableState { delta ->
            drag = ((drag ?: shown) - delta / height).coerceIn(0f, 1f)
        }
        val slide = Modifier.draggable(dragState, Orientation.Vertical,
            onDragStarted = { if (!expanded) initial = RouteKind.Player }, onDragStopped = { velocity ->
            expanded = settlePlayer(drag ?: shown, velocity / density.density)
            drag = null
        })
        FrostedSurface(theme.backdrop != null) { source, sheet ->
            Box(Modifier.fillMaxSize().then(source)) {
                if (theme.backdrop != null && android.os.Build.VERSION.SDK_INT >= 31) {
                    Cover(core, theme.backdrop, Modifier.fillMaxSize().blur(36.dp), px = 192)
                    Box(Modifier.matchParentSize().background(c.veil))
                }
                Box(Modifier.fillMaxSize().windowInsetsPadding(WindowInsets.safeDrawing.only(
                    WindowInsetsSides.Horizontal + WindowInsetsSides.Top)).padding(bottom = dockDp).background(c.background)
                    .then(if (expanded) Modifier.clearAndSetSemantics {} else Modifier)) {
                    val keys = remember(root, history) { listOf(root.name) + history.mapIndexed { i, route -> "$i/$route" } }
                    NavDisplay(backStack = keys, onBack = { back() }, entryProvider = { key ->
                        NavEntry(key) {
                            val route = if ('/' in key) contractJson.decodeFromString<Route>(key.substringAfter('/')) else null
                            Row(Modifier.fillMaxSize()) {
                                if (wide && route != null && route.kind !in listOf(RouteKind.Album, RouteKind.Artist, RouteKind.Playlist, RouteKind.Settings)) Box(Modifier.width(320.dp)) {
                                    StartPage(core, root, registry, ::open, ::back)
                                }
                                Box(Modifier.weight(1f).fillMaxHeight()) {
                                    if (route == null) StartPage(core, root, registry, ::open, ::back)
                                    else registry.Show(core, route, ::open, ::back)
                                }
                            }
                        }
                    })
                }
            }
            Column(Modifier.align(Alignment.BottomCenter).fillMaxWidth().onSizeChanged { dockHeight = it.height }
                .then(sheet).windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Horizontal + WindowInsetsSides.Bottom))
                .then(if (expanded) Modifier.clearAndSetSemantics {} else Modifier)) {
                if (mini && track != null) MiniPlayer(core, playback, track,
                    Modifier.then(slide).clickable(role = Role.Button, onClickLabel = stringResource(R.string.shell_page_player)) {
                        initial = RouteKind.Player
                        expanded = true
                    }, Modifier.onGloballyPositioned { miniRect = it.boundsInRoot() }.graphicsLayer { alpha = if (shared) 0f else 1f })
                Row(Modifier.fillMaxWidth().selectableGroup()) {
                    for (item in Tab.entries) {
                        val selected = tab == item
                        val tint = if (selected) c.accent else c.inkMuted
                        Column(Modifier.weight(1f).selectable(selected, role = Role.Tab) {
                            tab = item
                            history = arrayListOf()
                        }.padding(vertical = 10.dp), horizontalAlignment = Alignment.CenterHorizontally,
                            verticalArrangement = Arrangement.spacedBy(4.dp)) {
                            AppIcon(item.icon, tint = tint)
                            Text(stringResource(item.label), color = tint, style = Tokens.type.labelSmall,
                                maxLines = 1, overflow = TextOverflow.Ellipsis)
                        }
                    }
                }
            }
        }
        if (shown > 0f || expanded || drag != null) {
            Box(Modifier.fillMaxSize().graphicsLayer {
                alpha = shown
                translationY = if (shared) 0f else (1f - shown) * height * .16f
            }.background(c.background)
                .then(slide).windowInsetsPadding(WindowInsets.safeDrawing)) {
                PlayerScreen(core, initial, { expanded = false }, { open(RouteKind.Tracks.route()) },
                    artModifier = Modifier.onGloballyPositioned { largeRect = it.boundsInRoot() }
                        .graphicsLayer { alpha = if (shared) 0f else 1f },
                    lyrics = { LyricsScreen(it) })
            }
            if (shared && track != null) {
                Cover(core, track.cover, Modifier.size(with(density) { largeRect.width.toDp() }).graphicsLayer {
                    transformOrigin = TransformOrigin(0f, 0f)
                    translationX = miniRect.left + (largeRect.left - miniRect.left) * shown
                    translationY = miniRect.top + (largeRect.top - miniRect.top) * shown
                    scaleX = shown + (1 - shown) * miniRect.width / largeRect.width
                    scaleY = scaleX
                }, px = 1024)
            }
        } else if (largeRect != Rect.Zero) SideEffect { largeRect = Rect.Zero }
        Notices(messages, Modifier.align(Alignment.BottomCenter).padding(bottom = if (expanded) 40.dp else dockDp))
    }
    PredictiveBackHandler(enabled = expanded || (tab != Tab.Lobby && history.isEmpty())) { events ->
        try {
            events.collect { if (expanded) drag = 1f - it.progress }
            back()
        } catch (e: CancellationException) { throw e }
        finally { drag = null }
    }
}

@Composable
private fun MiniPlayer(core: CoreClient, playback: PlaybackSlice, track: Track, modifier: Modifier, cover: Modifier) {
    Column(modifier.fillMaxWidth()) {
        LinearProgressIndicator(progress = { (playback.positionMs.toFloat() / playback.durationMs.coerceAtLeast(1)).coerceIn(0f, 1f) },
            modifier = Modifier.fillMaxWidth().height(3.dp), color = Tokens.colors.accent,
            trackColor = Tokens.colors.accent.copy(alpha = .14f), drawStopIndicator = {})
        Row(Modifier.fillMaxWidth().padding(start = 20.dp, end = 8.dp, top = 12.dp, bottom = 12.dp),
            verticalAlignment = Alignment.CenterVertically) {
            Cover(core, track.cover, Modifier.size(48.dp).then(cover))
            Column(Modifier.weight(1f).padding(horizontal = 12.dp)) {
                Text(track.title, style = Tokens.type.titleMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                Text(track.artists.joinToString { it.name }, color = Tokens.colors.inkMuted, style = Tokens.type.bodyMedium,
                    maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
            LikeButton(core, track)
            PlayButton(core, playback.status == PlayStatus.Playing, large = false)
            IconButton({ core.control(PlaybackIntent.Next) }) { AppIcon("skip-next", stringResource(R.string.shell_next)) }
        }
    }
}
