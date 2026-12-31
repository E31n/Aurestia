package dev.aurestia.feature.player

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.aurestia.bridge.*
import dev.aurestia.design.*
import dev.aurestia.live.*

fun CoreClient.control(action: PlaybackIntent) = dispatch(Intent.Playback(action))

@Composable
fun LikeButton(core: CoreClient, track: Track) {
    IconToggleButton(track.state.liked, { on ->
        core.dispatch(Intent.Library(LibraryIntent.SetLiked(PlayTarget.Tracks(listOf(track.id)), on)))
    }) {
        val label = stringResource(R.string.now_playing_like)
        if (track.state.liked) AppIcon("heart", label, tint = Tokens.colors.accent)
        else Icon(painterResource(R.drawable.player_heart_outline), label, tint = Tokens.colors.inkMuted)
    }
}

@Composable
fun PlayButton(core: CoreClient, playing: Boolean, large: Boolean = true, expanded: Boolean = false) {
    val icon = if (playing) "pause" else "play"
    val description = stringResource(if (playing) R.string.now_playing_pause else R.string.now_playing_play)
    val toggle = { core.control(PlaybackIntent.Toggle) }
    if (large) FilledIconButton(toggle, if (expanded) Modifier.size(88.dp, 68.dp) else Modifier.size(72.dp),
        shape = CircleShape) {
        AppIcon(icon, description, Modifier.size(if (expanded) 28.dp else 34.dp))
    } else IconButton(toggle) { AppIcon(icon, description) }
}

@Composable
fun Transport(core: CoreClient, playing: Boolean, modifier: Modifier = Modifier, player: Boolean = false) {
    val queue by core.queue.collectAsStateWithLifecycle()
    val active = queue.shuffle != ShuffleMode.Off
    val repeat = queue.repeat
    val repeatState = stringResource(when (repeat) {
        RepeatMode.Off -> R.string.now_playing_repeat_off
        RepeatMode.All -> R.string.now_playing_repeat_all
        RepeatMode.One -> R.string.now_playing_repeat_one
    })
    val skip = if (player) Modifier.size(52.dp).background(Tokens.colors.surfaceRaised, CircleShape) else Modifier
    val glyph = Modifier.size(if (player) 25.dp else 34.dp)
    Row(modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
        IconToggleButton(active, {
            core.dispatch(Intent.Queue(QueueIntent.SetShuffle(if (it) ShuffleMode.Tracks else ShuffleMode.Off)))
        }) { AppIcon("shuffle", stringResource(R.string.now_playing_shuffle)) }
        IconButton({ core.control(PlaybackIntent.Previous) }, skip) {
            AppIcon("skip-previous", stringResource(R.string.now_playing_previous), glyph)
        }
        PlayButton(core, playing, expanded = player)
        IconButton({ core.control(PlaybackIntent.Next) }, skip) {
            AppIcon("skip-next", stringResource(R.string.now_playing_next), glyph)
        }
        IconButton({
            val modes = RepeatMode.entries
            core.dispatch(Intent.Queue(QueueIntent.SetRepeat(modes[(repeat.ordinal + 1) % modes.size])))
        }, Modifier.semantics { stateDescription = repeatState }) {
            AppIcon(if (repeat == RepeatMode.One) "repeat-one" else "repeat", stringResource(R.string.now_playing_repeat),
                tint = if (repeat == RepeatMode.Off) LocalContentColor.current else Tokens.colors.accent)
        }
    }
}

@Composable
internal fun PlayerSeek(core: CoreClient, playback: PlaybackSlice, modifier: Modifier = Modifier) {
    key(playback.play) {
        val playhead = remember { Playhead() }
        var chosen by remember { mutableIntStateOf(0) }
        val position by rememberPlayhead(core, playback, playhead, chosen)
        Seekbar(position, playback.durationMs, modifier, wavy = true, betweenTimes = {
            if (playback.loopRange != null) {
                TextButton({
                    if (core.playback.value.play == playback.play) core.control(PlaybackIntent.SetLoop(null))
                }, contentPadding = PaddingValues(horizontal = 8.dp)) {
                    AppIcon("repeat", stringResource(R.string.player_end_loop), Modifier.size(17.dp))
                    Spacer(Modifier.width(5.dp))
                    Text(stringResource(R.string.player_loop))
                }
            }
        }) {
            val current = core.playback.value
            if (current.play == playback.play) {
                playhead.letGo(current.seekPosition(it), core)
                chosen++
            }
        }
    }
}

@Composable
internal fun formatParts(format: AudioFormat): List<String> {
    val parts = mutableListOf(format.codec.name.uppercase())
    val hz = format.sampleRateHz
    val bits = format.bitDepth
    if (bits != null) parts += stringResource(R.string.now_playing_nerds_bit, bits)
    if (hz != null) parts += stringResource(R.string.now_playing_nerds_kilohertz, (hz / 1000.0).toString().removeSuffix(".0"))
    return parts
}

@Composable
fun nerdLine(playback: PlaybackSlice): String {
    val format = playback.format ?: return ""
    val parts = formatParts(format).toMutableList()
    val hz = format.sampleRateHz
    val bitrate = format.bitrateKbps
    if (bitrate != null) parts += stringResource(R.string.now_playing_nerds_bitrate, bitrate)
    val source = playback.track?.versions?.find { it.id == playback.version }?.availability
    if (source != null) parts += stringResource(if (source == Availability.Online) R.string.now_playing_nerds_stream else R.string.now_playing_nerds_local)
    if (playback.transcoded) parts += stringResource(R.string.now_playing_nerds_transcoded)
    val output = playback.output?.sampleRateHz
    if (output != null) parts += stringResource(
        if (hz != null && hz != output) R.string.now_playing_nerds_resampled else R.string.now_playing_nerds_output,
        stringResource(R.string.now_playing_nerds_hertz, output))
    val buffered = playback.buffered.find { playback.positionMs in it.startMs..it.endMs }
    if (buffered != null) parts += stringResource(R.string.now_playing_nerds_buffer, (buffered.endMs - playback.positionMs) / 1000)
    return parts.joinToString(" / ")
}
