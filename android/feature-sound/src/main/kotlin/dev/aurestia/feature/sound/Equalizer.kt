package dev.aurestia.feature.sound

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.awaitVerticalTouchSlopOrCancellation
import androidx.compose.foundation.gestures.verticalDrag
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.sp
import dev.aurestia.bridge.*
import dev.aurestia.design.*
import java.text.NumberFormat
import kotlin.math.abs

@Composable
private fun EqProfile.label(): String {
    if (origin != EqOrigin.Builtin) return name
    return when (name) {
        "flat" -> stringResource(R.string.snd_flat)
        "bass" -> stringResource(R.string.snd_bass)
        "vocal" -> stringResource(R.string.snd_vocal)
        "treble" -> stringResource(R.string.snd_treble)
        "loudness" -> stringResource(R.string.snd_loudness)
        else -> name
    }
}

@Composable
internal fun Equalizer(curve: EqCurve, enabled: Boolean, profiles: List<EqProfile>,
                       change: (EqCurve) -> Unit, save: () -> Unit) {
    val neutral = profiles.firstOrNull { it.origin == EqOrigin.Builtin && it.name == "flat" }?.curve ?: flat
    val colors = Tokens.colors
    Row(Modifier.horizontalScroll(rememberScrollState()).selectableGroup(),
        horizontalArrangement = Arrangement.spacedBy(6.dp)) {
        @Composable fun Preset(name: String, value: EqCurve) {
            val selected = enabled && curve == value
            Box(Modifier.heightIn(min = 48.dp).clip(CircleShape)
                .selectable(selected, role = Role.RadioButton) { change(value) }, contentAlignment = Alignment.Center) {
                Text(name, Modifier.background(if (selected) colors.accent else colors.surfaceRaised, CircleShape)
                    .padding(horizontal = 14.dp, vertical = 9.dp), style = Tokens.type.labelLarge,
                    color = if (selected) colors.accentInk else colors.ink)
            }
        }
        Preset(stringResource(R.string.snd_flat), neutral)
        for (profile in profiles) {
            if (profile.origin != EqOrigin.Builtin || profile.name != "flat") Preset(profile.label(), profile.curve)
        }
    }
    var selected by rememberSaveable { mutableIntStateOf(4) }
    val bands = curve.bands
    if (bands.isNotEmpty()) {
        val index = selected.coerceIn(bands.indices)
        fun adjust(i: Int, gain: Float) {
            val updated = bands.toMutableList()
            updated[i] = bands[i].copy(gainDb = gain, on = true)
            change(curve.copy(bands = updated))
        }
        // Keep the selectable cells aligned with the canvas from low to high frequency.
        CompositionLocalProvider(LocalLayoutDirection provides LayoutDirection.Ltr) {
            BandPlot(bands, index, enabled, { selected = it }, ::adjust)
        }
        if (enabled) key(index) {
            val band = bands[index]
            Level(stringResource(R.string.snd_frequency, band.freqHz), band.gainDb, -15f..15f, R.string.snd_db) {
                adjust(index, it)
            }
        }
    }
    if (enabled) {
        Level(stringResource(R.string.snd_preamp), curve.preampDb, -15f..15f, R.string.snd_db) {
            change(curve.copy(preampDb = it))
        }
    } else {
        Text(stringResource(R.string.snd_enable), color = colors.inkMuted)
    }
    Row(Modifier.padding(top = 12.dp), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
        FilledTonalButton({ change(neutral) }, Modifier.weight(1f), contentPadding = PaddingValues(10.dp)) {
            AppIcon("restart", modifier = Modifier.size(18.dp))
            Spacer(Modifier.width(6.dp))
            Text(stringResource(R.string.snd_reset_eq))
        }
        Button(save, Modifier.weight(1.4f), contentPadding = PaddingValues(10.dp)) {
            AppIcon("diskette", modifier = Modifier.size(18.dp))
            Spacer(Modifier.width(6.dp))
            Text(stringResource(R.string.snd_save))
        }
    }
}

// Show the editable band gains. Imported profiles may have arbitrary centres, order and band count.
@Composable
private fun BandPlot(bands: List<EqBand>, selected: Int, enabled: Boolean,
                     select: (Int) -> Unit, adjust: (Int, Float) -> Unit) {
    val colors = Tokens.colors
    val order = bands.indices.sortedBy { bands[it].freqHz }
    val gains = order.map { if (bands[it].on) bands[it].gainDb else 0f }
    val scale = when (gains.maxOf { abs(it) }) {
        in 0f..6f -> 6
        in 6f..12f -> 12
        else -> 16
    }
    val format = remember { NumberFormat.getNumberInstance().apply { maximumFractionDigits = 1 } }
    val latestAdjust by rememberUpdatedState(adjust)
    val latestScale by rememberUpdatedState(scale)
    Row(Modifier.fillMaxWidth().padding(vertical = 16.dp)) {
        Column(Modifier.width(26.dp).height(172.dp), verticalArrangement = Arrangement.SpaceBetween) {
            for (tick in 2 downTo -2) Text((tick * scale / 2).toString(), color = colors.inkMuted,
                style = Tokens.type.labelSmall, fontSize = 10.sp)
        }
        BoxWithConstraints(Modifier.weight(1f)) {
            val cell = (maxWidth / bands.size).coerceAtLeast(28.dp)
            Box(Modifier.horizontalScroll(rememberScrollState()).width(cell * bands.size)) {
                Canvas(Modifier.fillMaxWidth().padding(vertical = 8.dp).height(156.dp)) {
                    val step = size.width / gains.size
                    val points = gains.mapIndexed { i, db ->
                        Offset((i + .5f) * step, center.y * (1f - db.coerceIn(-15f, 15f) / scale))
                    }
                    for (i in 0..4) {
                        val y = size.height * i / 4
                        drawLine(if (i == 2) colors.borderStrong else colors.border, Offset(0f, y), Offset(size.width, y),
                            pathEffect = if (i == 2) null else PathEffect.dashPathEffect(floatArrayOf(4.dp.toPx(), 4.dp.toPx())))
                    }
                    val line = Path().apply {
                        moveTo(points.first().x, points.first().y)
                        points.zipWithNext { a, b ->
                            val mid = (a.x + b.x) / 2
                            cubicTo(mid, a.y, mid, b.y, b.x, b.y)
                        }
                    }
                    val fill = Path().apply {
                        addPath(line)
                        lineTo(points.last().x, size.height)
                        lineTo(points.first().x, size.height)
                        close()
                    }
                    drawPath(fill, Brush.verticalGradient(listOf(colors.accent.copy(alpha = .32f), colors.accent.copy(alpha = 0f))))
                    drawPath(line, colors.accent, style = Stroke(2.5.dp.toPx()))
                    points.forEachIndexed { i, point ->
                        if (order[i] == selected) {
                            drawCircle(colors.accent.copy(alpha = .22f), 13.dp.toPx(), point)
                            drawCircle(colors.accent, 6.dp.toPx(), point)
                        } else {
                            drawCircle(colors.background, 4.dp.toPx(), point)
                            drawCircle(if (bands[order[i]].on) colors.accent else colors.inkMuted,
                                4.dp.toPx(), point, style = Stroke(1.5.dp.toPx()))
                        }
                    }
                }
                Row(Modifier.selectableGroup()) {
                    for (index in order) {
                        val band = bands[index]
                        val latestBand by rememberUpdatedState(band)
                        val hz = band.freqHz
                        val label = if (hz >= 1000) stringResource(R.string.snd_khz, format.format(hz / 1000))
                            else format.format(hz)
                        val description = stringResource(R.string.snd_band, stringResource(R.string.snd_frequency, hz),
                            if (band.on) stringResource(R.string.snd_db, band.gainDb) else stringResource(R.string.snd_off))
                        Box(Modifier.width(cell).heightIn(min = 200.dp)
                            .pointerInput(index, hz, enabled) {
                                if (!enabled) return@pointerInput
                                awaitEachGesture {
                                    val down = awaitFirstDown(requireUnconsumed = false)
                                    val gain = if (latestBand.on) latestBand.gainDb else 0f
                                    val dbPerPixel = latestScale / 78.dp.toPx()
                                    val y = 86.dp.toPx() - gain / dbPerPixel
                                    // A touch away from the point must still scroll the settings page.
                                    if (abs(down.position.y - y) > 22.dp.toPx()) return@awaitEachGesture
                                    val start = awaitVerticalTouchSlopOrCancellation(down.id) { drag, _ ->
                                        drag.consume()
                                    } ?: return@awaitEachGesture
                                    select(index)
                                    fun move(to: Float) {
                                        val next = gain + (down.position.y - to) * dbPerPixel
                                        latestAdjust(index, next.coerceIn(-15f, 15f))
                                    }
                                    move(start.position.y)
                                    verticalDrag(start.id) { drag ->
                                        drag.consume()
                                        move(drag.position.y)
                                    }
                                }
                            }
                            .selectable(index == selected, role = Role.RadioButton) { select(index) }
                            .semantics { contentDescription = description }, contentAlignment = Alignment.BottomCenter) {
                            Text(label, style = Tokens.type.labelSmall, fontSize = 10.sp, maxLines = 1,
                                color = if (index == selected) colors.accent else colors.inkMuted)
                        }
                    }
                }
            }
        }
    }
}
