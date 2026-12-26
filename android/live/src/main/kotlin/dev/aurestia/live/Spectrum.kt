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
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.graphics.lerp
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

/** Supplies normalised bins, in increasing frequency order, from the shared sample tap. */
val LocalSpectrum = staticCompositionLocalOf<() -> FloatArray> { { emptyBins } }
private val emptyBins = FloatArray(0)

@Composable
fun Spectrum(playing: Boolean, settings: SpectrumSettings, modifier: Modifier = Modifier,
             samples: () -> FloatArray = LocalSpectrum.current) {
    val reduced = Tokens.reduceMotion
    val c = Tokens.colors
    val colors = remember(c, settings) {
        Array(settings.bars.coerceIn(8, 192)) { i ->
            val t = i * 2f / (settings.bars - 1).coerceAtLeast(1)
            if (!settings.look.fade) c.viz1 else if (t < 1f) lerp(c.viz1, c.viz2, t) else lerp(c.viz2, c.viz3, t - 1)
        }
    }
    val bins = remember(colors.size) { FloatArray(colors.size) }
    val peaks = remember(colors.size) { FloatArray(colors.size) }
    val path = remember { Path() }
    var frame by remember { mutableIntStateOf(0) }
    LaunchedEffect(samples, playing, reduced, settings) {
        if (playing && !reduced) while (true) withFrameNanos {
            val input = samples()
            for (i in bins.indices) {
                val x = if (settings.look.centred) abs(2 * i - bins.lastIndex) else i
                val value = input.getOrNull(x * input.size / bins.size) ?: 0f
                bins[i] += ((value * settings.sensitivity).coerceIn(0f, 1f) - bins[i]) * .28f
                peaks[i] = max(bins[i], peaks[i] - .012f)
            }
            frame++
        }
    }
    Canvas(modifier) {
        @Suppress("UNUSED_VARIABLE") val tick = frame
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
                SpectrumStyle.Ring -> for (i in bins.indices) {
                    val a = 2 * PI * i / bins.size
                    val axis = Offset(cos(a).toFloat(), sin(a).toFloat())
                    val radius = size.minDimension * .48f
                    val inner = radius * (.52f * look.hole / 100).coerceIn(.12f, .85f)
                    val length = (radius - inner) * gain
                    drawLine(colors[i], center + axis * inner, center + axis * min(radius, inner + max(thick, bins[i] * length)), thick, cap)
                    if (look.echo) drawLine(colors[i].copy(alpha = .38f), center + axis * inner,
                        center + axis * (inner - bins[i] * inner * .25f), thick, cap)
                    if (look.tips) drawCircle(colors[i], thick * .4f * look.tipSize / 100,
                        center + axis * min(radius, inner + peaks[i] * length + thick * 2))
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
