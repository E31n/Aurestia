package dev.aurestia.live

import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithCache
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.drawscope.scale
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.compose.currentStateAsState
import dev.aurestia.bridge.SpectrumLook
import dev.aurestia.design.Tokens

enum class SpectrumStyle(val circular: Boolean = false) { Bars, Ring(true), Wave, Halo(true) }
typealias SpectrumColorStyle = dev.aurestia.design.MusicColorStyle
typealias SpectrumColors = dev.aurestia.design.MusicColors

data class SpectrumSettings(
    val style: SpectrumStyle = SpectrumStyle.Bars,
    val bars: Int = 64,
    val sensitivity: Float = 1f,
    val look: SpectrumLook = SpectrumLook(),
    val colorStyle: SpectrumColorStyle = SpectrumColorStyle.Tonal,
    val blurredBackground: Boolean = true,
    val rotate: Boolean = false,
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

@Composable
fun Spectrum(
    playing: Boolean,
    settings: SpectrumSettings,
    modifier: Modifier = Modifier,
    samples: SpectrumSource? = LocalSpectrum.current,
    palette: SpectrumColors? = null,
    clock: SpectrumClock? = null,
    cover: (@Composable (Modifier) -> Unit)? = null,
) {
    val reduced = Tokens.reduceMotion
    val theme = Tokens.colors
    val source = palette ?: remember(theme) { SpectrumColors(theme.viz1, theme.viz2, theme.viz3, theme.ink) }
    val colors = if (theme.gradients) source else source.copy(viz2 = source.viz1, viz3 = source.viz1)
    val count = settings.bars.coerceIn(8, 192)
    val motion = clock ?: if (settings.style.circular && settings.rotate) remember { SpectrumClock() } else null
    val frame = remember(count, settings.style, playing, reduced, samples) {
        mutableStateOf(SpectrumFrame(count, settings.style), neverEqualPolicy())
    }
    SpectrumFrames(playing, samples) { input, seconds ->
        val current = frame.value
        current.update(input, settings, seconds)
        motion?.advance(current.energy, seconds)
        frame.value = current
    }
    // Read the frame only in draw/layer callbacks. The cover never needs to recompose on a beat.
    val drawing = Modifier.graphicsLayer {
        rotationZ = motion?.degrees(settings) ?: 0f
    }.drawWithCache {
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
