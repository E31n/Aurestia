package dev.aurestia.design

import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.*
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import coil3.compose.AsyncImage
import dev.aurestia.bridge.*
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.withContext
import java.io.File

@Composable
fun rememberCoverModel(core: CoreClient, cover: CoverId?, px: Int): Any? {
    val model by produceState<Any?>(null, core, cover, px) {
        value = null
        if (cover != null) value = try {
            withContext(Dispatchers.IO) {
                when (val data = (core.query(Query.Cover(cover, px)) as? QueryResult.Cover)?.value) {
                    is CoverData.Path -> File(data.value)
                    is CoverData.Bytes -> ByteArray(data.value.size) { data.value[it].toByte() }
                    null -> null
                }
            }
        } catch (e: CancellationException) {
            throw e
        } catch (_: Exception) { null }
    }
    return model
}

@Composable
fun Cover(core: CoreClient, cover: CoverId?, modifier: Modifier = Modifier, description: String? = null, px: Int = 192) {
    val model = rememberCoverModel(core, cover, px)
    val c = Tokens.colors
    Box(modifier.aspectRatio(1f).clip(Tokens.shapes.small)
        .background(Brush.linearGradient(listOf(c.accentSoft, c.surfaceRaised)))
        .semantics { if (description != null) contentDescription = description },
        contentAlignment = Alignment.Center) {
        AppIcon("vinyl", modifier = Modifier.fillMaxSize(.46f), tint = c.accentSoftInk)
        if (model != null) AsyncImage(model, null, Modifier.matchParentSize(), contentScale = ContentScale.Crop)
    }
}

@Composable
fun CoverCard(core: CoreClient, cover: CoverId?, title: String, subtitle: String, modifier: Modifier = Modifier,
              onClick: () -> Unit) {
    Column(modifier.clip(Tokens.shapes.medium).focusOutline().clickable(role = Role.Button, onClick = onClick)) {
        Cover(core, cover, Modifier.fillMaxWidth().clip(Tokens.shapes.medium), px = 512)
        Spacer(Modifier.height(8.dp))
        Text(title, style = Tokens.type.titleMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
        Text(subtitle, style = Tokens.type.bodyMedium, maxLines = 1, overflow = TextOverflow.Ellipsis, color = Tokens.colors.inkMuted)
    }
}

/** The height of a song's row, loaded or not. With large text both grow, so nothing jumps while songs load. */
@Composable
fun trackRowHeight(): Dp = with(LocalDensity.current) {
    maxOf(68.dp, 14.dp + Tokens.type.titleMedium.lineHeight.toDp() + Tokens.type.bodyMedium.lineHeight.toDp())
}

@Composable
fun TrackRow(core: CoreClient, track: Track, onClick: () -> Unit, modifier: Modifier = Modifier,
             selected: Boolean = false, onLongClick: (() -> Unit)? = null, trailing: @Composable () -> Unit = {}) {
    val active = selected
    Row(modifier.fillMaxWidth().heightIn(min = trackRowHeight())
        .then(if (selected) Modifier.background(Tokens.colors.selection) else Modifier)
        .focusOutline().combinedClickable(role = Role.Button, onClick = onClick, onLongClick = onLongClick)
        .semantics { this.selected = active }.padding(start = 20.dp, end = 12.dp, top = 6.dp, bottom = 6.dp),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        Cover(core, track.cover, Modifier.size(48.dp))
        Column(Modifier.weight(1f)) {
            Text(track.title, style = Tokens.type.titleMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(track.artists.joinToString { it.name }.ifBlank { stringResource(R.string.kit_unknown_artist) },
                style = Tokens.type.bodyMedium, color = Tokens.colors.inkMuted, maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
        trailing()
    }
}

/** Only the viewport requests data. At most three 64-song pages remain attached to a visit. */
@Composable
fun TrackList(core: CoreClient, count: Int, load: suspend (offset: Int, limit: Int) -> List<Track>,
              onPlay: (Track, Int) -> Unit, modifier: Modifier = Modifier, revision: Any = Unit,
              state: LazyListState = rememberLazyListState(), trailing: @Composable (Track) -> Unit = {}) {
    val pages = remember(revision, count) { mutableStateMapOf<Int, List<Track>>() }
    val read by rememberUpdatedState(load)
    var retry by remember { mutableIntStateOf(0) }
    var failed by remember { mutableStateOf(false) }
    LaunchedEffect(state, revision, count, retry) {
        snapshotFlow { state.firstVisibleItemIndex / 64 }.collectLatest { page ->
            failed = false
            pages.keys.toList().filter { it !in page - 1..page + 1 }.forEach { pages.remove(it) }
            try {
                for (i in listOf(page, page + 1, page - 1)) {
                    if (i >= 0 && i * 64 < count && i !in pages) pages[i] = read(i * 64, 64)
                }
            } catch (e: CancellationException) { throw e }
            catch (_: Exception) { failed = true }
        }
    }
    LazyColumn(modifier, state = state) {
        items(count) { index ->
            val track = pages[index / 64]?.getOrNull(index % 64)
            if (track != null) TrackRow(core, track, { onPlay(track, index) }) { trailing(track) }
            else if (failed) TextButton({ retry++ }, Modifier.height(trackRowHeight())) { Text(stringResource(R.string.design_retry)) }
            else Spacer(Modifier.height(trackRowHeight()))
        }
    }
}

@Composable
fun TrackMenu(expanded: Boolean, onDismiss: () -> Unit, actions: List<Pair<String, () -> Unit>>) {
    AppMenu(expanded, onDismiss) {
        actions.forEach { (label, run) ->
            DropdownMenuItem(text = { Text(label) }, onClick = { onDismiss(); run() })
        }
    }
}
