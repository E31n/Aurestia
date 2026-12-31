package dev.aurestia.feature.lyrics

import androidx.compose.foundation.layout.*
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.aurestia.bridge.LyricLayers
import dev.aurestia.bridge.LyricLine
import dev.aurestia.bridge.Voice
import dev.aurestia.design.Tokens
import dev.aurestia.live.LyricStyle
import dev.aurestia.live.SungLine

@Composable
internal fun GalleryLine(line: LyricLine, active: Boolean, layers: LyricLayers, now: () -> Int,
                         style: LyricStyle, modifier: Modifier, centered: Boolean = false) {
    val colors = Tokens.colors
    val type = Tokens.type
    val alignment = when {
        centered -> Alignment.CenterHorizontally
        line.voice == Voice.Second -> Alignment.End
        else -> Alignment.Start
    }
    val textAlign = when {
        centered -> TextAlign.Center
        line.voice == Voice.Second -> TextAlign.End
        else -> TextAlign.Start
    }
    val lead = type.headlineLarge.copy(fontSize = 24.sp, lineHeight = 30.sp, textAlign = textAlign)
    val ruby = type.labelSmall.copy(fontSize = 10.sp, lineHeight = 12.sp)
    val weight = if (active) FontWeight.SemiBold else FontWeight.Medium
    Column(modifier.fillMaxWidth(), horizontalAlignment = alignment, verticalArrangement = Arrangement.spacedBy(2.dp)) {
        // Keep ruby layout and timed word highlighting in the shared renderer. Give each supporting layer its own style.
        MaterialTheme(typography = type.copy(headlineLarge = lead, labelSmall = ruby)) {
            SungLine(line, active, layers.copy(romanized = false, translation = false), now,
                if (centered) Modifier.width(IntrinsicSize.Max) else Modifier, typography = style)
        }
        if (layers.romanized) line.romanized?.let {
            Text(it, style = style.applyTo(type.bodySmall.copy(fontWeight = weight, textAlign = textAlign)),
                color = if (active) colors.lyricActive else colors.inkMuted)
        }
        if (layers.translation) line.translation?.let {
            Text(it, style = style.applyTo(type.bodyMedium.copy(fontWeight = weight, textAlign = textAlign)),
                color = if (active && !centered) colors.lyricActive else if (active) colors.ink else colors.lyricIdle)
        }
    }
}
