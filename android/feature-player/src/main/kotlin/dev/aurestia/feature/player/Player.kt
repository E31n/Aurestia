package dev.aurestia.feature.player

import androidx.compose.foundation.*
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.layout.*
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
    Stage(R.string.player_stage), Poster(R.string.player_poster)
}

fun registerPlayer(registry: ScreenRegistry, lyrics: @Composable (CoreClient) -> Unit) {
    for (kind in listOf(RouteKind.Player, RouteKind.Lyrics, RouteKind.Queue, RouteKind.Visualizer)) {
        registry.register(kind) { core, route, open, back ->
            PlayerScreen(core, route.kind, back, { open(RouteKind.Tracks.route()) }, lyrics = lyrics)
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
    val c = Tokens.colors
    val playing = playback.status == PlayStatus.Playing
    val panel = layout == PlayerLayout.Lyrics || layout == PlayerLayout.Queue
    val poster = layout == PlayerLayout.Poster
    BoxWithConstraints(modifier.fillMaxSize().background(Brush.verticalGradient(listOf(c.accentSoft, c.background)))) {
        val wide = maxWidth >= 840.dp || (maxHeight < 480.dp && maxWidth > 550.dp)
        val compact = maxHeight < 620.dp
        if (track?.cover != null && android.os.Build.VERSION.SDK_INT >= 31 && !poster) {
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
                Text(stringResource(if (layout == PlayerLayout.Focus) R.string.player_title else layout.label),
                    style = Tokens.type.titleMedium, maxLines = 1, overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f, fill = false))
                IconButton({ options = true }) { AppIcon("menu-dots", stringResource(R.string.now_playing_more)) }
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
                    PlayerLayout.Stage -> Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                        Spectrum(playing, stage.value, Modifier.fillMaxSize().padding(20.dp))
                        if (stage.value.style == SpectrumStyle.Ring && track != null)
                            Cover(core, track.cover, Modifier.fillMaxSize(.26f).clip(androidx.compose.foundation.shape.CircleShape), px = 512)
                    }
                    PlayerLayout.Focus -> if (track != null) {
                        Artwork(core, track, artModifier)
                    }
                    PlayerLayout.Poster -> if (track != null) Artwork(core, track, artModifier, poster = true)
                }
            }
            val controls: @Composable ColumnScope.() -> Unit = {
                if (track != null) {
                    if (compact && !panel) Text(track.title, style = Tokens.type.titleMedium,
                        modifier = Modifier.padding(horizontal = 24.dp), maxLines = 1, overflow = TextOverflow.Ellipsis)
                    if ((!panel || wide) && !compact) {
                        Row(Modifier.fillMaxWidth().padding(horizontal = 24.dp, vertical = 12.dp),
                            verticalAlignment = Alignment.CenterVertically) {
                            Column(Modifier.weight(1f)) {
                                Text(track.title, style = if (poster) Tokens.type.displayLarge else Tokens.type.headlineLarge,
                                    maxLines = 1, overflow = TextOverflow.Ellipsis)
                                Text(track.artists.joinToString { it.name }, color = c.inkMuted,
                                    maxLines = 1, overflow = TextOverflow.Ellipsis)
                            }
                            LikeButton(core, track)
                        }
                    }
                    if (nerds) Text(nerdLine(playback), Modifier.padding(horizontal = 24.dp),
                        style = Tokens.type.bodySmall, color = c.inkMuted, maxLines = 2, overflow = TextOverflow.Ellipsis)
                    PlayerSeek(core, playback, Modifier.padding(horizontal = 24.dp))
                    Transport(core, playing, Modifier.padding(horizontal = 12.dp, vertical = if (compact) 4.dp else 18.dp))
                    Row(Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = if (compact) 0.dp else 12.dp),
                        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.SpaceBetween) {
                        TextButton({ output = true }, Modifier.weight(1f, fill = false)) {
                            AppIcon("headphones-round")
                            Spacer(Modifier.width(8.dp))
                            Text(playback.output?.name ?: stringResource(R.string.player_output), maxLines = 1, overflow = TextOverflow.Ellipsis)
                        }
                        for ((target, icon) in listOf(PlayerLayout.Lyrics to "chat-square-quote",
                            PlayerLayout.Stage to "soundwave", PlayerLayout.Queue to "playlist")) {
                            IconToggleButton(layout == target, { choose(if (it) target else PlayerLayout.Focus) }) {
                                AppIcon(icon, stringResource(target.label))
                            }
                        }
                    }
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
        }.clip(Tokens.shapes.large).pointerInput(track.id) {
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
