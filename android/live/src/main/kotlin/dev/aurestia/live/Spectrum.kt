package dev.aurestia.live

import androidx.compose.foundation.Canvas
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.graphics.lerp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.compose.currentStateAsState
import dev.aurestia.bridge.SpectrumLook
import dev.aurestia.design.Tokens
import kotlin.math.*

enum class SpectrumStyle { Bars, Ring, Wave }

data class SpectrumSettings(
    val style: SpectrumStyle = SpectrumStyle.Bars,
    val bars: Int = 64,
    val sensitivity: Float = 1f,
    val look: SpectrumLook = SpectrumLook(),
)

/** Shared by the spectrum and the circular cover so resizing the hole keeps both aligned. */
fun SpectrumSettings.ringDiameterFraction() = .96f * (.52f * look.hole / 100).coerceIn(.12f, .85f)

/** Display-thread access to the shared tap. Bins are borrowed until the next frame. */
fun interface SpectrumSource {
    fun read(frameNanos: Long): FloatArray
    fun start() {}
    fun stop() {}
}

val LocalSpectrum = staticCompositionLocalOf<SpectrumSource?> { null }

@Composable
fun SpectrumFrames(playing: Boolean, samples: SpectrumSource? = LocalSpectrum.current,
                   onFrame: (bins: FloatArray, seconds: Float) -> Unit) {
    if (!playing || Tokens.reduceMotion || samples == null) return
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    val state by lifecycle.currentStateAsState()
    if (state != Lifecycle.State.RESUMED) return
    val draw by rememberUpdatedState(onFrame)
    LaunchedEffect(lifecycle, samples) {
        samples.start()
        try {
            var previous = Long.MIN_VALUE
            while (true) withFrameNanos { now ->
                val seconds = if (previous == Long.MIN_VALUE) 1f / 60f else (now - previous) / 1_000_000_000f
                previous = now
                draw(samples.read(now), seconds)
            }
        } finally {
            samples.stop()
        }
    }
}

internal class SpectrumFrame(size: Int) {
    val bins = FloatArray(size)
    val peaks = FloatArray(size)

    fun update(input: FloatArray, settings: SpectrumSettings, seconds: Float) {
        val attack = 1f - exp(-seconds / .022f)
        val release = 1f - exp(-seconds / .095f)
        val centred = settings.look.centred
        val bands = if (centred) (bins.size + 1) / 2 else bins.size
        for (i in bins.indices) {
            val band = if (centred) abs(2 * i - bins.lastIndex) / 2 else i
            val from = band * input.size / bands
            val end = max(from + 1, (band + 1) * input.size / bands).coerceAtMost(input.size)
            var value = 0f
            for (k in from until end) value = max(value, input[k])
            val target = (value * settings.sensitivity).coerceIn(0f, 1f)
            bins[i] += (target - bins[i]) * if (target > bins[i]) attack else release
            peaks[i] = max(bins[i], peaks[i] - seconds * .72f)
        }
    }
}

@Composable
fun Spectrum(playing: Boolean, settings: SpectrumSettings, modifier: Modifier = Modifier,
             samples: SpectrumSource? = LocalSpectrum.current) {
    val reduced = Tokens.reduceMotion
    val c = Tokens.colors
    val colors = remember(c, settings) {
        Array(settings.bars.coerceIn(8, 192)) { i ->
            val t = i * 2f / (settings.bars - 1).coerceAtLeast(1)
            if (!settings.look.fade) c.viz1 else if (t < 1f) lerp(c.viz1, c.viz2, t) else lerp(c.viz2, c.viz3, t - 1)
        }
    }
    val frame = remember(colors.size, playing, reduced) {
        mutableStateOf(SpectrumFrame(colors.size), neverEqualPolicy())
    }
    val path = remember { Path() }
    SpectrumFrames(playing, samples) { input, seconds ->
        frame.value = frame.value.apply { update(input, settings, seconds) }
    }
    // Only this drawing layer observes frame changes, even inside a complex Lobby tile.
    Canvas(modifier.graphicsLayer()) {
        val current = frame.value
        val bins = current.bins
        val peaks = current.peaks
        val look = settings.look
        val step = size.width / bins.size
        val thick = (step * .62f * look.thickness / 100).coerceAtLeast(1f)
        val cap = if (look.rounding > 0) StrokeCap.Round else StrokeCap.Butt
        val gain = look.length / 100f
        scale(1f, if (look.flip) -1f else 1f) {
            when (settings.style) {
                SpectrumStyle.Bars -> for (i in bins.indices) {
                    val x = (i + .5f) * step
                    val base = size.height * .92f
                    val height = min(base, max(thick, bins[i] * gain * base))
                    if (look.segments) {
                        var y = 0f
                        while (y < height) {
                            drawLine(colors[i], Offset(x, base - y), Offset(x, base - min(height, y + thick)), thick, cap)
                            y += thick * 1.6f
                        }
                    } else drawRoundRect(colors[i], Offset(x - thick / 2, base - height), Size(thick, height),
                        cornerRadius = CornerRadius(thick * look.rounding.coerceIn(0, 100) / 200f))
                    if (look.tips) drawCircle(colors[i], thick * .42f * look.tipSize / 100,
                        Offset(x, base - min(base, peaks[i] * gain * base) - thick))
                }
                SpectrumStyle.Ring -> {
                    val radius = size.minDimension * .48f
                    val inner = size.minDimension * settings.ringDiameterFraction() / 2
                    val length = (radius - inner) * gain
                    if (look.echo) path.reset()
                    for (i in bins.indices) {
                        val a = 2 * PI * i / bins.size
                        val axis = Offset(cos(a).toFloat(), sin(a).toFloat())
                        val tip = min(radius, inner + max(thick, bins[i] * length))
                        drawLine(colors[i], center + axis * inner, center + axis * tip, thick, cap)
                        if (look.echo) {
                            val envelope = center + axis * min(radius, inner + (radius - inner) * .18f + peaks[i] * length)
                            if (i == 0) path.moveTo(envelope.x, envelope.y) else path.lineTo(envelope.x, envelope.y)
                        }
                        if (look.tips) drawCircle(colors[i], thick * .4f * look.tipSize / 100,
                            center + axis * min(radius, inner + peaks[i] * length + thick * 2))
                    }
                    if (look.echo) {
                        path.close()
                        drawPath(path, c.viz1.copy(alpha = .68f), style = Stroke(max(1f, thick * .20f)))
                        scale(.96f) {
                            drawPath(path, c.viz2.copy(alpha = .40f), style = Stroke(max(1f, thick * .15f)))
                        }
                    }
                }
                SpectrumStyle.Wave -> for (layer in 0..(if (look.echo) 2 else 0)) {
                    path.reset()
                    path.moveTo(0f, center.y)
                    for (i in bins.indices) {
                        val y = center.y + sin(i * .36f + layer) * bins[i] * gain * center.y * (1f - layer * .18f)
                        path.lineTo(i * size.width / bins.lastIndex, y)
                    }
                    val color: Color = when (layer) { 0 -> c.viz1; 1 -> c.viz2; else -> c.viz3 }
                    drawPath(path, color, style = Stroke(thick * .6f, cap = StrokeCap.Round))
                }
            }
        }
    }
}
