package dev.aurestia.live

import androidx.compose.foundation.layout.*
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithCache
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.drawscope.clipRect
import androidx.compose.ui.graphics.drawscope.translate
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.drawText
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.aurestia.bridge.*
import dev.aurestia.design.Tokens

// The wire uses UTF-8 bytes. Compose's layout APIs take UTF-16 positions.
internal fun String.charIndex(bytes: Int): Int {
    var count = 0
    var i = 0
    while (i < length && count < bytes) {
        val cp = codePointAt(i)
        count += when { cp < 128 -> 1; cp < 2048 -> 2; cp < 65536 -> 3; else -> 4 }
        i += Character.charCount(cp)
    }
    return i
}

internal fun LyricWord.share(now: Int, reduced: Boolean): Float = when {
    now < startMs -> 0f
    reduced || endMs <= startMs -> 1f
    else -> ((now - startMs).toFloat() / (endMs - startMs)).coerceAtMost(1f)
}

fun LyricsDoc.lineAt(now: Int): Int {
    if (sync == SyncLevel.None) return -1
    var lo = 0
    var hi = lines.size
    while (lo < hi) {
        val mid = (lo + hi) ushr 1
        if (lines[mid].startMs <= now) lo = mid + 1 else hi = mid
    }
    return lo - 1
}

data class LyricStyle(
    val percent: Int = 200,
    val bold: Boolean? = null,
    val italic: Boolean = false,
    val roomy: Boolean = false,
) {
    // Preserve the relative sizes of the lead, second voice, readings and translations.
    fun applyTo(base: TextStyle): TextStyle {
        val factor = percent.coerceIn(50, 300) / 200f
        return base.copy(
            fontSize = base.fontSize * factor,
            lineHeight = base.lineHeight * factor,
            letterSpacing = base.letterSpacing * factor,
            fontWeight = when (bold) {
                true -> FontWeight.Bold
                false -> FontWeight.Normal
                null -> base.fontWeight
            },
            fontStyle = if (italic) FontStyle.Italic else base.fontStyle,
        )
    }
}

@Composable
fun SungLine(
    line: LyricLine,
    active: Boolean,
    layers: LyricLayers,
    now: () -> Int,
    modifier: Modifier = Modifier,
    typography: LyricStyle = LyricStyle(),
) {
    val c = Tokens.colors
    val reduced = Tokens.reduceMotion
    val style = typography.applyTo(if (line.voice == Voice.Background) Tokens.type.titleLarge else Tokens.type.headlineLarge)
    val secondary = typography.applyTo(Tokens.type.bodyLarge)
    val measurer = rememberTextMeasurer()
    val readings = layers.reading && line.ruby.isNotEmpty()
    val rubyStyle = typography.applyTo(Tokens.type.labelSmall)
    val readingSpace = with(LocalDensity.current) { rubyStyle.lineHeight.toDp() }
    var layout by remember(line, style, readings) { mutableStateOf<TextLayoutResult?>(null) }
    val right = line.voice == Voice.Second
    Column(modifier.fillMaxWidth(), horizontalAlignment = if (right) Alignment.End else Alignment.Start) {
        Text(line.text, color = if (active) c.lyricActive else c.lyricIdle,
            style = if (readings) style.copy(lineHeight = (style.lineHeight.value + rubyStyle.lineHeight.value + 2f).sp) else style,
            onTextLayout = { layout = it },
            modifier = Modifier.padding(top = if (readings) readingSpace else 0.dp).drawWithCache {
                val result = layout
                if (result == null || line.text.isEmpty()) return@drawWithCache onDrawWithContent { drawContent() }
                val ruby = if (!readings) emptyList() else line.ruby.mapNotNull { r ->
                    val from = line.text.charIndex(r.from)
                    val to = line.text.charIndex(r.to)
                    if (from >= to) return@mapNotNull null
                    val rect = result.getPathForRange(from, to).getBounds()
                    val reading = measurer.measure(r.reading, style = rubyStyle)
                    reading to Offset(rect.center.x - reading.size.width / 2f,
                        result.getLineBaseline(result.getLineForOffset(from)) - style.fontSize.toPx() - reading.size.height)
                }
                val words = if (!active) emptyList() else line.words.mapNotNull { w ->
                    val from = line.text.charIndex(w.from)
                    val to = line.text.charIndex(w.to)
                    if (from >= to) null else w to result.getPathForRange(from, to).getBounds()
                }
                val fill = Brush.horizontalGradient(listOf(c.accent, c.lyricActive))
                onDrawWithContent {
                    drawContent()
                    for ((reading, pos) in ruby) drawText(reading, color = c.inkMuted, topLeft = pos)
                    if (words.isNotEmpty()) {
                        val time = now()
                        for ((word, rect) in words) {
                            val share = word.share(time, reduced)
                            if (share > 0f) {
                                val lift = if (!reduced && word.endMs - word.startMs > 1000)
                                    kotlin.math.sin(share * Math.PI).toFloat() * 2.dp.toPx() else 0f
                                clipRect(rect.left, rect.top - lift, rect.left + rect.width * share, rect.bottom) {
                                    translate(top = -lift) { drawText(result, brush = fill) }
                                }
                            }
                        }
                    }
                }
            })
        if (layers.romanized) line.romanized?.let { Text(it, style = secondary, color = c.inkMuted) }
        if (layers.translation) line.translation?.let { Text(it, style = secondary, color = c.inkMuted) }
    }
}
