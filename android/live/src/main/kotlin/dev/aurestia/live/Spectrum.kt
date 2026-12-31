package dev.aurestia.live

import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithCache
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.drawscope.scale
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.compose.currentStateAsState
import dev.aurestia.bridge.SpectrumLook
import dev.aurestia.design.Tokens
import kotlin.math.*

enum class SpectrumStyle(val circular: Boolean = false) { Bars, Ring(true), Wave, Halo(true) }
enum class SpectrumColorStyle { Tonal, Vibrant, Expressive, Faithful, Mono }

data class SpectrumColors(val viz1: Color, val viz2: Color, val viz3: Color, val ink: Color)

data class SpectrumSettings(
    val style: SpectrumStyle = SpectrumStyle.Bars,
    val bars: Int = 64,
    val sensitivity: Float = 1f,
    val look: SpectrumLook = SpectrumLook(),
    val colorStyle: SpectrumColorStyle = SpectrumColorStyle.Tonal,
    val blurredBackground: Boolean = true,
)

/** Shared by the spectrum and the circular cover so resizing the hole keeps both aligned. */
fun SpectrumSettings.ringDiameterFraction(): Float {
    val diameter = if (style == SpectrumStyle.Halo) .58f else .96f * .52f
    // Leave room for the pulse while keeping the whole 100–160% slider range useful.
    if (style == SpectrumStyle.Halo && look.hole > 100) {
        return diameter + (.816f - diameter) * (look.hole.coerceAtMost(160) - 100) / 60
    }
    return (diameter * look.hole / 100).coerceIn(.1152f, .816f)
}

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

internal class SpectrumFrame(size: Int, style: SpectrumStyle = SpectrumStyle.Bars) {
    val bins = FloatArray(size)
    val peaks = FloatArray(size)
    val trail = if (style == SpectrumStyle.Halo) SpectrumTrail(size) else null
    val wave = if (style == SpectrumStyle.Wave) SpectrumWave() else null
    var bass = 0f
        private set

    fun update(input: FloatArray, settings: SpectrumSettings, seconds: Float) {
        val attack = 1f - exp(-seconds / (if (settings.style.circular) .014f else .022f))
        val release = 1f - exp(-seconds / (if (settings.style.circular) .075f else .095f))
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
        val low = (bins.size / 6).coerceAtLeast(1)
        var sum = 0f
        for (i in 0 until low) sum += bins[if (centred) (bins.lastIndex / 2 - i) else i]
        bass = sum / low
        trail?.advance(bins, seconds)
        wave?.update(bins, seconds)
    }
}

@Composable
fun Spectrum(
    playing: Boolean,
    settings: SpectrumSettings,
    modifier: Modifier = Modifier,
    samples: SpectrumSource? = LocalSpectrum.current,
    palette: SpectrumColors? = null,
    cover: (@Composable (Modifier) -> Unit)? = null,
) {
    val reduced = Tokens.reduceMotion
    val theme = Tokens.colors
    val colors = palette ?: remember(theme) { SpectrumColors(theme.viz1, theme.viz2, theme.viz3, theme.ink) }
    val count = settings.bars.coerceIn(8, 192)
    val frame = remember(count, settings.style, playing, reduced, samples) {
        mutableStateOf(SpectrumFrame(count, settings.style), neverEqualPolicy())
    }
    SpectrumFrames(playing, samples) { input, seconds ->
        frame.value = frame.value.apply { update(input, settings, seconds) }
    }
    // Read the frame only in draw/layer callbacks. The cover never needs to recompose on a beat.
    val drawing = Modifier.graphicsLayer().drawWithCache {
        val painter = SpectrumPainter(settings, colors, count, size)
        onDrawBehind {
            if (size.minDimension > 0f) {
                scale(1f, if (settings.look.flip) -1f else 1f) {
                    painter.draw(this, frame.value)
                }
            }
        }
    }
    if (settings.style.circular && cover != null) {
        BoxWithConstraints(modifier, contentAlignment = Alignment.Center) {
            Spacer(Modifier.matchParentSize().then(drawing))
            val diameter = minOf(maxWidth, maxHeight) * settings.ringDiameterFraction()
            cover(Modifier.size(diameter).graphicsLayer {
                scaleX = settings.coverScale(frame.value.bass)
                scaleY = scaleX
            })
        }
    } else {
        Spacer(modifier.then(drawing))
    }
}
