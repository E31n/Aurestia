package dev.aurestia.aurestia

import androidx.activity.BackEventCompat
import androidx.activity.compose.LocalOnBackPressedDispatcherOwner
import androidx.activity.compose.PredictiveBackHandler
import androidx.compose.animation.ContentTransform
import androidx.compose.animation.EnterTransition
import androidx.compose.animation.ExitTransition
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.*
import androidx.compose.foundation.gestures.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.AbsoluteAlignment
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.blur
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusProperties
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.InputMode
import androidx.compose.ui.input.key.*
import androidx.compose.ui.layout.*
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalInputModeManager
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.*
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.navigation3.runtime.NavEntry
import androidx.navigation3.ui.NavDisplay
import dev.aurestia.bridge.*
import dev.aurestia.design.*
import dev.aurestia.feature.lyrics.LyricsScreen
import dev.aurestia.feature.player.*
import dev.aurestia.live.canPause
import dev.aurestia.live.rememberPlayhead
import kotlinx.coroutines.CancellationException

private enum class Tab(val icon: String, val label: Int, val root: RouteKind) {
    Lobby("home-smile", R.string.shell_nav_lobby, RouteKind.Home),
    Library("music-library-2", R.string.shell_nav_library, RouteKind.Tracks),
    Search("search", R.string.shell_nav_search, RouteKind.Search),
    Tools("widget-5", R.string.shell_more, RouteKind.Settings)
}

private fun tabFor(key: Any) = Tab.valueOf(key.toString().substringBefore('/'))

private fun pageSlide(direction: Int, reduced: Boolean): ContentTransform {
    if (reduced) return EnterTransition.None togetherWith ExitTransition.None
    val timing = tween<IntOffset>(durationMillis = 220)
    return slideInHorizontally(timing) { it * direction } togetherWith
        slideOutHorizontally(timing) { -it * direction }
}

@Composable
private fun ShellPages(
    tab: Tab,
    history: List<String>,
    back: () -> Unit,
    content: @Composable (RouteKind, Route?) -> Unit,
) {
    val reduced = Tokens.reduceMotion
    val forward = if (LocalLayoutDirection.current == LayoutDirection.Rtl) -1 else 1
    // Keep Lobby in the stack so predictive back can reveal it from a tab root.
    val keys = remember(tab, history) {
        buildList {
            add(Tab.Lobby.name)
            if (tab != Tab.Lobby) add(tab.name)
            history.forEachIndexed { i, route -> add("${tab.name}/$i/$route") }
        }
    }
    NavDisplay(
        backStack = keys,
        onBack = back,
        transitionSpec = {
            val from = tabFor(initialState.entries.last().contentKey)
            val to = tabFor(targetState.entries.last().contentKey)
            pageSlide(if (to < from) -forward else forward, reduced)
        },
        popTransitionSpec = { pageSlide(-forward, reduced) },
        predictivePopTransitionSpec = { edge ->
            val direction = when (edge) {
                BackEventCompat.EDGE_LEFT -> -1
                BackEventCompat.EDGE_RIGHT -> 1
                else -> -forward
            }
            pageSlide(direction, reduced)
        },
    ) { key ->
        NavEntry(key, contentKey = key) {
            // Both pages are composed during a slide. Each needs its own root.
            val route = remember(key) {
                if ('/' in key) contractJson.decodeFromString<Route>(key.substringAfter('/').substringAfter('/')) else null
            }
            content(tabFor(key).root, route)
        }
    }
}

private val playerRoutes = setOf(RouteKind.Player, RouteKind.Queue, RouteKind.Lyrics, RouteKind.Visualizer)

internal fun settlePlayer(progress: Float, velocity: Float) = when {
    velocity < -700f -> true
    velocity > 700f -> false
    else -> progress >= .5f
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun AppScaffold(core: CoreClient, registry: ScreenRegistry, incoming: Route? = null, consumed: () -> Unit = {}) {
    val c = Tokens.colors
    val reduced = Tokens.reduceMotion
    val theme by core.theme.collectAsStateWithLifecycle()
    val playback by core.playback.collectAsStateWithLifecycle()
    val messages = remember { SnackbarHostState() }
    var tab by rememberSaveable { mutableStateOf(Tab.Lobby) }
    var history by rememberSaveable { mutableStateOf(arrayListOf<String>()) }
    var expanded by rememberSaveable { mutableStateOf(false) }
    var initial by rememberSaveable { mutableStateOf(RouteKind.Player) }
    var drag by remember { mutableStateOf<Float?>(null) }
    val progress by animateFloatAsState(drag ?: if (expanded) 1f else 0f,
        Tokens.Motion.Snappy.spec(reduced || drag != null), label = "player")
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
    val home = tab == Tab.Lobby && history.isEmpty()
    val dispatcher = LocalOnBackPressedDispatcherOwner.current?.onBackPressedDispatcher
    val inputMode = LocalInputModeManager.current
    val backgroundFocus = remember { FocusRequester() }
    val playerFocus = remember { FocusRequester() }
    var restoreBackground by remember { mutableStateOf(false) }
    val track = playback.track
    val phone = LocalConfiguration.current.smallestScreenWidthDp < 600
    val typing = WindowInsets.isImeVisible
    val mini = !typing && (!home || phone) && track != null
    val density = LocalDensity.current
    var dockHeight by remember { mutableIntStateOf(0) }
    var miniRect by remember { mutableStateOf(Rect.Zero) }
    var largeRect by remember { mutableStateOf(Rect.Zero) }
    val moving = shown > 0f && shown < 1f
    val shared = moving && mini && largeRect.width > 0 && miniRect.width > 0 && initial == RouteKind.Player
    // Consume the IME before measuring the dock or any page with its own imePadding.
    BoxWithConstraints(Modifier.fillMaxSize().background(c.background).imePadding().onKeyEvent { event ->
        // Let fields and menus handle their keys first. Respect nested back handlers such as selection.
        if (dispatcher == null || (!expanded && home) || event.key != Key.Escape ||
            event.isAltPressed || event.isCtrlPressed || event.isMetaPressed || event.isShiftPressed) {
            false
        } else {
            if (event.type == KeyEventType.KeyUp) dispatcher.onBackPressed()
            true
        }
    }) {
        val height = constraints.maxHeight.toFloat().coerceAtLeast(1f)
        val wide = maxWidth >= 840.dp
        val dockDp = if (typing) 0.dp else with(density) { dockHeight.toDp() }
        val dragState = rememberDraggableState { delta ->
            drag = ((drag ?: shown) - delta / height).coerceIn(0f, 1f)
        }
        val slide = Modifier.draggable(dragState, Orientation.Vertical,
            onDragStarted = { if (!expanded) initial = RouteKind.Player }, onDragStopped = { velocity ->
            expanded = settlePlayer(drag ?: shown, velocity / density.density)
            drag = null
        })
        LaunchedEffect(expanded) {
            if (expanded) {
                restoreBackground = backgroundFocus.saveFocusedChild()
                if (restoreBackground || inputMode.inputMode == InputMode.Keyboard) playerFocus.requestFocus()
            } else if (restoreBackground) {
                backgroundFocus.restoreFocusedChild()
                restoreBackground = false
            }
        }
        ShellBackground(backgroundFocus, expanded, theme.backdrop != null) { source, sheet ->
            Box(Modifier.fillMaxSize().then(source)) {
                if (theme.backdrop != null && android.os.Build.VERSION.SDK_INT >= 31) {
                    Cover(core, theme.backdrop, Modifier.fillMaxSize().blur(36.dp), px = 192)
                    Box(Modifier.matchParentSize().background(c.veil))
                }
                val insets = if (typing) WindowInsets.safeDrawing else WindowInsets.safeDrawing.only(
                    WindowInsetsSides.Horizontal + WindowInsetsSides.Top)
                Box(Modifier.fillMaxSize().windowInsetsPadding(insets).padding(bottom = dockDp).background(c.background)
                    .then(if (expanded) Modifier.clearAndSetSemantics {} else Modifier)) {
                    ShellPages(tab, history, ::back) { root, route ->
                        Row(Modifier.fillMaxSize()) {
                            if (wide && route != null && route.kind !in listOf(
                                    RouteKind.Album, RouteKind.Artist, RouteKind.Playlist, RouteKind.Settings
                                )
                            ) {
                                Box(Modifier.width(320.dp)) { StartPage(core, root, registry, ::open, ::back) }
                            }
                            Box(Modifier.weight(1f).fillMaxHeight()) {
                                if (route == null) StartPage(core, root, registry, ::open, ::back)
                                else registry.Show(core, route, ::open, ::back)
                            }
                        }
                    }
                }
            }
            if (!typing) Column(Modifier.align(Alignment.BottomCenter).fillMaxWidth().onSizeChanged { dockHeight = it.height }
                .then(sheet).windowInsetsPadding(WindowInsets.systemBars.union(WindowInsets.displayCutout)
                    .only(WindowInsetsSides.Horizontal + WindowInsetsSides.Bottom))
                .then(if (expanded) Modifier.clearAndSetSemantics {} else Modifier)) {
                if (mini && track != null) MiniPlayer(core, playback, track,
                    Modifier.padding(horizontal = 12.dp, vertical = 4.dp)
                        .clip(RoundedCornerShape(19.dp)).background(c.surfaceRaised)
                        .testTag("mini-player").then(slide).focusOutline()
                        .clickable(role = Role.Button, onClickLabel = stringResource(R.string.shell_page_player)) {
                            initial = RouteKind.Player
                            expanded = true
                        },
                    Modifier.onGloballyPositioned { miniRect = it.boundsInRoot() }.graphicsLayer { alpha = if (shared) 0f else 1f })
                BottomTabs(tab) {
                    tab = it
                    history = arrayListOf()
                }
            }
        }
        if (shown > 0f || expanded || drag != null) {
            var playerLayer by remember { mutableStateOf<LayoutCoordinates?>(null) }
            Box(Modifier.fillMaxSize().focusRequester(playerFocus).focusProperties {
                onEnter = { if (!expanded) cancelFocusChange() }
            }.focusGroup().graphicsLayer {
                translationY = (1f - shown) * height
            }.onPlaced { playerLayer = it }.background(c.background)
                .then(slide).windowInsetsPadding(WindowInsets.safeDrawing)) {
                PlayerScreen(core, initial, { expanded = false }, { open(RouteKind.Tracks.route()) },
                    // Measure against the moving sheet, so the cover's target stays fixed during the slide.
                    artModifier = Modifier.onGloballyPositioned { art ->
                        playerLayer?.takeIf { it.isAttached }?.let {
                            largeRect = it.localBoundingBoxOf(art, clipBounds = false)
                        }
                    }
                        .graphicsLayer { alpha = if (shared) 0f else 1f },
                    onOpen = ::open,
                    lyrics = { LyricsScreen(it) })
            }
            if (shared && track != null) {
                Cover(core, track.cover, Modifier.align(AbsoluteAlignment.TopLeft)
                    .size(with(density) { largeRect.width.toDp() }).graphicsLayer {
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
    PredictiveBackHandler(enabled = expanded) { events ->
        try {
            events.collect { if (!reduced) drag = 1f - it.progress }
            back()
        } catch (e: CancellationException) { throw e }
        finally { drag = null }
    }
}

@Composable
private fun ShellBackground(
    focus: FocusRequester, expanded: Boolean, frosted: Boolean,
    content: @Composable BoxScope.(Modifier, Modifier) -> Unit,
) {
    // Clearing semantics alone doesn't stop Tab or D-pad navigation behind the player.
    Box(Modifier.fillMaxSize().focusRequester(focus).focusProperties {
        onEnter = { if (expanded) cancelFocusChange() }
    }.focusGroup()) {
        FrostedSurface(frosted) { source, sheet -> content(source, sheet) }
    }
}

@Composable
private fun BottomTabs(current: Tab, select: (Tab) -> Unit) {
    val c = Tokens.colors
    Row(Modifier.fillMaxWidth().selectableGroup()) {
        for (item in Tab.entries) {
            val selected = item == current
            Column(
                Modifier.weight(1f).sizeIn(minWidth = 48.dp, minHeight = 48.dp)
                    .focusOutline().selectable(selected, role = Role.Tab) { select(item) }
                    .padding(vertical = 8.dp),
                horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.spacedBy(4.dp),
            ) {
                Box(
                    Modifier.size(56.dp, 32.dp)
                        .then(if (selected) Modifier.background(c.accentSoft, CircleShape) else Modifier),
                    contentAlignment = Alignment.Center,
                ) {
                    AppIcon(item.icon, modifier = Modifier.size(22.dp), tint = if (selected) c.accent else c.inkMuted)
                }
                Text(
                    stringResource(item.label),
                    color = if (selected) c.accent else c.inkMuted,
                    style = Tokens.type.labelMedium,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
    }
}

@Composable
private fun MiniPlayer(core: CoreClient, playback: PlaybackSlice, track: Track, modifier: Modifier, cover: Modifier) {
    val c = Tokens.colors
    val playing = playback.status.canPause
    Box(modifier.fillMaxWidth()) {
        Row(Modifier.fillMaxWidth().padding(9.dp), verticalAlignment = Alignment.CenterVertically) {
            Cover(core, track.cover, Modifier.size(50.dp).then(cover).clip(RoundedCornerShape(10.dp)))
            Column(Modifier.weight(1f).padding(start = 12.dp, end = 4.dp)) {
                Text(track.title, style = Tokens.type.titleMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                Text(track.artists.joinToString { it.name }, color = c.inkMuted, style = Tokens.type.bodySmall,
                    maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
            if (LocalConfiguration.current.screenWidthDp >= 480) LikeButton(core, track)
            FilledIconButton({ core.control(PlaybackIntent.Toggle) }, Modifier.size(42.dp)) {
                AppIcon(if (playing) "pause" else "play", stringResource(if (playing) R.string.shell_pause else R.string.shell_play),
                    Modifier.size(19.dp))
            }
            IconButton({ core.control(PlaybackIntent.Next) }) {
                AppIcon("skip-next", stringResource(R.string.shell_next), Modifier.size(22.dp))
            }
        }
        if (playback.durationMs > 0) {
            val clock = rememberPlayhead(core, playback)
            Canvas(Modifier.align(Alignment.BottomStart).fillMaxWidth().height(3.dp).background(c.border)) {
                val fraction = (clock.value.toFloat() / playback.durationMs).coerceIn(0f, 1f)
                drawRect(c.accent, size = size.copy(width = size.width * fraction))
            }
        }
    }
}
