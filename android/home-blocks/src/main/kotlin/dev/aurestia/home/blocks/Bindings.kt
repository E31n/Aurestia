package dev.aurestia.home.blocks

import androidx.compose.foundation.layout.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import dev.aurestia.bridge.*
import dev.aurestia.design.AppIcon
import dev.aurestia.home.stage.TileContext
import dev.aurestia.live.rememberPlayhead
import dev.aurestia.live.seek
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlin.math.roundToInt

private val Bind.area get() = when (this) {
    Bind.Shuffle, Bind.Repeat -> "queue"
    Bind.Liked -> "library"
    Bind.Eq, Bind.Crossfade, is Bind.Ambient -> "sound"
    Bind.Volume, Bind.Position, Bind.Speed, Bind.Pitch, Bind.Muted, Bind.Autoplay -> "playback"
}

// A frame is not an authorization. Check the latest installed grant again at
// commit time, including at the end of a drag that began before a revocation.
private fun TileContext.granted(area: String) = core.widgets.value.installed.any {
    it.id == tile.widget && it.state == WidgetState.Ready && Permission.Do(area) in it.grants
}

@Composable
private fun Bind.label(one: Boolean = false) = when (this) {
    Bind.Volume -> stringResource(R.string.block_volume)
    Bind.Position -> stringResource(R.string.block_position)
    Bind.Speed -> stringResource(R.string.block_speed)
    Bind.Pitch -> stringResource(R.string.block_pitch)
    Bind.Crossfade -> stringResource(R.string.block_crossfade)
    Bind.Shuffle -> stringResource(R.string.block_shuffle)
    Bind.Repeat -> stringResource(if (one) R.string.block_repeat_one else R.string.block_repeat)
    Bind.Liked -> stringResource(R.string.block_like)
    Bind.Muted -> stringResource(R.string.block_mute)
    Bind.Eq -> stringResource(R.string.block_eq)
    Bind.Autoplay -> stringResource(R.string.block_autoplay)
    is Bind.Ambient -> stringResource(R.string.block_ambient, sound)
}

private fun PlaybackSlice.ambientChange(sound: String, volume: Float?): PlaybackIntent {
    val layers = ambient.toMutableList()
    val index = layers.indexOfFirst { it.sound == sound }
    if (volume == null) layers.removeAll { it.sound == sound }
    else if (index < 0) layers.add(AmbientLayer(sound, volume))
    else layers[index] = AmbientLayer(sound, volume)
    return PlaybackIntent.SetAmbient(layers)
}

private fun TileContext.toggle(of: Bind, next: Boolean, play: Long) {
    if (!granted(of.area)) return
    val p = core.playback.value
    val intent = when (of) {
        Bind.Shuffle -> Intent.Queue(QueueIntent.SetShuffle(if (next) ShuffleMode.Tracks else ShuffleMode.Off))
        Bind.Repeat -> Intent.Queue(QueueIntent.SetRepeat(when (core.queue.value.repeat) {
            RepeatMode.Off -> RepeatMode.All
            RepeatMode.All -> RepeatMode.One
            RepeatMode.One -> RepeatMode.Off
        }))
        Bind.Liked -> {
            if (play != p.play) return
            val id = p.track?.id ?: return
            Intent.Library(LibraryIntent.SetLiked(PlayTarget.Tracks(listOf(id)), next))
        }
        Bind.Muted -> Intent.Playback(PlaybackIntent.SetMuted(next))
        Bind.Eq -> {
            val sound = core.sound.value
            val curve = sound.eqProfiles.find { it.id == sound.activeEq }?.curve ?: EqCurve(0f, emptyList())
            Intent.Playback(PlaybackIntent.SetEq(if (next) curve else null))
        }
        Bind.Autoplay -> Intent.Settings(SettingsIntent.Set(SettingKey.PlaybackAutoplay, JsonPrimitive(next)))
        is Bind.Ambient -> Intent.Playback(p.ambientChange(of.sound, if (next) .5f else null))
        else -> return
    }
    core.dispatch(intent)
}

@Composable
internal fun TileContext.BoundToggle(block: Block.Toggle, modifier: Modifier) {
    val of = block.of
    val playback by core.playback.collectAsState()
    val queue by core.queue.collectAsState()
    val one = of == Bind.Repeat && queue.repeat == RepeatMode.One
    val on = when (of) {
        Bind.Shuffle -> queue.shuffle != ShuffleMode.Off
        Bind.Repeat -> queue.repeat != RepeatMode.Off
        Bind.Liked -> playback.track?.state?.liked == true
        Bind.Muted -> playback.dsp.muted || playback.dsp.volume <= 0
        Bind.Eq -> playback.dsp.eq != null
        Bind.Autoplay -> {
            val settings by core.settings.collectAsState()
            (settings.values[SettingKey.PlaybackAutoplay] as? JsonPrimitive)?.booleanOrNull == true
        }
        is Bind.Ambient -> playback.ambient.any { it.sound == of.sound }
        else -> false
    }
    val label = of.label(one)
    val enabled = granted(of.area) && (of != Bind.Liked || playback.track != null)
    val change: (Boolean) -> Unit = { toggle(of, it, playback.play) }
    val icon = block.icon
    if (icon != null) {
        IconToggleButton(on, change, modifier.size(48.dp), enabled = enabled) {
            AppIcon(if (one) "repeat-one" else iconName(icon), label, Modifier.size(22.dp),
                if (on && enabled) color(block.color) else muted)
        }
    } else {
        Switch(on, change, modifier.semantics { contentDescription = label }, enabled = enabled,
            colors = SwitchDefaults.colors(checkedTrackColor = color(block.color)))
    }
}

private fun TileContext.change(of: Bind, fraction: Float, playback: PlaybackSlice) {
    if (!granted(of.area)) return
    val v = fraction.coerceIn(0f, 1f)
    val action = when (of) {
        Bind.Volume -> PlaybackIntent.SetVolume(v)
        Bind.Position -> {
            core.seek(playback, (playback.durationMs * v).roundToInt())
            return
        }
        Bind.Speed -> PlaybackIntent.SetSpeed(.5f + 1.5f * v)
        Bind.Pitch -> PlaybackIntent.SetPitch(v * 24 - 12)
        Bind.Crossfade -> PlaybackIntent.SetCrossfade((v * 12000).roundToInt())
        is Bind.Ambient -> core.playback.value.ambientChange(of.sound, v)
        else -> return
    }
    core.dispatch(Intent.Playback(action))
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun TileContext.BoundSlider(block: Block.Slider, modifier: Modifier) {
    val playback by core.playback.collectAsState()
    val of = block.of
    val value = when (of) {
        Bind.Position -> {
            val head by rememberPlayhead(core, playback)
            head.toFloat() / playback.durationMs.coerceAtLeast(1)
        }
        Bind.Volume -> playback.dsp.volume
        Bind.Speed -> (playback.dsp.speed - .5f) / 1.5f
        Bind.Pitch -> (playback.dsp.pitchSemitones + 12f) / 24f
        Bind.Crossfade -> playback.dsp.crossfadeMs / 12000f
        is Bind.Ambient -> playback.ambient.firstOrNull { it.sound == of.sound }?.volume ?: 0f
        else -> return
    }
    val label = of.label()
    val enabled = granted(of.area) && (of != Bind.Position || playback.durationMs > 0)
    var drag by remember(of, playback.play, enabled) { mutableStateOf<Float?>(null) }
    val target = (drag ?: value).coerceIn(0f, 1f)
    val state = remember(of, playback.play, enabled) { SliderState(target, 0, 0f..1f) }
    LaunchedEffect(target) {
        if (drag == null && state.value != target) state.value = target
    }
    val tint = color(block.color)
    Slider(
        state = state,
        onValueChange = { v ->
            state.value = v
            drag = v
            if (of != Bind.Position) change(of, v, playback)
        },
        modifier = modifier.fillMaxWidth().heightIn(min = 48.dp).semantics { contentDescription = label },
        enabled = enabled,
        onValueChangeFinished = {
            if (of == Bind.Position) drag?.let { change(of, it, playback) }
            drag = null
        },
        colors = SliderDefaults.colors(
            thumbColor = tint,
            activeTrackColor = tint,
            inactiveTrackColor = tint.copy(alpha = .25f),
        ),
    )
}

@Composable
internal fun TileContext.Rating(block: Block.Stars, modifier: Modifier) {
    val playback by core.playback.collectAsState()
    val id = block.track ?: playback.track?.id
    Row(modifier.widthIn(max = 240.dp).fillMaxWidth()) {
        for (score in 1..5) {
            IconButton({
                if (id != null && granted("library") && (block.track != null || core.playback.value.track?.id == id)) {
                    core.dispatch(Intent.Library(LibraryIntent.SetRating(PlayTarget.Tracks(listOf(id)), score)))
                }
            }, Modifier.weight(1f).height(48.dp), enabled = id != null && granted("library")) {
                AppIcon("star", stringResource(R.string.block_rate, score), Modifier.size(22.dp),
                    if (score <= block.value) accent else muted.copy(alpha = .45f))
            }
        }
    }
}
