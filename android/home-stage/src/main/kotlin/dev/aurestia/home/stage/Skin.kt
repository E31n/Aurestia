package dev.aurestia.home.stage

import androidx.compose.animation.core.*
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.shape.CutCornerShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Outline
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.drawscope.*
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.graphics.vector.PathParser
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import dev.aurestia.bridge.*
import dev.aurestia.bridge.Color as Ink
import dev.aurestia.design.Palette
import kotlin.math.*
import kotlinx.serialization.json.*

class TileContext(
    val core: CoreClient,
    val tile: Tile,
    val info: WidgetInfo?,
    val skin: Skin,
    val unit: Float,
    val motion: Boolean,
    private val palette: Palette,
    mode: Accent,
    picture: ArtState?,
) {
    private val custom = (tile.config as? JsonObject)?.get("aurestia.emblem")
    private val selected = (custom as? JsonPrimitive)?.contentOrNull
    val emblemPicture = picture?.takeIf { selected == "@picture" && it is ArtState.Ready }
    val config = (tile.config as? JsonObject)?.let { JsonObject(it - "aurestia.emblem") } ?: tile.config
    val emblem = (custom as? JsonObject)?.let { obj ->
        runCatching { contractJson.decodeFromJsonElement<Emblem>(obj) }.getOrNull()
            ?.takeIf { it.layers.size in 1..16 }
    } ?: skin.emblems[selected ?: tile.widget] ?: info?.emblem

    val look = skin.looks[tile.style.variant] ?: skin.looks[Variant.Tile]
        ?: TileLook(Paint.Solid("surface"), "ink", "inkMuted")
    val fill = tile.style.fill ?: look.fill
    val lean = (tile.style.lean ?: look.lean)?.takeIf { it.size == 4 }
    val frosted = lean == null && (tile.style.frosted ?: look.frosted)
    val shape: Shape = run {
        val radius = ((tile.style.cornerSize ?: look.cornerSize).coerceAtLeast(0f) * unit).dp
        val corner = tile.style.corner ?: look.corner
        when {
            lean != null || corner == Corner.Torn -> PaperShape(lean, unit, radius.value)
            corner == Corner.Cut -> CutCornerShape(radius)
            corner == Corner.Round -> RoundedCornerShape(radius)
            else -> RoundedCornerShape(0.dp)
        }
    }
    private val baseAccent = when (mode) {
        Accent.Auto -> palette.accent
        Accent.Neutral -> palette.ink
        is Accent.Fixed -> hex(mode.color) ?: palette.accent
    }
    val accent = tile.style.accent?.let { token(it, baseAccent) } ?: baseAccent
    val ink = token(tile.style.ink ?: look.ink, accent)
    val muted = if (tile.style.ink != null) ink.copy(alpha = .74f) else token(look.inkMuted, accent)

    fun color(value: Ink): Color = when (value) {
        is Ink.Fixed -> hex(value.value) ?: ink
        is Ink.Token -> color(value.value)
    }

    fun color(name: String) = when (name) {
        "ink" -> ink
        "inkMuted" -> muted
        // Words in the tile's ink stand on it, and a dark tile keeps its light ink in a light app.
        "scrim" -> (if (ink.luminance() > .18f) Color.Black else Color.White).copy(alpha = palette.scrim.alpha)
        else -> when {
            name.startsWith("coverInk:") -> token("accentInk", accent)
            name.startsWith("cover:") -> accent
            else -> token(name, accent)
        }
    }

    private fun token(name: String, primary: Color): Color = with(palette) {
        when (name) {
            "background" -> background
            "surface" -> surface
            "surfaceRaised" -> surfaceRaised
            "overlay" -> overlay
            "scrim" -> scrim
            "border" -> border
            "borderStrong" -> borderStrong
            "inkMuted" -> inkMuted
            "inkSubtle" -> inkSubtle
            "accent" -> primary
            "accentInk" -> if (primary == palette.accent) accentInk else
                if (primary.luminance() > .18f) Color.Black else Color.White
            "accentSoft" -> accentSoft
            "accentSoftInk" -> accentSoftInk
            "positive" -> positive
            "warning" -> warning
            "danger" -> danger
            "focus" -> focus
            "selection" -> selection
            "lyricActive" -> lyricActive
            "lyricIdle" -> lyricIdle
            "viz1" -> viz1
            "viz2" -> viz2
            "viz3" -> viz3
            "veil" -> veil
            "sheet" -> sheet
            "sheetStrong" -> sheetStrong
            "sheetEdge" -> sheetEdge
            "hover" -> hover
            "press" -> press
            "transparent", "none" -> Color.Transparent
            else -> hex(name) ?: palette.ink
        }
    }

    // Resolve the gradient in the tile's own coordinate system.
    fun brush(w: Float, h: Float): Brush = when (val paint = fill) {
        is Paint.Solid -> SolidColor(token(paint.value, accent))
        is Paint.Linear -> {
            val stops = paint.stops.sortedBy { it.at }.map { it.at.coerceIn(0f, 1f) to token(it.color, accent) }
            if (stops.size < 2) SolidColor(stops.firstOrNull()?.second ?: palette.surface)
            else {
                val a = Math.toRadians(paint.angle.toDouble())
                val direction = Offset(sin(a).toFloat(), -cos(a).toFloat())
                val middle = Offset(w / 2, h / 2)
                val distance = abs(direction.x * middle.x) + abs(direction.y * middle.y)
                Brush.linearGradient(*stops.toTypedArray(), start = middle - direction * distance,
                    end = middle + direction * distance)
            }
        }
    }
}

private class PaperShape(
    private val lean: List<Point>?,
    private val unit: Float,
    private val roughness: Float,
) : Shape {
    override fun createOutline(size: androidx.compose.ui.geometry.Size, layoutDirection: LayoutDirection, density: Density): Outline {
        val path = Path()
        val w = size.width
        val h = size.height
        if (lean != null) {
            val corners = listOf(Offset.Zero, Offset(w, 0f), Offset(w, h), Offset(0f, h))
            lean.forEachIndexed { index, p ->
                val shifted = corners[index] + Offset(p.x, p.y) * (unit * density.density)
                if (index == 0) path.moveTo(shifted.x, shifted.y) else path.lineTo(shifted.x, shifted.y)
            }
        } else {
            // Fixed tooth positions keep the paper still on playback updates.
            val depth = minOf(roughness * density.density, size.minDimension * .12f)
            path.moveTo(0f, 0f)
            for (i in 1..32) path.lineTo(w * i / 32, depth * (i * 13 % 11) / 11)
            for (i in 1..20) path.lineTo(w - depth * (i * 7 % 13) / 13, h * i / 20)
            for (i in 1..32) path.lineTo(w * (32 - i) / 32, h - depth * (i * 7 % 11) / 11)
            for (i in 1..20) path.lineTo(depth * (i * 5 % 13) / 13, h * (20 - i) / 20)
        }
        path.close()
        return Outline.Generic(path)
    }
}

private fun hex(value: String): Color? {
    val digits = value.removePrefix("#")
    if (digits.length != 6 && digits.length != 8) return null
    val bits = digits.toLongOrNull(16)?.toInt() ?: return null
    return Color(if (digits.length == 8) Integer.rotateRight(bits, 8) else bits or (255 shl 24))
}

@Composable
fun ArtworkLayers(context: TileContext, layers: List<Layer>, modifier: Modifier) {
    val paths = remember(layers) {
        layers.mapNotNull { layer ->
            val path = runCatching { PathParser().parsePathString(layer.path).toPath() }.getOrNull()
            path?.let { layer to it }
        }
    }
    val animated = context.motion && layers.any { it.motion != LayerMotion.Still }
    val playback by context.core.playback.collectAsState()
    val bpm = playback.track?.bpm?.coerceIn(40f, 240f) ?: 100f
    val time = if (animated && playback.status == PlayStatus.Playing) {
        rememberInfiniteTransition(label = "emblem").animateFloat(0f, 64f,
            infiniteRepeatable(tween((3840000 / bpm).roundToInt(), easing = LinearEasing)), label = "beats")
    } else null
    Canvas(modifier) {
        scale(size.width / 100, size.height / 100, Offset.Zero) {
            for ((layer, path) in paths) {
                val phase = (time?.value ?: 0f) / layer.beats.coerceAtLeast(.1f) % 1
                val wave = sin(phase * 2f * PI.toFloat())
                val pivot = Offset(layer.pivot.x, layer.pivot.y)
                val alpha = if (layer.motion == LayerMotion.Blink && time != null) .65f + .35f * wave else 1f
                withTransform({
                    when (layer.motion) {
                        LayerMotion.Spin -> rotate(layer.by * phase, pivot)
                        LayerMotion.Swing -> rotate(layer.by * wave, pivot)
                        LayerMotion.SlideX -> translate(left = layer.by * wave)
                        LayerMotion.SlideY -> translate(top = layer.by * wave)
                        LayerMotion.Kick -> if (time != null) {
                            val factor = 1f + layer.by * (1f - phase).pow(4)
                            scale(factor, factor, pivot)
                        }
                        else -> Unit
                    }
                }) {
                    val dash = layer.dash.takeIf { d -> d.size >= 2 && d.size % 2 == 0 && d.all { it > 0f } }
                    val style = layer.line?.let {
                        androidx.compose.ui.graphics.drawscope.Stroke(it, pathEffect = dash?.let { d -> PathEffect.dashPathEffect(d.toFloatArray()) })
                    } ?: Fill
                    drawPath(path, context.color(layer.color), alpha = (alpha * layer.opacity).coerceIn(0f, 1f), style = style)
                }
            }
        }
    }
}
