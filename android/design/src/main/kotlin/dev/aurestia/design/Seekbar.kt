package dev.aurestia.design

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.focusable
import androidx.compose.foundation.gestures.*
import androidx.compose.foundation.layout.*
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.input.key.*
import androidx.compose.ui.input.pointer.*
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.*
import androidx.compose.ui.unit.dp

internal fun seekDelta(delta: Float, width: Int, fine: Boolean) = delta / width.coerceAtLeast(1) / if (fine) 8f else 1f

@Composable
fun Modifier.seekKeys(durationMs: Int, position: () -> Int, seek: (Int) -> Unit): Modifier =
    focusOutline().onKeyEvent { event ->
        if (durationMs <= 0 || event.type != KeyEventType.KeyDown || event.isAltPressed ||
            event.isCtrlPressed || event.isMetaPressed) return@onKeyEvent false
        val step = if (event.isShiftPressed) 1000L else 5000L
        val target = when (event.key) {
            Key.DirectionLeft -> position() - step
            Key.DirectionRight -> position() + step
            Key.MoveHome -> 0L
            Key.MoveEnd -> durationMs.toLong()
            else -> return@onKeyEvent false
        }
        seek(target.coerceIn(0L, durationMs.toLong()).toInt())
        true
    }.focusable(enabled = durationMs > 0)

@Composable
fun trackTime(ms: Int) = stringResource(R.string.design_time, ms / 60000, ms / 1000 % 60)

@Composable
fun Seekbar(positionMs: Int, durationMs: Int, modifier: Modifier = Modifier, wavy: Boolean = false,
            betweenTimes: @Composable () -> Unit = {}, onSeek: (Int) -> Unit) {
    var drag by remember { mutableStateOf<Float?>(null) }
    var fine by remember { mutableStateOf(false) }
    val seek by rememberUpdatedState(onSeek)
    val shown = drag ?: (positionMs.toFloat() / durationMs.coerceAtLeast(1)).coerceIn(0f, 1f)
    val label = stringResource(R.string.design_seek)
    val c = Tokens.colors
    val wave = remember { Path() }
    Column(modifier) {
        Canvas(Modifier.fillMaxWidth().height(48.dp).semantics {
            contentDescription = label
            progressBarRangeInfo = ProgressBarRangeInfo(shown, 0f..1f)
            if (durationMs > 0) setProgress { seek((it.coerceIn(0f, 1f) * durationMs).toInt()); true }
            else disabled()
        }.seekKeys(durationMs, { positionMs }, seek).pointerInput(durationMs) {
            if (durationMs <= 0) return@pointerInput
            val threshold = 48.dp.toPx()
            awaitEachGesture {
                val down = awaitFirstDown()
                down.consume()
                var fraction = (down.position.x / size.width).coerceIn(0f, 1f)
                drag = fraction
                try {
                    while (true) {
                        val change = awaitPointerEvent().changes.firstOrNull { it.id == down.id } ?: break
                        if (change.isConsumed) break
                        fine = down.position.y - change.position.y > threshold
                        fraction = (fraction + seekDelta(change.positionChange().x, size.width, fine)).coerceIn(0f, 1f)
                        drag = fraction
                        change.consume()
                        if (!change.pressed) {
                            seek((fraction * durationMs).toInt())
                            break
                        }
                    }
                } finally { drag = null; fine = false }
            }
        }) {
            val x = shown * size.width
            val gap = 6.dp.toPx()
            val y = center.y
            val h = (if (fine) 15.dp else 10.dp).toPx()
            val stroke = (if (wavy) 3.5.dp else 5.dp).toPx()
            if (wavy && x > gap) {
                wave.reset()
                wave.moveTo(0f, y)
                val half = 15.dp.toPx()
                var height = 5.5.dp.toPx()
                var start = 0f
                while (start < x - gap) {
                    val span = minOf(half, x - gap - start)
                    val control = y + height * (span / half)
                    wave.cubicTo(start + span / 3, control, start + 2 * span / 3, control, start + span, y)
                    start += span
                    height = -height
                }
                drawPath(wave, c.accent, style = Stroke(stroke, cap = StrokeCap.Round))
            } else if (x > gap) {
                drawLine(c.accent, Offset(0f, y), Offset(x - gap, y), stroke, StrokeCap.Round)
            }
            if (x + gap < size.width) drawLine(c.accent.copy(alpha = .23f), Offset(x + gap, y), Offset(size.width, y), stroke, StrokeCap.Round)
            drawLine(c.accent, Offset(x, y - h), Offset(x, y + h), 4.dp.toPx(), StrokeCap.Round)
        }
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically) {
            Text(trackTime((shown * durationMs).toInt()), style = Tokens.type.bodySmall, color = c.inkMuted)
            if (fine) Text(stringResource(R.string.design_fine), style = Tokens.type.bodySmall, color = c.accent)
            else betweenTimes()
            Text(trackTime(durationMs), style = Tokens.type.bodySmall, color = c.inkMuted)
        }
    }
}
