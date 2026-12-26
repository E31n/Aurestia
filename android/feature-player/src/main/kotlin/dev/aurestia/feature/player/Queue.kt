package dev.aurestia.feature.player

import androidx.compose.foundation.*
import androidx.compose.foundation.gestures.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.*
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.zIndex
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.aurestia.bridge.*
import dev.aurestia.design.*
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.flow.collectLatest

@Composable
fun QueueScreen(core: CoreClient, modifier: Modifier = Modifier) {
    val queue by core.queue.collectAsStateWithLifecycle()
    val q = queue
    val id = q.active
    val list = key(id) { rememberLazyListState(q.place ?: 0) }
    val pages = remember(id, q.revision) { mutableStateMapOf<Int, List<QueueItem>>() }
    var failed by remember { mutableStateOf(false) }
    var retry by remember { mutableIntStateOf(0) }
    LaunchedEffect(id, q.revision, q.count, retry) {
        snapshotFlow { list.firstVisibleItemIndex / 64 }.collectLatest { page ->
            failed = false
            pages.keys.toList().filter { it !in page - 1..page + 1 }.forEach { pages.remove(it) }
            try {
                for (n in listOf(page, page + 1, page - 1)) {
                    if (n < 0 || n * 64 >= q.count || n in pages) continue
                    val data = (core.query(Query.Queue(id, n * 64, 64)) as QueryResult.Queue).value
                    if (data.revision == q.revision) pages[data.offset / 64] = data.items
                }
            } catch (e: CancellationException) { throw e }
            catch (_: Exception) { failed = true }
        }
    }
    fun at(i: Int): QueueItem? {
        if (i !in 0 until q.count) return null
        val place = q.place ?: -1
        return pages[i / 64]?.getOrNull(i % 64) ?: if (i == place) q.current else q.next.getOrNull(i - place - 1)
    }
    fun send(action: QueueIntent) = core.dispatch(Intent.Queue(action))
    Column(modifier.fillMaxSize()) {
        if (q.queues.size > 1) Dropdown(q.queues.map { it.name }, q.queues.indexOfFirst { it.id == id }, Modifier.padding(start = 12.dp)) {
            send(QueueIntent.Switch(q.queues[it].id))
        }
        if (q.count == 0) EmptyState(stringResource(R.string.queue_empty_title), stringResource(R.string.queue_empty_help))
        if (failed) TextButton({ retry++ }) { Text(stringResource(R.string.queue_retry)) }
        LazyColumn(Modifier.fillMaxSize(), state = list) {
            items(q.count) { index ->
                val item = at(index)
                if (item == null) {
                    Spacer(Modifier.height(trackRowHeight()))
                    return@items
                }
                val place = q.place ?: -1
                val section = when {
                    index == place -> R.string.queue_section_now_playing
                    index < place -> if (index == 0) R.string.queue_section_played else null
                    index > place + 1 && at(index - 1)?.origin == item.origin -> null
                    item.origin == ItemOrigin.UserNext -> R.string.queue_section_next_in_queue
                    item.origin == ItemOrigin.Autoplay -> R.string.queue_section_autoplay
                    else -> R.string.queue_section_next_from
                }
                if (section != null) Text(stringResource(section), Modifier.padding(horizontal = 24.dp, vertical = 10.dp)
                    .semantics { heading() }, color = Tokens.colors.inkMuted, style = Tokens.type.labelLarge)
                key(id, item.ordinal) {
                    QueueRow(core, id, item, index == place, list, index) { target ->
                        val dest = target.coerceIn(0, q.count - 1)
                        val insert = if (dest > index) dest + 1 else dest
                        val before = at(insert)?.ordinal
                        if (dest != index && (insert == q.count || before != null))
                            send(QueueIntent.Move(id, item.ordinal, before))
                    }
                }
            }
        }
    }
}

@Composable
private fun QueueRow(core: CoreClient, id: Long, item: QueueItem, playing: Boolean,
                     list: LazyListState, index: Int, move: (Int) -> Unit) {
    var dx by remember { mutableFloatStateOf(0f) }
    var dy by remember { mutableFloatStateOf(0f) }
    fun send(intent: QueueIntent) = core.dispatch(Intent.Queue(intent))
    fun remove() = send(QueueIntent.Remove(id, listOf(item.ordinal)))
    val removeLabel = stringResource(R.string.queue_remove)
    val up = stringResource(R.string.queue_up)
    val down = stringResource(R.string.queue_down)
    val latestMove by rememberUpdatedState(move)
    val c = Tokens.colors
    Box(Modifier.fillMaxWidth().zIndex(if (dy != 0f) 1f else 0f)) {
        if (dx != 0f) AppIcon("trash-bin-trash", removeLabel, Modifier.align(if (dx < 0) Alignment.CenterEnd
            else Alignment.CenterStart).padding(horizontal = 20.dp), c.danger)
        Row(Modifier.fillMaxWidth().graphicsLayer { translationX = dx; translationY = dy }
            .then(if (dy != 0f) Modifier.background(c.surfaceRaised) else Modifier)
            .pointerInput(id, item.ordinal) {
                detectHorizontalDragGestures(onDragCancel = { dx = 0f }, onDragEnd = {
                    if (kotlin.math.abs(dx) >= size.width * .32f) remove()
                    dx = 0f
                }) { change, amount -> change.consume(); dx += amount }
            }.clickable(role = Role.Button) { send(QueueIntent.JumpTo(id, item.ordinal)) }
            .semantics { customActions = listOf(
                CustomAccessibilityAction(removeLabel) { remove(); true },
                CustomAccessibilityAction(up) { move(index - 1); true },
                CustomAccessibilityAction(down) { move(index + 1); true },
            ) }.padding(start = 24.dp, end = 12.dp, top = 8.dp, bottom = 8.dp),
            horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
            Cover(core, item.cover, Modifier.size(48.dp))
            Column(Modifier.weight(1f)) {
                Text(item.title, color = if (playing) c.accent else c.ink, style = Tokens.type.titleMedium,
                    maxLines = 1, overflow = TextOverflow.Ellipsis)
                Text(item.artist, color = c.inkMuted, style = Tokens.type.bodyMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
            Box(Modifier.size(48.dp).pointerInput(id, item.ordinal, index) {
                detectVerticalDragGestures(onDragCancel = { dy = 0f }, onDragEnd = {
                    val visible = list.layoutInfo.visibleItemsInfo
                    val source = visible.firstOrNull { it.index == index }
                    if (source != null) {
                        val center = source.offset + source.size / 2f + dy
                        visible.minByOrNull { kotlin.math.abs(it.offset + it.size / 2f - center) }?.let { latestMove(it.index) }
                    }
                    dy = 0f
                }) { change, amount -> change.consume(); dy += amount }
            }, contentAlignment = Alignment.Center) {
                AppIcon("hamburger-menu", stringResource(R.string.queue_drag), tint = c.inkMuted)
            }
        }
    }
}
