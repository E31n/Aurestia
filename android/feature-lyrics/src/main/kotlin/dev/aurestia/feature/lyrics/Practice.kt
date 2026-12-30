package dev.aurestia.feature.lyrics

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.scale
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.*
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import dev.aurestia.bridge.*
import dev.aurestia.design.*
import dev.aurestia.live.*
import kotlinx.coroutines.CancellationException
import kotlin.math.roundToInt

@Composable
internal fun Practice(core: CoreClient, player: PlaybackSlice, lyrics: LyricsSlice, style: LyricStyle, close: () -> Unit) {
    val track = player.track ?: return
    val duration = player.durationMs.coerceAtLeast(0)
    val clock = rememberPlayhead(core, player)
    val colors = Tokens.colors
    val active = player.loopRange
    val full = Span(0, duration)
    var marks by remember(player.play, duration) { mutableStateOf(active ?: full) }
    var saved by remember { mutableStateOf(false) }
    LaunchedEffect(active, duration) { if (active != null) marks = active }
    fun send(intent: PlaybackIntent) {
        val now = core.playback.value
        if (now.play == player.play && now.track?.id == track.id) core.dispatch(Intent.Playback(intent))
    }
    Dialog(close, properties = DialogProperties(usePlatformDefaultWidth = false, decorFitsSystemWindows = false)) {
        Surface(Modifier.fillMaxSize(), color = colors.background) {
            Column(Modifier.background(Brush.verticalGradient(
                listOf(colors.accent.copy(alpha = .12f), colors.background)
            )).systemBarsPadding()) {
                PageHeader(stringResource(R.string.lyrics_practice), close) {
                    IconButton({ saved = true }) {
                        AppIcon("bookmark", stringResource(R.string.lyrics_ranges))
                    }
                }
                Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(horizontal = 20.dp)
                    .padding(bottom = 20.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                        Cover(core, track.cover, Modifier.size(52.dp))
                        Column(Modifier.weight(1f)) {
                            Text(track.title, style = Tokens.type.titleMedium, maxLines = 2, overflow = TextOverflow.Ellipsis)
                            Text(track.artists.joinToString { it.name }, style = Tokens.type.bodySmall,
                                color = colors.inkMuted, maxLines = 1, overflow = TextOverflow.Ellipsis)
                        }
                    }
                    val doc = lyrics.doc?.takeIf { lyrics.track == track.id }
                    val index by remember(doc, lyrics.offsetMs, clock) {
                        derivedStateOf { doc?.lineAt(clock.value + lyrics.offsetMs) ?: -1 }
                    }
                    doc?.lines?.getOrNull(index)?.let { line ->
                        GalleryLine(line, true, lyrics.layers, { clock.value + lyrics.offsetMs }, style,
                            Modifier.fillMaxWidth().padding(vertical = 16.dp), centered = true)
                    }
                    if (duration > 0) {
                        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                            val label = stringResource(R.string.lyrics_loop)
                            Text(label, Modifier.weight(1f), style = Tokens.type.titleLarge)
                            Switch(active != null, { send(PlaybackIntent.SetLoop(if (it) marks else null)) },
                                Modifier.semantics { contentDescription = label })
                        }
                        LoopTimeline(core, player, clock, marks) {
                            marks = it
                            if (active != null) send(PlaybackIntent.SetLoop(it))
                        }
                    } else Text(stringResource(R.string.lyrics_range_wait), color = colors.inkMuted)
                    PracticeTransport(player, { send(PlaybackIntent.Toggle) }) { delta ->
                        val bounds = active ?: full
                        val position = (clock.value.toLong() + delta)
                            .coerceIn(bounds.startMs.toLong(), (bounds.endMs - 1).toLong())
                        core.seek(player, position.toInt())
                    }
                    val dsp = player.dsp
                    Adjustment(R.string.lyrics_speed, stringResource(R.string.lyrics_rate, dsp.speed),
                        R.string.lyrics_slower, R.string.lyrics_faster, dsp.speed > .5f, dsp.speed < 2f) {
                        val rate = ((dsp.speed * 100).roundToInt() + it * 5).coerceIn(50, 200) / 100f
                        send(PlaybackIntent.SetSpeed(rate))
                    }
                    Adjustment(R.string.lyrics_pitch, stringResource(R.string.lyrics_semitones, dsp.pitchSemitones),
                        R.string.lyrics_lower, R.string.lyrics_higher, dsp.pitchSemitones > -12f, dsp.pitchSemitones < 12f) {
                        send(PlaybackIntent.SetPitch((dsp.pitchSemitones + it).coerceIn(-12f, 12f)))
                    }
                    Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                        FilledTonalButton({
                            marks = full
                            send(PlaybackIntent.SetLoop(null))
                            send(PlaybackIntent.SetSpeed(1f))
                            send(PlaybackIntent.SetPitch(0f))
                        }, Modifier.weight(1f), contentPadding = PaddingValues(10.dp)) {
                            AppIcon("restart", modifier = Modifier.size(18.dp))
                            Spacer(Modifier.width(6.dp))
                            Text(stringResource(R.string.lyrics_reset))
                        }
                        val label = stringResource(R.string.lyrics_range_label, track.title,
                            stringResource(R.string.lyrics_range, markTime(marks.startMs), markTime(marks.endMs)))
                        Button({
                            core.dispatch(Intent.Library(LibraryIntent.AddBookmark(track.id, marks.startMs,
                                marks.endMs, label, "")))
                            saved = true
                        }, Modifier.weight(1.4f), enabled = duration > 0, contentPadding = PaddingValues(10.dp)) {
                            AppIcon("bookmark", modifier = Modifier.size(18.dp))
                            Spacer(Modifier.width(6.dp))
                            Text(stringResource(R.string.lyrics_save_range))
                        }
                    }
                }
            }
        }
        if (saved) SavedLoops(core, track, duration, { saved = false }) {
            marks = it
            send(PlaybackIntent.SetLoop(it))
            saved = false
        }
    }
}

@Composable
private fun PracticeTransport(player: PlaybackSlice, toggle: () -> Unit, skip: (Int) -> Unit) {
    val playing = player.status.canPause
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(18.dp, Alignment.CenterHorizontally)) {
        @Composable fun SkipButton(forward: Boolean) {
            val label = stringResource(if (forward) R.string.lyrics_five_next else R.string.lyrics_five_back)
            IconButton({ skip(if (forward) 5000 else -5000) }, enabled = player.durationMs > 0) {
                AppIcon("restart", label, Modifier.size(32.dp).scale(if (forward) -1f else 1f, 1f))
                Text(stringResource(R.string.lyrics_five), style = Tokens.type.labelSmall)
            }
        }
        SkipButton(false)
        Button(toggle, Modifier.size(width = 84.dp, height = 54.dp), contentPadding = PaddingValues(0.dp)) {
            AppIcon(if (playing) "pause" else "play", stringResource(if (playing) R.string.lyrics_pause else R.string.lyrics_play))
        }
        SkipButton(true)
    }
}

@Composable
private fun Adjustment(name: Int, value: String, less: Int, more: Int, canDecrease: Boolean, canIncrease: Boolean,
                       change: (Int) -> Unit) {
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        Text(stringResource(name), Modifier.weight(1f), style = Tokens.type.titleSmall)
        IconButton({ change(-1) }, enabled = canDecrease) {
            AppIcon("minus", stringResource(less), Modifier.background(Tokens.colors.surfaceRaised, CircleShape).padding(8.dp))
        }
        Box(Modifier.widthIn(min = 76.dp), contentAlignment = Alignment.Center) {
            Text(value, color = Tokens.colors.accent, style = Tokens.type.titleMedium)
        }
        IconButton({ change(1) }, enabled = canIncrease) {
            AppIcon("add", stringResource(more), Modifier.background(Tokens.colors.surfaceRaised, CircleShape).padding(8.dp))
        }
    }
}

@Composable
private fun SavedLoops(core: CoreClient, track: Track, duration: Int, dismiss: () -> Unit, use: (Span) -> Unit) {
    val library by core.library.collectAsState()
    var loops by remember(track.id) { mutableStateOf<List<Bookmark>?>(null) }
    var error by remember { mutableStateOf(false) }
    var retry by remember { mutableIntStateOf(0) }
    LaunchedEffect(track.id, library.revision, retry) {
        error = false
        try {
            val result = core.query(Query.Bookmarks(track.id)) as QueryResult.Bookmarks
            loops = result.value.filter { it.track == track.id && it.endMs != null }
        } catch (cancelled: CancellationException) { throw cancelled }
        catch (_: Exception) { error = true }
    }
    AlertDialog(dismiss, title = { Text(stringResource(R.string.lyrics_ranges)) }, confirmButton = {
        TextButton(dismiss) { Text(stringResource(R.string.lyrics_style_done)) }
    }, text = {
        Column(Modifier.verticalScroll(rememberScrollState())) {
            when {
                error -> {
                    Text(stringResource(R.string.lyrics_range_error))
                    TextButton({ retry++ }) { Text(stringResource(R.string.lyrics_range_retry)) }
                }
                loops == null -> LinearProgressIndicator()
                loops.isNullOrEmpty() -> Text(stringResource(R.string.lyrics_no_ranges))
                else -> {
                    for (mark in loops.orEmpty()) {
                        val end = mark.endMs ?: continue
                        TextButton({ use(Span(mark.startMs, end)) },
                            enabled = mark.startMs in 0 until end && end <= duration) {
                            Text(mark.label.ifBlank {
                                stringResource(R.string.lyrics_range, markTime(mark.startMs), markTime(end))
                            })
                        }
                    }
                }
            }
        }
    })
}
