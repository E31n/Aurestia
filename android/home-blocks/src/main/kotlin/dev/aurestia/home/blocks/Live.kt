package dev.aurestia.home.blocks

import android.text.format.DateFormat
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.*
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.aurestia.bridge.*
import dev.aurestia.design.Tokens
import dev.aurestia.design.trackTime
import dev.aurestia.home.stage.TileContext
import dev.aurestia.live.*
import java.util.Calendar
import java.util.Date
import kotlin.math.roundToInt
import kotlinx.coroutines.delay

internal val batteryIcons = setOf("battery-low", "battery-half", "battery-full", "battery-charge")

@Composable
internal fun BatteryIcon(name: String, modifier: Modifier, tint: Color) {
    Canvas(modifier) {
        val u = size.minDimension / 24f
        val x = center.x - 11 * u
        val y = center.y - 6 * u
        drawRoundRect(tint, Offset(x + u, y), Size(18 * u, 12 * u), CornerRadius(2 * u), style = Stroke(2 * u))
        drawRect(tint, Offset(x + 21 * u, y + 4 * u), Size(2 * u, 4 * u))
        if (name == "battery-charge") {
            drawPath(Path().apply {
                moveTo(x + 12 * u, y + u)
                lineTo(x + 5 * u, y + 7 * u)
                lineTo(x + 10 * u, y + 7 * u)
                lineTo(x + 8 * u, y + 11 * u)
                lineTo(x + 15 * u, y + 5 * u)
                lineTo(x + 10 * u, y + 5 * u)
                close()
            }, tint)
        } else {
            val level = when (name) {
                "battery-low" -> 3
                "battery-half" -> 7
                else -> 14
            }
            drawRect(tint, Offset(x + 3 * u, y + 2 * u), Size(level * u, 8 * u))
        }
    }
}

@Composable
internal fun TileContext.meter(live: Live): State<Float> {
    val playback by core.playback.collectAsState()
    return when (live) {
        Live.Level, Live.Beat -> {
            val samples = LocalSpectrum.current
            produceState(0f, live, samples, motion && playback.status == PlayStatus.Playing) {
                value = 0f
                if (motion && playback.status == PlayStatus.Playing) while (true) {
                    withFrameNanos {
                        val bins = samples()
                        val count = if (live == Live.Beat) (bins.size / 6).coerceAtLeast(1) else bins.size
                        var peak = 0f
                        for (i in 0 until minOf(count, bins.size)) peak = maxOf(peak, bins[i])
                        value = maxOf(peak.coerceIn(0f, 1f), value * .88f)
                    }
                }
            }
        }
        Live.Clock -> produceState(0f) {
            while (true) {
                val time = Calendar.getInstance()
                value = (time.get(Calendar.HOUR_OF_DAY) * 3600 + time.get(Calendar.MINUTE) * 60 + time.get(Calendar.SECOND)).toFloat()
                delay(1000 - time.get(Calendar.MILLISECOND).toLong())
            }
        }
        Live.Sleep -> produceState(0f, playback.sleep) {
            val end = playback.sleep?.endsAtMonoMs ?: 0L
            do {
                value = (end - core.monoMs()).coerceAtLeast(0) / 1000f
                if (value > 0) delay(500)
            } while (value > 0)
        }
        Live.Volume -> rememberUpdatedState(playback.dsp.volume)
        Live.Position, Live.Left, Live.Progress -> {
            val position = rememberPlayhead(core, playback)
            val duration = playback.durationMs
            remember(position, live, duration) {
                derivedStateOf {
                    when (live) {
                        Live.Position -> position.value / 1000f
                        Live.Left -> (duration - position.value).coerceAtLeast(0) / 1000f
                        else -> position.value.toFloat() / duration.coerceAtLeast(1)
                    }
                }
            }
        }
    }
}

@Composable
internal fun TileContext.liveText(live: Live): String {
    if (live == Live.Clock) {
        val context = LocalContext.current
        val text by produceState("", context) {
            while (true) {
                val now = System.currentTimeMillis()
                value = DateFormat.getTimeFormat(context).format(Date(now))
                delay(60000L - now % 60000L)
            }
        }
        return text
    }
    val number = meter(live)
    val seconds = live == Live.Position || live == Live.Left || live == Live.Sleep
    val display by remember(number, seconds) {
        derivedStateOf { if (seconds) number.value.toInt() else (number.value * 100).roundToInt() }
    }
    return if (seconds) trackTime(display * 1000) else stringResource(R.string.block_percent, display)
}

@Composable
private fun TileContext.read(value: NumberValue): State<Float> = when (value) {
    is NumberValue.Fixed -> rememberUpdatedState(value.value)
    is NumberValue.Live -> meter(value.value)
}

@Composable
internal fun TileContext.Bar(block: Block.Bar, modifier: Modifier) {
    val progress = read(block.value)
    val tint = color(block.color)
    val track = color(block.track)
    Canvas(modifier.fillMaxWidth().height((unit * skin.gauge.width).dp)) {
        val width = size.height.coerceAtMost(size.width)
        val cap = if (skin.gauge.round) StrokeCap.Round else StrokeCap.Butt
        val inset = if (skin.gauge.round) width / 2 else 0f
        val start = Offset(inset, center.y)
        drawLine(track, start, Offset(size.width - inset, center.y), width, cap)
        val share = progress.value.coerceIn(0f, 1f)
        if (share > 0) drawLine(tint, start, Offset(inset + (size.width - 2 * inset) * share, center.y), width, cap)
    }
}

@Composable
internal fun TileContext.Ring(block: Block.Ring, modifier: Modifier, content: @Composable () -> Unit) {
    val progress = read(block.value)
    val tint = color(block.color)
    val track = color(block.track)
    Box(modifier.size((block.size * unit).dp), contentAlignment = Alignment.Center) {
        Canvas(Modifier.matchParentSize()) {
            val line = (block.width * unit).dp.toPx().coerceIn(0f, size.minDimension)
            val diameter = size.minDimension - line
            val start = center - Offset(diameter / 2, diameter / 2)
            val style = Stroke(line, cap = if (skin.gauge.round) StrokeCap.Round else StrokeCap.Butt)
            drawCircle(track, diameter / 2, style = style)
            drawArc(tint, -90f, 360f * progress.value.coerceIn(0f, 1f), false, start, Size(diameter, diameter), style = style)
        }
        content()
    }
}

@Composable
internal fun TileContext.Chart(block: Block.Chart, modifier: Modifier) {
    val tint = color(block.color)
    val points = block.values
    Canvas(modifier.fillMaxWidth().height((unit * 6).dp)) {
        if (points.isEmpty()) return@Canvas
        val dx = size.width / points.size
        val high = (points.maxOrNull() ?: 1f).coerceAtLeast(1f)
        val line = Path()
        points.forEachIndexed { i, v ->
            val share = (v / high).coerceIn(0f, 1f)
            val y = (1f - share) * size.height
            when (block.style) {
                ChartStyle.Bars -> drawRect(tint, Offset(dx * (i + .1f), y), Size(dx * .8f, size.height - y))
                ChartStyle.Heat -> drawRect(tint.copy(alpha = .12f + share * .88f),
                    Offset(dx * (i + .05f), 0f), Size(dx * .9f, size.height))
                ChartStyle.Line -> if (i == 0) line.moveTo(dx / 2, y) else line.lineTo(dx * (i + .5f), y)
            }
        }
        if (block.style == ChartStyle.Line) drawPath(line, tint, style = Stroke(2.dp.toPx(), cap = StrokeCap.Round))
    }
}

@Composable
internal fun TileContext.Visualizer(block: Block.Spectrum, modifier: Modifier) {
    val playback by core.playback.collectAsState()
    val style = when (block.style) {
        "ring", "burst" -> SpectrumStyle.Ring
        "wave", "strings" -> SpectrumStyle.Wave
        else -> SpectrumStyle.Bars
    }
    Spectrum(motion && playback.status == PlayStatus.Playing,
        SpectrumSettings(style, block.bars.coerceIn(8, 192), look = block.look), modifier.fillMaxSize())
}

@Composable
internal fun TileContext.Lyric(block: Block.Lyric, modifier: Modifier) {
    val playback by core.playback.collectAsState()
    val lyrics by core.lyrics.collectAsState()
    val doc = lyrics.doc
    if (doc == null || doc.lines.isEmpty() || lyrics.track != playback.track?.id) {
        Spacer(modifier)
        return
    }
    val head = rememberPlayhead(core, playback)
    val offset = lyrics.offsetMs
    val current by remember(doc, head, offset) {
        derivedStateOf { doc.lineAt(head.value + offset).coerceAtLeast(0) }
    }
    val count = block.lines.coerceIn(1, 5)
    BoxWithConstraints(modifier.fillMaxWidth()) {
        val tall = maxHeight >= 54.dp
        Column(verticalArrangement = Arrangement.Center) {
            val active = doc.lines[current]
            if (tall) {
                SungLine(active, true, lyrics.layers.copy(translation = block.translation), { head.value + offset })
            } else {
                Text(active.text, color = color(block.color), style = Tokens.type.titleSmall,
                    maxLines = 1, overflow = TextOverflow.Ellipsis)
                if (block.translation) active.translation?.let {
                    Text(it, color = muted, style = Tokens.type.labelSmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
            }
            for (i in current + 1 until minOf(current + count, doc.lines.size)) {
                Text(doc.lines[i].text, color = muted, style = Tokens.type.bodyMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
        }
    }
}
