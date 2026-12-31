package dev.aurestia.feature.player

import androidx.compose.foundation.*
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.blur
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.aurestia.bridge.*
import dev.aurestia.design.*
import dev.aurestia.live.*
import kotlinx.serialization.json.JsonPrimitive
import kotlin.math.abs

enum class PlayerLayout(val label: Int) {
    Focus(R.string.player_focus), Lyrics(R.string.now_playing_lyrics), Queue(R.string.queue_title),
    Stage(R.string.now_playing_open_visualiser), Poster(R.string.player_poster)
}

fun registerPlayer(registry: ScreenRegistry, lyrics: @Composable (CoreClient) -> Unit) {
    for (kind in listOf(RouteKind.Player, RouteKind.Lyrics, RouteKind.Queue, RouteKind.Visualizer)) {
        registry.register(kind) { core, route, open, back ->
        PlayerScreen(core, route.kind, back, { open(RouteKind.Tracks.route()) }, onOpen = open, lyrics = lyrics)
        }
    }
}

private val layoutKey = SettingKey.Ui("android.player.layout")
internal fun initialLayout(kind: RouteKind, saved: String?) = when (kind) {
    RouteKind.Lyrics -> PlayerLayout.Lyrics
    RouteKind.Queue -> PlayerLayout.Queue
    RouteKind.Visualizer -> PlayerLayout.Stage
    else -> PlayerLayout.entries.find { it.name == saved } ?: PlayerLayout.Focus
}

@Composable
fun PlayerScreen(core: CoreClient, initial: RouteKind, onClose: () -> Unit, onLibrary: () -> Unit,
                 modifier: Modifier = Modifier, artModifier: Modifier = Modifier,
                 onOpen: ((Route) -> Unit)? = null,
                 lyrics: @Composable (CoreClient) -> Unit) {
    val playback by core.playback.collectAsStateWithLifecycle()
    val track = playback.track
    var layout by rememberSaveable(initial) {
        mutableStateOf(initialLayout(initial, (core.settings.value.values[layoutKey] as? JsonPrimitive)?.content))
    }
    fun choose(value: PlayerLayout) {
        layout = value
        core.dispatch(Intent.Settings(SettingsIntent.Set(layoutKey, JsonPrimitive(value.name))))
    }
    var options by rememberSaveable { mutableStateOf(false) }
    var nerds by rememberSaveable { mutableStateOf(false) }
    var output by rememberSaveable { mutableStateOf(false) }
    val stage = rememberSpectrumSettings(core)
    val stageClock = remember { SpectrumClock() }
    val c = Tokens.colors
    val active = playback.status.canPause
    val panel = layout == PlayerLayout.Lyrics || layout == PlayerLayout.Queue
    val poster = layout == PlayerLayout.Poster
    BoxWithConstraints(modifier.fillMaxSize().background(Brush.verticalGradient(
        0f to c.accentSoft, .65f to c.background,
    ))) {
        val wide = maxWidth >= 840.dp || (maxHeight < 480.dp && maxWidth > 550.dp)
        val compact = maxHeight < 640.dp
        val immersive = layout == PlayerLayout.Stage && !wide && !compact
        var transportVisible by rememberSaveable { mutableStateOf(false) }
        val stageColors = if (layout == PlayerLayout.Stage && track != null) {
            StageBackdrop(core, track.cover, stage.value, stageClock, Modifier.matchParentSize())
        } else null
        if (stageColors == null && track?.cover != null && android.os.Build.VERSION.SDK_INT >= 31 && !poster) {
            Cover(core, track.cover, Modifier.matchParentSize().blur(60.dp).graphicsLayer { alpha = .18f }, px = 192)
        }
        if (poster && track != null) {
            Cover(core, track.cover, Modifier.fillMaxWidth().align(Alignment.TopCenter), px = 1280)
            Box(Modifier.matchParentSize().background(Brush.verticalGradient(listOf(c.veil, c.background))))
        }
        Column(Modifier.fillMaxSize()) {
            Row(Modifier.fillMaxWidth().padding(horizontal = 12.dp).heightIn(min = 56.dp)
                .pointerInput(layout) {
                    var dx = 0f
                    detectHorizontalDragGestures(onDragStart = { dx = 0f }, onDragEnd = {
                        if (abs(dx) > size.width * .18f) {
                            val layouts = PlayerLayout.entries
                            choose(layouts[(layout.ordinal + (if (dx < 0) 1 else -1) + layouts.size) % layouts.size])
                        }
                    }) { change, distance -> change.consume(); dx += distance }
                },
                verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.SpaceBetween) {
                IconButton(onClose) { AppIcon("alt-arrow-down", stringResource(R.string.player_hide)) }
                when {
                    layout == PlayerLayout.Focus && track != null ->
                        FormatButton(playback, Modifier.weight(1f, fill = false)) { output = true }
                    layout == PlayerLayout.Lyrics && track != null ->
                        PlayingHeader(core, track, Modifier.weight(1f)) { choose(PlayerLayout.Focus) }
                    layout == PlayerLayout.Queue -> QueueTitle(core, Modifier.weight(1f))
                    immersive -> {
                        Spacer(Modifier.weight(1f))
                        IconToggleButton(transportVisible, { transportVisible = it }) {
                            AppIcon("headphones-round", stringResource(R.string.player_stage_controls))
                        }
                    }
                    else -> Text(stringResource(if (layout == PlayerLayout.Focus) R.string.player_title else layout.label),
                        style = Tokens.type.titleMedium, maxLines = 1, overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.weight(1f, fill = false))
                }
                IconButton({ options = true }) {
                    AppIcon("menu-dots", stringResource(R.string.now_playing_more), Modifier.graphicsLayer { rotationZ = 90f })
                }
            }
            if (track == null && layout != PlayerLayout.Queue) {
                EmptyState(stringResource(R.string.now_playing_empty_title), stringResource(R.string.now_playing_empty_help)) {
                    Button(onLibrary) { Text(stringResource(R.string.now_playing_open_library)) }
                }
                return@Column
            }
            val body: @Composable () -> Unit = {
                when (layout) {
                    PlayerLayout.Lyrics -> lyrics(core)
                    PlayerLayout.Queue -> QueueScreen(core)
                    PlayerLayout.Stage -> if (track != null && stageColors != null) {
                        VisualizerStage(core, track, playback, stage, immersive, stageColors, stageClock)
                    }
                    PlayerLayout.Focus -> if (track != null) {
                        Artwork(core, track, artModifier.clickable(
                            onClickLabel = stringResource(R.string.now_playing_open_visualiser),
                        ) { choose(PlayerLayout.Stage) })
                    }
                    PlayerLayout.Poster -> if (track != null) Artwork(core, track, artModifier, poster = true)
                }
            }
            val controls: @Composable ColumnScope.() -> Unit = {
                if (track != null) {
                    if ((!panel || wide) && !immersive) {
                        TrackDetails(core, track, playback.version, compact, poster, onOpen)
                    }
                    if (nerds) Text(nerdLine(playback), Modifier.padding(horizontal = 24.dp),
                        style = Tokens.type.bodySmall, color = c.inkMuted, maxLines = 2, overflow = TextOverflow.Ellipsis)
                    if (!immersive || transportVisible) {
                        PlayerSeek(core, playback, Modifier.padding(horizontal = 24.dp))
                        Transport(core, active, Modifier.padding(horizontal = 12.dp,
                            vertical = if (compact || panel || immersive) 6.dp else 18.dp), player = true)
                    }
                    PlayerSwitcher(layout, ::choose)
                }
            }
            if (wide) {
                Row(Modifier.fillMaxSize(), verticalAlignment = Alignment.CenterVertically) {
                    Box(Modifier.weight(1f).fillMaxHeight(), contentAlignment = Alignment.Center) { body() }
                    if (track != null) Column(Modifier.weight(1f).verticalScroll(rememberScrollState()),
                        horizontalAlignment = Alignment.CenterHorizontally) {
                        if (panel && !compact) Cover(core, track.cover, Modifier.widthIn(max = 320.dp).fillMaxWidth(), px = 768)
                        controls()
                    }
                }
            } else {
                Box(Modifier.weight(1f).fillMaxWidth(), contentAlignment = Alignment.Center) { body() }
                controls()
            }
        }
    }
    if (options || output) PlayerOptions(core, playback, layout, ::choose, output, nerds,
        { nerds = it }, stage) { options = false; output = false }
}

@Composable
private fun Artwork(core: CoreClient, track: Track, artModifier: Modifier, poster: Boolean = false) {
    val haptic = LocalHapticFeedback.current
    val reduced = Tokens.reduceMotion
    var x by remember(track.id) { mutableFloatStateOf(0f) }
    BoxWithConstraints(Modifier.fillMaxSize().padding(horizontal = 24.dp, vertical = 12.dp), contentAlignment = Alignment.Center) {
        val swipe = Modifier.size(minOf(maxWidth, maxHeight)).graphicsLayer {
            translationX = if (reduced) 0f else x * .55f
            rotationZ = if (reduced) 0f else 4 * x / size.width.coerceAtLeast(1f)
        }.clip(RoundedCornerShape(24.dp)).pointerInput(track.id) {
            var armed = false
            detectHorizontalDragGestures(onDragCancel = { x = 0f; armed = false }, onDragEnd = {
                if (armed) core.control(if (x < 0) PlaybackIntent.Next else PlaybackIntent.Previous)
                x = 0f
                armed = false
            }) { change, delta ->
                change.consume()
                x += delta
                val crossed = abs(x) > size.width * .28f
                if (crossed && !armed) haptic.performHapticFeedback(HapticFeedbackType.LongPress)
                armed = crossed
            }
        }
        if (poster) Box(swipe) else Cover(core, track.cover, swipe.then(artModifier), track.album?.title ?: track.title, px = 1024)
    }
}
