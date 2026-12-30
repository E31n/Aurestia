package dev.aurestia.feature.player

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawWithCache
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.aurestia.bridge.*
import dev.aurestia.design.*
import dev.aurestia.live.*

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun VisualizerStage(
    core: CoreClient, track: Track, playback: PlaybackSlice, stage: MutableState<SpectrumSettings>,
    immersive: Boolean,
) {
    var configuring by rememberSaveable { mutableStateOf(false) }
    val settings = stage.value
    val c = Tokens.colors
    val playing = playback.status == PlayStatus.Playing
    val pause = playback.status.canPause
    val action = stringResource(if (pause) R.string.now_playing_pause else R.string.now_playing_play)
    Column(Modifier.fillMaxSize(), horizontalAlignment = Alignment.CenterHorizontally) {
        if (immersive) {
            Column(Modifier.fillMaxWidth().padding(horizontal = 26.dp, vertical = 10.dp),
                verticalArrangement = Arrangement.spacedBy(4.dp)) {
                Text(track.title, style = Tokens.type.headlineLarge, maxLines = 1, overflow = TextOverflow.Ellipsis)
                Text(track.artists.joinToString { it.name }, style = Tokens.type.titleMedium, color = c.accent,
                    maxLines = 1, overflow = TextOverflow.Ellipsis)
                playback.format?.let {
                    Text(formatParts(it).joinToString(stringResource(R.string.player_format_separator)),
                        style = Tokens.type.labelMedium, color = c.inkMuted, maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
            }
        }
        BoxWithConstraints(Modifier.weight(1f).fillMaxWidth().padding(horizontal = 12.dp)
            .clickable(role = Role.Button, onClickLabel = action) { core.control(PlaybackIntent.Toggle) }
            .drawWithCache {
                val glow = Brush.radialGradient(listOf(c.viz1.copy(alpha = .33f), Color.Transparent),
                    radius = size.minDimension.coerceAtLeast(1f) * .62f)
                onDrawBehind { drawRect(glow) }
            }, contentAlignment = Alignment.Center) {
            Spectrum(playing, settings, Modifier.fillMaxSize())
            if (settings.style == SpectrumStyle.Ring) {
                val diameter = minOf(maxWidth, maxHeight) * settings.ringDiameterFraction() * .96f
                Cover(core, track.cover, Modifier.size(diameter).clip(CircleShape), px = 768)
            }
            if (!pause) {
                AppIcon("play", action, Modifier.size(56.dp).background(c.surface.copy(alpha = .85f), CircleShape)
                    .padding(14.dp), tint = c.ink)
            }
        }
        if (immersive) {
            val style = when (settings.style) {
                SpectrumStyle.Ring -> R.string.visualizer_ring
                SpectrumStyle.Bars -> R.string.visualizer_bars
                SpectrumStyle.Wave -> R.string.visualizer_wave
            }
            TextButton({ configuring = true }) {
                AppIcon("soundwave", modifier = Modifier.size(19.dp))
                Text(stringResource(style), Modifier.padding(horizontal = 9.dp), style = Tokens.type.labelLarge)
                AppIcon("alt-arrow-down", modifier = Modifier.size(17.dp))
            }
        }
    }
    if (configuring) {
        ModalBottomSheet(onDismissRequest = { configuring = false }, containerColor = c.surface) {
            Column(Modifier.verticalScroll(rememberScrollState()).padding(horizontal = 24.dp, vertical = 16.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp)) {
                StageOptions(core, stage)
            }
        }
    }
}
