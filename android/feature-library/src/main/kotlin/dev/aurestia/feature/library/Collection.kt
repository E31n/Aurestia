package dev.aurestia.feature.library

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.*
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import dev.aurestia.bridge.*
import dev.aurestia.design.*

@Composable
internal fun trackCount(count: Int) = pluralStringResource(R.plurals.lib_tracks_count, count, count)

@Composable
internal fun collectionInfo(count: Int, durationMs: Long): String {
    val duration = when {
        durationMs >= 60_000 -> stringResource(R.string.lib_minutes, durationMs / 60_000)
        durationMs > 0 -> stringResource(dev.aurestia.design.R.string.design_time, 0, durationMs / 1000)
        else -> null
    }
    return listOfNotNull(trackCount(count), duration).joinToString(" · ")
}

@Composable
internal fun Section(title: String, action: @Composable () -> Unit = {}) {
    Row(Modifier.fillMaxWidth().heightIn(min = 48.dp).padding(start = 20.dp, end = 12.dp),
        verticalAlignment = Alignment.CenterVertically) {
        Text(title, Modifier.weight(1f).semantics { heading() }, style = Tokens.type.titleLarge,
            fontWeight = FontWeight.Bold)
        action()
    }
}

@Composable
internal fun CollectionArt(core: CoreClient, cover: CoverId?, modifier: Modifier, content: @Composable () -> Unit) {
    val colors = Tokens.colors
    Box(modifier.clipToBounds()) {
        // Measure the square cover at full width and crop its centre to the banner.
        Cover(core, cover, Modifier.matchParentSize().wrapContentHeight(unbounded = true).fillMaxWidth(), px = 768)
        Box(Modifier.matchParentSize().background(Brush.verticalGradient(listOf(
            colors.background.copy(alpha = .52f), colors.background.copy(alpha = .12f),
            colors.background.copy(alpha = .72f), colors.background,
        ))))
        content()
    }
}

@Composable
internal fun CollectionBack(back: () -> Unit) {
    IconButton(back) {
        AppIcon("arrow-left", stringResource(dev.aurestia.design.R.string.design_back), tint = Tokens.colors.ink)
    }
}

@Composable
internal fun collectionActions(
    model: LibraryModel,
    target: PlayTarget,
    add: (PlayTarget) -> Unit,
): List<Pair<String, () -> Unit>> = listOf(
    stringResource(R.string.lib_add_queue) to { model.append(target) },
    stringResource(R.string.lib_add_playlist) to { add(target) },
    stringResource(R.string.lib_download) to { model.download(target) },
)

@Composable
internal fun PlaybackButtons(model: LibraryModel, target: PlayTarget) {
    Row(Modifier.fillMaxWidth().padding(horizontal = 20.dp, vertical = 14.dp),
        horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        for (shuffle in listOf(false, true)) {
            val colors = Tokens.colors
            Button({ model.play(target, shuffle = shuffle) }, Modifier.weight(1f).heightIn(min = 48.dp),
                shape = CircleShape, contentPadding = PaddingValues(horizontal = 8.dp, vertical = 8.dp),
                colors = ButtonDefaults.buttonColors(
                    containerColor = if (shuffle) colors.surfaceRaised else colors.accent,
                    contentColor = if (shuffle) colors.ink else colors.accentInk,
                )) {
                AppIcon(if (shuffle) "shuffle" else "play", modifier = Modifier.size(20.dp))
                Spacer(Modifier.width(8.dp))
                Text(stringResource(if (shuffle) R.string.lib_shuffle else R.string.lib_play),
                    style = Tokens.type.labelLarge, fontWeight = FontWeight.SemiBold)
            }
        }
    }
}
