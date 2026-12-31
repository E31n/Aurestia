// Adapted from sympHH, Copyright (c) Ichi-Kawaii, GPL-3.0-only. See android/feature-player/NOTICE.md.
package dev.aurestia.feature.player

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.layout.ContentScale
import dev.aurestia.bridge.CoreClient
import dev.aurestia.bridge.CoverId
import dev.aurestia.design.Tokens
import dev.aurestia.design.rememberCoverModel
import dev.aurestia.live.SpectrumClock
import dev.aurestia.live.SpectrumColorStyle
import dev.aurestia.live.SpectrumColors
import dev.aurestia.live.SpectrumSettings
import java.io.File
import kotlin.math.cos
import kotlin.math.exp
import kotlin.math.roundToInt
import kotlin.math.sin
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

private const val SIDE = 48

private class CoverSample(val pixels: IntArray, val seed: Color?)

private fun sampleCover(model: Any): CoverSample? {
    val options = BitmapFactory.Options()
    fun decode() = when (model) {
        is File -> BitmapFactory.decodeFile(model.path, options)
        is ByteArray -> BitmapFactory.decodeByteArray(model, 0, model.size, options)
        else -> null
    }
    // A provider may return the original even when asked for a thumbnail.
    options.inJustDecodeBounds = true
    decode()
    val edge = maxOf(options.outWidth, options.outHeight)
    if (edge <= 0) return null
    options.inJustDecodeBounds = false
    options.inSampleSize = 1
    while (edge / options.inSampleSize > SIDE * 4) options.inSampleSize *= 2
    val source = decode() ?: return null
    val small = Bitmap.createScaledBitmap(source, SIDE, SIDE, true)
    val pixels = IntArray(SIDE * SIDE)
    small.getPixels(pixels, 0, SIDE, 0, 0, SIDE, SIDE)
    return CoverSample(pixels, coverSeed(pixels))
}

/** Two separable Gaussian passes at thumbnail resolution, independent of screen size. */
internal fun blurCover(pixels: IntArray): IntArray {
    val weights = FloatArray(19) { i ->
        val d = i - 9
        exp(-(d * d) / (2f * 3.6f * 3.6f))
    }
    val total = weights.sum()
    fun pass(source: IntArray, horizontal: Boolean) = IntArray(SIDE * SIDE) { i ->
        val x = i % SIDE
        val y = i / SIDE
        var r = 0f
        var g = 0f
        var b = 0f
        for (k in weights.indices) {
            val offset = k - 9
            val index = if (horizontal) y * SIDE + (x + offset).coerceIn(0, SIDE - 1)
                else (y + offset).coerceIn(0, SIDE - 1) * SIDE + x
            val pixel = source[index]
            val weight = weights[k] * (pixel ushr 24) / 255f
            r += weight * (pixel ushr 16 and 255)
            g += weight * (pixel ushr 8 and 255)
            b += weight * (pixel and 255)
        }
        0xff000000.toInt() or ((r / total).roundToInt() shl 16) or
            ((g / total).roundToInt() shl 8) or (b / total).roundToInt()
    }
    return pass(pass(pixels, true), false)
}

/** Only the prepared image moves. Playback, FFT and layout changes don't repeat the blur. */
@Composable
internal fun StageBackdrop(
    core: CoreClient,
    cover: CoverId?,
    settings: SpectrumSettings,
    clock: SpectrumClock,
    modifier: Modifier,
): SpectrumColors = key(core, cover) {
    val theme = Tokens.colors
    val dark = theme.background.luminance() < .4f
    val style = settings.colorStyle
    val model = rememberCoverModel(core, cover, 192)
    val sample by produceState<CoverSample?>(null, model) {
        value = if (model == null) null else try {
            withContext(Dispatchers.IO) { sampleCover(model) }
        } catch (e: CancellationException) {
            throw e
        } catch (_: Exception) {
            null
        }
    }
    val colors = remember(sample, style, dark, theme) {
        val fallback = if (sample != null && style == SpectrumColorStyle.Faithful) Color.Gray else theme.viz1
        stageColors(sample?.seed ?: fallback, style, dark)
    }
    Box(modifier.background(theme.background))
    if (settings.blurredBackground) {
        val pixels = sample?.pixels
        val soft by produceState<IntArray?>(null, pixels) {
            value = pixels?.let { withContext(Dispatchers.Default) { blurCover(it) } }
        }
        val image = key(soft, style, dark) {
            produceState<ImageBitmap?>(null) {
                val input = soft ?: return@produceState
                value = withContext(Dispatchers.Default) {
                    val toned = IntArray(input.size) { backdropTone(Color(input[it]), style, dark).toArgb() }
                    Bitmap.createBitmap(toned, SIDE, SIDE, Bitmap.Config.ARGB_8888).asImageBitmap()
                }
            }.value
        }
        if (image != null) {
            // A centred 7% overscan gives the image 3.5% of travel in each direction.
            val reduced = Tokens.reduceMotion
            Image(image, null, modifier.clipToBounds().graphicsLayer {
                if (!reduced) {
                    val turn = clock.radians
                    scaleX = 1.07f
                    scaleY = 1.07f
                    translationX = size.width * .035f * sin(turn)
                    translationY = size.height * .035f * cos(turn)
                }
            }, contentScale = ContentScale.FillBounds)
        } else {
            Box(modifier.background(Brush.linearGradient(listOf(
                colors.viz1.copy(alpha = .22f), colors.viz3.copy(alpha = .08f),
            ))))
        }
        // The header, transport and switcher sit at the edges in portrait.
        val shade = theme.background.copy(alpha = .62f)
        Box(modifier.background(Brush.verticalGradient(listOf(shade, Color.Transparent, shade))))
    }
    colors
}
