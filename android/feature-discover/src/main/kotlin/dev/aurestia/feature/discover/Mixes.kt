package dev.aurestia.feature.discover

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.aurestia.bridge.*
import dev.aurestia.design.*

private val MixKind.title get() = when (this) {
    MixKind.ForYou -> R.string.disc_for_you
    MixKind.ForgottenFavorites -> R.string.disc_forgotten
    MixKind.MostPlayed -> R.string.disc_most
    MixKind.OnThisDay -> R.string.disc_today
    MixKind.RecentlyAdded -> R.string.disc_added
    is MixKind.SongRadio -> R.string.disc_radio
    is MixKind.VibeRadio -> R.string.disc_vibe
}

@Composable
internal fun Mixes(core: CoreClient, mixes: List<MixCard>) {
    val daily = mixes.firstOrNull { it.kind == MixKind.ForYou }
    val (radio, library) = mixes.filter { it != daily }.partition {
        it.kind is MixKind.SongRadio || it.kind is MixKind.VibeRadio
    }
    val play = stringResource(R.string.disc_play)
    LazyColumn(contentPadding = PaddingValues(vertical = 8.dp), verticalArrangement = Arrangement.spacedBy(18.dp)) {
        if (daily != null) item { DailyMix(core, daily) }
        if (library.isNotEmpty()) item {
            Text(stringResource(R.string.disc_library), Modifier.padding(horizontal = 20.dp).semantics { heading() },
                style = Tokens.type.titleLarge)
            BoxWithConstraints(Modifier.fillMaxWidth().padding(top = 12.dp)) {
                val width = ((maxWidth - 60.dp) / 3).coerceIn(96.dp, 164.dp)
                LazyRow(contentPadding = PaddingValues(horizontal = 20.dp), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    items(library) { mix ->
                        Column(Modifier.width(width).clip(Tokens.shapes.medium)
                            .clickable(onClickLabel = play, role = Role.Button) { core.play(PlayTarget.Mix(mix.kind)) }) {
                            LibraryArtwork(core, mix)
                            Text(stringResource(mix.kind.title), Modifier.padding(top = 8.dp), style = Tokens.type.labelLarge,
                                fontWeight = FontWeight.Bold, maxLines = 2, overflow = TextOverflow.Ellipsis)
                            Text(stringResource(R.string.disc_songs, mix.count), style = Tokens.type.bodySmall,
                                color = Tokens.colors.inkMuted)
                            mix.because?.let {
                                Text(stringResource(R.string.disc_because, it), style = Tokens.type.bodySmall,
                                    color = Tokens.colors.inkMuted, maxLines = 2, overflow = TextOverflow.Ellipsis)
                            }
                        }
                    }
                }
            }
        }
        items(radio) { mix ->
            Column(Modifier.fillMaxWidth().clickable(onClickLabel = play, role = Role.Button) {
                core.play(PlayTarget.Mix(mix.kind))
            }.padding(horizontal = 20.dp)) {
                mix.because?.let {
                    Text(stringResource(R.string.disc_because, it), Modifier.padding(bottom = 12.dp).semantics { heading() },
                        style = Tokens.type.titleLarge)
                }
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    Cover(core, mix.covers.firstOrNull(), Modifier.size(52.dp))
                    Column(Modifier.weight(1f)) {
                        Text(stringResource(mix.kind.title), style = Tokens.type.titleMedium)
                        Text(stringResource(R.string.disc_songs, mix.count), style = Tokens.type.bodySmall,
                            color = Tokens.colors.inkMuted)
                    }
                    AppIcon("play", play, tint = Tokens.colors.accent)
                }
            }
        }
    }
}

@Composable
private fun LibraryArtwork(core: CoreClient, mix: MixCard) {
    val art = Modifier.fillMaxWidth().aspectRatio(1f).clip(Tokens.shapes.medium)
    if (mix.covers.size < 4) {
        Cover(core, mix.covers.firstOrNull(), art, px = 512)
    } else {
        Column(art, verticalArrangement = Arrangement.spacedBy(2.dp)) {
            repeat(2) { row ->
                Row(Modifier.weight(1f), horizontalArrangement = Arrangement.spacedBy(2.dp)) {
                    repeat(2) { col ->
                        Cover(core, mix.covers[row * 2 + col], Modifier.weight(1f))
                    }
                }
            }
        }
    }
}

@Composable
private fun DailyMix(core: CoreClient, mix: MixCard) {
    val play = stringResource(R.string.disc_play)
    Box(Modifier.padding(horizontal = 20.dp).fillMaxWidth().clip(Tokens.shapes.large)
        .clickable(onClickLabel = play, role = Role.Button) { core.play(PlayTarget.Mix(mix.kind)) }) {
        Cover(core, mix.covers.firstOrNull(), Modifier.matchParentSize(), px = 768)
        Box(Modifier.matchParentSize().background(Brush.horizontalGradient(
            listOf(Color.Black.copy(alpha = .7f), Color.Transparent)
        )).background(Brush.verticalGradient(listOf(Color.Transparent, Color.Black.copy(alpha = .72f)))))
        Column(Modifier.fillMaxWidth().heightIn(min = 184.dp).padding(18.dp),
            verticalArrangement = Arrangement.SpaceBetween) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                AppIcon("aurestia-star", modifier = Modifier.size(20.dp), tint = Color.White)
                Text(stringResource(R.string.disc_daily), color = Color.White, style = Tokens.type.labelSmall,
                    letterSpacing = 1.8.sp, fontWeight = FontWeight.Bold)
            }
            Text(stringResource(R.string.disc_for_you), color = Color.White, fontSize = 48.sp, lineHeight = 54.sp,
                fontStyle = FontStyle.Italic, fontFamily = FontFamily.Serif, letterSpacing = (-2).sp)
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Column(Modifier.weight(1f)) {
                    Text(stringResource(R.string.disc_songs, mix.count), color = Color.White, style = Tokens.type.titleSmall)
                    Text(mix.because?.let { stringResource(R.string.disc_because, it) }
                        ?: stringResource(R.string.disc_for_you_why), color = Color.White, style = Tokens.type.bodySmall)
                }
                AppIcon("play", play, Modifier.size(48.dp).background(Tokens.colors.accent, CircleShape).padding(13.dp),
                    tint = Tokens.colors.accentInk)
            }
        }
    }
}
