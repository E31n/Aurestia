package dev.aurestia.feature.lyrics

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.*
import androidx.compose.material3.RangeSlider
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.*
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.LayoutDirection
import dev.aurestia.bridge.*
import dev.aurestia.design.*
import dev.aurestia.live.seek
import kotlinx.coroutines.CancellationException
import kotlin.math.roundToInt

// If the listener starts a new range beyond the old end, release the opposite mark.
internal fun Span.markAt(position: Int, duration: Int, start: Boolean): Span {
    return if (start) {
        val a = position.coerceIn(0, duration - 1)
        Span(a, if (a < endMs) endMs else duration)
    } else {
        val b = position.coerceIn(1, duration)
        Span(if (b > startMs) startMs else 0, b)
    }
}

@Composable
internal fun markTime(ms: Int) = if (ms % 1000 == 0) trackTime(ms)
    else stringResource(R.string.lyrics_mark_time, trackTime(ms), ms % 1000)

@Composable
internal fun LoopTimeline(core: CoreClient, player: PlaybackSlice, clock: State<Int>, marks: Span, change: (Span) -> Unit) {
    val track = player.track ?: return
    val duration = player.durationMs
    val colors = Tokens.colors
    var samples by remember(track.id, player.version) { mutableStateOf(emptyList<Int>()) }
    LaunchedEffect(track.id, player.version) {
        try {
            samples = (core.query(Query.Waveform(track.id)) as? QueryResult.Waveform)?.value.orEmpty()
        } catch (cancelled: CancellationException) { throw cancelled }
        catch (_: Exception) { samples = emptyList() }
    }
    // Reduce once per source and width. The playhead redraws the canvas on every frame.
    val spacing = with(LocalDensity.current) { 3.dp.toPx() }
    var width by remember { mutableIntStateOf(0) }
    val peaks = remember(samples, width, spacing) {
        val count = (width / spacing).roundToInt().coerceIn(0, samples.size)
        FloatArray(count) { i ->
            val first = i * samples.size / count
            val last = (i + 1) * samples.size / count
            samples.subList(first, last).max().coerceIn(0, 255) / 255f
        }
    }
    var draft by remember(player.play, duration) { mutableStateOf<Span?>(null) }
    val display = draft ?: marks
    val label = stringResource(R.string.lyrics_playhead)
    val seek by rememberUpdatedState<(Int) -> Unit> { ms -> core.seek(player, ms) }
    Column {
        Canvas(Modifier.fillMaxWidth().height(66.dp).onSizeChanged { width = it.width }
            .seekKeys(duration, { clock.value }, seek)
            .pointerInput(duration) {
                detectTapGestures { seek((it.x / size.width * duration).roundToInt()) }
            }.semantics {
                contentDescription = label
                progressBarRangeInfo = ProgressBarRangeInfo(clock.value.toFloat().coerceIn(0f, duration.toFloat()),
                    0f..duration.toFloat())
                setProgress { seek(it.roundToInt()); true }
            }) {
            val left = display.startMs.toFloat() / duration * size.width
            val right = display.endMs.toFloat() / duration * size.width
            drawRect(colors.accent.copy(alpha = .11f), Offset(left, 0f), Size(right - left, size.height))
            if (peaks.isEmpty()) {
                drawLine(colors.borderStrong, Offset(0f, center.y), Offset(size.width, center.y), 3.dp.toPx())
                drawLine(colors.accent, Offset(left, center.y), Offset(right, center.y), 3.dp.toPx())
            } else {
                for (i in peaks.indices) {
                    val x = size.width * (i + .5f) / peaks.size
                    val half = peaks[i] * (center.y - 2.dp.toPx())
                    drawLine(if (x in left..right) colors.accent else colors.inkSubtle,
                        Offset(x, center.y - half), Offset(x, center.y + half), 1.8.dp.toPx(), StrokeCap.Round)
                }
            }
            for (x in listOf(left, right)) drawLine(colors.accent, Offset(x, 0f), Offset(x, size.height), 2.dp.toPx())
            val head = (clock.value.toFloat() / duration).coerceIn(0f, 1f) * size.width
            drawLine(colors.ink, Offset(head, 0f), Offset(head, size.height), 2.dp.toPx())
        }
        // Keep the preview local while the thumbs move. SetLoop can seek, so commit it only once on release.
        CompositionLocalProvider(LocalLayoutDirection provides LayoutDirection.Ltr) {
            RangeSlider(value = display.startMs.toFloat()..display.endMs.toFloat(), onValueChange = {
                val a = it.start.roundToInt().coerceIn(0, duration - 1)
                draft = Span(a, it.endInclusive.roundToInt().coerceIn(a + 1, duration))
            }, valueRange = 0f..duration.toFloat(), onValueChangeFinished = {
                draft?.let(change)
                draft = null
            })
        }
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
            TextButton({ change(marks.markAt(clock.value, duration, true)) }, Modifier.weight(1f)) {
                Text(stringResource(R.string.lyrics_a, markTime(display.startMs)))
            }
            val seconds by remember(clock) { derivedStateOf { clock.value / 1000 } }
            Text(trackTime(seconds * 1000), style = Tokens.type.bodySmall, color = colors.inkMuted)
            TextButton({ change(marks.markAt(clock.value, duration, false)) }, Modifier.weight(1f)) {
                Text(stringResource(R.string.lyrics_b, markTime(display.endMs)))
            }
        }
    }
}
