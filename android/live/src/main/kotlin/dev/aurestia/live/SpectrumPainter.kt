// Adapted from sympHH, Copyright (c) Ichi-Kawaii, GPL-3.0-only. See android/live/NOTICE.md.
package dev.aurestia.live

import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.PathFillType
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.lerp
import dev.aurestia.design.Palette
import kotlin.math.max
import kotlin.math.min
import kotlin.math.pow
import kotlin.math.roundToInt

private val softness = intArrayOf(1, 2, 2, 3, 4, 5)

/** Cached for the lifetime of a drawing size, palette and set of controls. */
internal class SpectrumPainter(
    private val settings: SpectrumSettings,
    private val colors: Palette,
    count: Int,
    size: Size,
) {
    private val look = settings.look
    private val gain = look.length.coerceIn(20, 150) / 100f
    private val thickness = look.thickness.coerceIn(10, 200) / 100f
    private val path = Path()
    private val curve = if (settings.style.circular) RingCurve(count) else null
    private val bounds = RingBounds(settings)
    private val palette = listOf(colors.viz1, colors.viz2, colors.viz3)
    private val ink = if (look.fade) Brush.horizontalGradient(palette) else SolidColor(colors.viz1)
    private val haloColors = Array(softness.size) { layer ->
        val t = layer.toFloat() / softness.lastIndex
        when {
            layer == 0 -> colors.ink
            !look.fade -> colors.viz1.copy(alpha = 1f - .6f * t)
            t < .5f -> lerp(colors.viz1, colors.viz2, 2 * t)
            else -> lerp(colors.viz2, colors.viz3, 2 * t - 1)
        }
    }
    private val side = size.minDimension
    private val waveWidth = (side * .009f * thickness).coerceAtLeast(1f).coerceAtMost(side * .12f)
    private val mainStroke = Stroke(waveWidth, cap = StrokeCap.Round, join = StrokeJoin.Round)
    private val echoStroke = Stroke(waveWidth * .67f, cap = StrokeCap.Round, join = StrokeJoin.Round)

    private val slot = min(size.width, size.height * 2.3f) / count
    private val barWidth = min(slot * .94f, slot * .62f * thickness)
    private val barInk = if (look.fade) Brush.verticalGradient(palette.reversed()) else SolidColor(colors.viz1)
    private val tipHeight = if (look.tips) min(side * .05f, barWidth * .45f * look.tipSize.coerceIn(50, 400) / 100) else 0f
    private val barHeight = max(0f, size.height * .94f - tipHeight * 1.5f)
    private val rows = min(28, (barHeight / 3).toInt()).coerceAtLeast(1)
    private val pitch = barHeight / rows
    private val blocks = if (look.segments && pitch > 0f) {
        PathEffect.dashPathEffect(floatArrayOf(pitch * .62f, pitch * .38f))
    } else null

    fun draw(scope: DrawScope, frame: SpectrumFrame) = with(scope) {
        when (settings.style) {
            SpectrumStyle.Ring, SpectrumStyle.Halo -> circular(frame, requireNotNull(curve))
            SpectrumStyle.Wave -> wave(requireNotNull(frame.wave))
            SpectrumStyle.Bars -> bars(frame)
        }
    }

    private fun DrawScope.circular(frame: SpectrumFrame, curve: RingCurve) {
        bounds.update(frame.bass)
        val stroke = bounds.stroke * side
        val base = bounds.base * side
        val reach = bounds.outer * side - base
        val hole = Rect(center, bounds.inner * side)
        val trail = frame.trail
        if (trail != null) {
            for (layer in (if (look.echo) softness.lastIndex else 0) downTo 0) {
                curve.trace(if (layer == 0) frame.bins else trail.behind(layer), softness[layer])
                for (i in curve.radius.indices) {
                    val level = (curve.radius[i] * gain).coerceIn(0f, 1f)
                    val rise = .035f * layer + (.62f + .075f * layer) * level.pow(1.1f)
                    curve.radius[i] = base + reach * min(1f, rise)
                }
                outline(curve)
                if (layer == 0) drawPath(path, haloColors[layer], style = Stroke(stroke, join = StrokeJoin.Round))
                path.addOval(hole)
                drawPath(path, haloColors[layer])
            }
        } else {
            curve.trace(frame.bins, softness = 0)
            for (i in curve.radius.indices) {
                curve.radius[i] = base + reach * (curve.radius[i] * gain).coerceIn(0f, 1f).pow(.7f)
            }
            outline(curve)
            drawPath(path, ink, style = Stroke(stroke, join = StrokeJoin.Round))
            path.addOval(hole)
            drawPath(path, ink, alpha = .16f)
            if (look.echo) {
                for (i in curve.radius.indices) curve.radius[i] = base + (curve.radius[i] - base) * .55f
                outline(curve)
                drawPath(path, ink, alpha = .45f, style = Stroke(stroke * .67f, join = StrokeJoin.Round))
            }
        }
        if (look.tips) {
            val tip = bounds.tip * side
            // Thin out markers on dense spectra so they remain separate from the outline.
            val stride = max(1, (tip * frame.bins.size / base).roundToInt())
            for (band in frame.peaks.indices step stride) {
                val i = 3 * band
                val peak = frame.peaks[band]
                if (peak <= .01f) continue
                val distance = min(bounds.outer * side, base + reach * (peak * gain).coerceIn(0f, 1f).pow(.7f) + 2 * tip)
                val dx = curve.x[i] * distance
                val y = center.y + curve.y[i] * distance
                drawCircle(ink, tip, Offset(center.x + dx, y))
                if (i != 0 && i != curve.radius.lastIndex) drawCircle(ink, tip, Offset(center.x - dx, y))
            }
        }
    }

    private fun DrawScope.outline(curve: RingCurve) {
        path.reset()
        path.fillType = PathFillType.EvenOdd
        path.moveTo(center.x, center.y - curve.radius.first())
        for (i in 1..curve.radius.lastIndex) {
            path.lineTo(center.x + curve.x[i] * curve.radius[i], center.y + curve.y[i] * curve.radius[i])
        }
        for (i in curve.radius.lastIndex - 1 downTo 1) {
            path.lineTo(center.x - curve.x[i] * curve.radius[i], center.y + curve.y[i] * curve.radius[i])
        }
        path.close()
    }

    private fun DrawScope.wave(wave: SpectrumWave) {
        val half = center.y - waveWidth / 2
        drawLine(colors.ink.copy(alpha = .18f), Offset(0f, center.y), Offset(size.width, center.y))
        for (layer in (if (look.echo) 2 else 0) downTo 0) {
            val line = wave.lines[layer]
            path.reset()
            for (i in line.indices) {
                val x = waveWidth / 2 + i * (size.width - waveWidth) / line.lastIndex
                val y = center.y - (line[i] * gain).coerceIn(-1f, 1f) * half
                if (i == 0) path.moveTo(x, y) else path.lineTo(x, y)
            }
            val alpha = when (layer) {
                0 -> 1f
                1 -> .5f
                else -> .35f
            }
            drawPath(path, ink, alpha, style = if (layer == 0) mainStroke else echoStroke)
        }
    }

    private fun DrawScope.bars(frame: SpectrumFrame) {
        val left = (size.width - frame.bins.size * slot) / 2
        val base = size.height * .97f
        val corner = CornerRadius(barWidth * look.rounding.coerceIn(0, 100) / 200f)
        for (i in frame.bins.indices) {
            val x = left + (i + .5f) * slot
            val level = (frame.bins[i] * gain).coerceIn(0f, 1f)
            val peak = (frame.peaks[i] * gain).coerceIn(0f, 1f)
            val height = max(min(barWidth, side * .025f), level * barHeight)
            if (blocks != null) {
                val bottom = Offset(x, base)
                val lit = max(1, (rows * level).roundToInt())
                drawLine(colors.ink.copy(alpha = .07f), bottom, Offset(x, base - barHeight), barWidth, pathEffect = blocks)
                drawLine(barInk, bottom, Offset(x, base - lit * pitch), barWidth, pathEffect = blocks)
            } else {
                drawRoundRect(barInk, Offset(x - barWidth / 2, base - height), Size(barWidth, height), corner)
            }
            if (look.tips && peak > .01f) {
                val top = base - max(height, peak * barHeight) - tipHeight * 1.5f
                drawRoundRect(barInk, Offset(x - barWidth / 2, top), Size(barWidth, tipHeight), corner)
            }
        }
    }
}
