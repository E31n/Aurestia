package dev.aurestia.design

import androidx.compose.animation.core.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.MotionDurationScale
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.*
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.aurestia.bridge.SettingKey
import dev.aurestia.bridge.ThemeSlice
import dev.aurestia.bridge.SettingsSlice
import androidx.compose.ui.graphics.lerp
import dev.aurestia.bridge.ThemeTokens
import kotlin.math.sqrt
import androidx.compose.ui.text.font.FontVariation
import androidx.compose.ui.text.ExperimentalTextApi
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull

// Wire colours put alpha last. Android's packed representation puts it first.
internal fun rgba(value: String): Color {
    val hex = value.removePrefix("#")
    val packed = hex.toLong(16).toInt()
    return Color(if (hex.length == 8) Integer.rotateRight(packed, 8) else packed or (255 shl 24))
}

@Immutable
class Palette(t: ThemeTokens, val style: MusicColorStyle = MusicColorStyle.Vibrant, val gradients: Boolean = true) {
    val background = rgba(t.background)
    val surface = rgba(t.surface)
    val surfaceRaised = rgba(t.surfaceRaised)
    val overlay = rgba(t.overlay)
    val scrim = rgba(t.scrim)
    val border = rgba(t.border)
    val borderStrong = rgba(t.borderStrong)
    val ink = rgba(t.ink)
    val inkMuted = rgba(t.inkMuted)
    val inkSubtle = rgba(t.inkSubtle)
    private val dark = background.luminance() < .45f
    private val weakest = minOf(background.luminance(), surface.luminance(), surfaceRaised.luminance())
    private fun accentColor(value: String) = if (dark) rgba(value) else rgba(value).readableOnLight(weakest)
    private val colors = if (style == MusicColorStyle.Tonal) null else
        musicColors(rgba(t.accent), style, dark, weakest)
    val accent = colors?.viz1 ?: accentColor(t.accent)
    val accentInk = if (colors == null && accent == rgba(t.accent)) rgba(t.accentInk) else
        if (accent.luminance() > .179f) Color.Black else Color.White
    val accentSoft = if (colors == null) rgba(t.accentSoft) else accent.copy(alpha = .16f)
    val accentSoftInk = if (colors == null) rgba(t.accentSoftInk) else lerp(ink, accent, .22f)
    val positive = rgba(t.positive)
    val warning = rgba(t.warning)
    val danger = rgba(t.danger)
    val focus = colors?.viz1 ?: accentColor(t.focus)
    val selection = if (colors == null) rgba(t.selection) else accent.copy(alpha = rgba(t.selection).alpha)
    val lyricActive = rgba(t.lyricActive)
    val lyricIdle = rgba(t.lyricIdle)
    val viz1 = colors?.viz1 ?: accentColor(t.viz1)
    val viz2 = if (gradients) colors?.viz2 ?: accentColor(t.viz2) else viz1
    val viz3 = if (gradients) colors?.viz3 ?: accentColor(t.viz3) else viz1
    val veil = rgba(t.veil)
    val sheet = rgba(t.sheet)
    val sheetStrong = rgba(t.sheetStrong)
    val sheetEdge = rgba(t.sheetEdge)
    val hover = rgba(t.hover)
    val press = rgba(t.press)
}

private val LocalPalette = staticCompositionLocalOf<Palette> { error("Missing AurestiaTheme") }
private val LocalReduced = staticCompositionLocalOf { false }

object Tokens {
    val colors: Palette @Composable get() = LocalPalette.current
    val reduceMotion: Boolean @Composable get() = LocalReduced.current
    val type: Typography @Composable get() = MaterialTheme.typography
    val shapes: Shapes @Composable get() = MaterialTheme.shapes
    val space = Spacing
    enum class Motion(val stiffness: Float, val damping: Float) {
        Snappy(420f, 34f), Smooth(260f, 28f), Soft(140f, 20f);
        fun <T> spec(reduced: Boolean): FiniteAnimationSpec<T> =
            if (reduced) snap() else spring(damping / (2 * sqrt(stiffness)), stiffness)
    }

    object Spacing {
        val xs = 4.dp
        val sm = 8.dp
        val md = 12.dp
        val lg = 16.dp
        val page = 24.dp
        val xl = 32.dp
    }
}

// One file holds every weight. Without the axis setting Android draws all of them as regular.
@OptIn(ExperimentalTextApi::class)
private fun inter(weight: FontWeight) = Font(R.font.inter_variable, weight,
    variationSettings = FontVariation.Settings(FontVariation.weight(weight.weight)))

private val inter = FontFamily(
    inter(FontWeight.Normal), inter(FontWeight.Medium), inter(FontWeight.SemiBold), inter(FontWeight.Bold),
)

private fun type(size: Int, weight: FontWeight = FontWeight.Normal) = TextStyle(
    fontFamily = inter, fontSize = size.sp, lineHeight = (size * 1.28f).sp, fontWeight = weight,
    letterSpacing = (if (size >= 20) -0.6f else -0.15f).sp, fontFeatureSettings = "tnum",
)

private val text = Typography(
    displayLarge = type(40, FontWeight.Bold), displayMedium = type(40, FontWeight.Bold),
    displaySmall = type(28, FontWeight.Bold), headlineLarge = type(28, FontWeight.Bold),
    headlineMedium = type(28, FontWeight.SemiBold), headlineSmall = type(20, FontWeight.SemiBold),
    titleLarge = type(20, FontWeight.SemiBold), titleMedium = type(16, FontWeight.Medium),
    titleSmall = type(14, FontWeight.Medium), bodyLarge = type(16), bodyMedium = type(14),
    bodySmall = type(13), labelLarge = type(14, FontWeight.Medium),
    labelMedium = type(13, FontWeight.Medium), labelSmall = type(12, FontWeight.Medium),
)

internal fun SettingsSlice.reduceMotion(animationScale: Float): Boolean =
    (values[SettingKey.ThemeReduceMotion] as? JsonPrimitive)?.booleanOrNull ?: (animationScale <= 0f)

@Composable
fun AurestiaTheme(theme: ThemeSlice, settings: SettingsSlice? = null, content: @Composable () -> Unit) {
    val style = settings?.musicColorStyle() ?: MusicColorStyle.Vibrant
    // Compose observes Android's animator duration scale for the lifetime of this window.
    val durationScale = rememberCoroutineScope().coroutineContext[MotionDurationScale]
    val reduced = settings?.reduceMotion(durationScale?.scaleFactor ?: 1f) ?: theme.reduceMotion
    val gradients = settings?.useGradients() ?: true
    val c = remember(theme.tokens, style, gradients) { Palette(theme.tokens, style, gradients) }
    val scheme = remember(c) {
        val base = if (c.background.luminance() < .45f) darkColorScheme() else lightColorScheme()
        base.copy(
            background = c.background, onBackground = c.ink, surface = c.surface, onSurface = c.ink,
            primary = c.accent, onPrimary = c.accentInk, primaryContainer = c.accentSoft,
            onPrimaryContainer = c.accentSoftInk, secondary = c.accent, onSecondary = c.accentInk,
            secondaryContainer = c.accentSoft, onSecondaryContainer = c.accentSoftInk,
            surfaceVariant = c.surfaceRaised, onSurfaceVariant = c.inkMuted, surfaceTint = c.accent,
            surfaceContainerLowest = c.background, surfaceContainerLow = c.surface,
            surfaceContainer = c.surface, surfaceContainerHigh = c.surfaceRaised,
            surfaceContainerHighest = c.surfaceRaised, outline = c.borderStrong, outlineVariant = c.border,
            scrim = c.scrim, error = c.danger, inverseSurface = c.ink, inverseOnSurface = c.background,
        )
    }
    CompositionLocalProvider(LocalPalette provides c, LocalReduced provides reduced, LocalContentColor provides c.ink) {
        MaterialTheme(
            colorScheme = scheme, typography = text,
            shapes = Shapes(small = RoundedCornerShape(8.dp), medium = RoundedCornerShape(12.dp), large = RoundedCornerShape(16.dp)),
            content = content,
        )
    }
}
