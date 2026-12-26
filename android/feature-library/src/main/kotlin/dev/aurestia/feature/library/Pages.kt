package dev.aurestia.feature.library

import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.runtime.*
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.flow.collectLatest

internal const val PAGE = 64

internal data class Batch<T>(val items: List<T>, val total: Int)

/** One holder per query and revision. Only the viewport drives reads, never individual rows. */
internal class Pages<T>(private val read: suspend (Int) -> Batch<T>) {
    private val pages = mutableStateMapOf<Int, List<T>>()
    var total by mutableStateOf<Int?>(null)
        private set
    var failed by mutableStateOf(false)
        private set

    operator fun get(index: Int): T? = pages[index / PAGE]?.getOrNull(index % PAGE)

    suspend fun show(index: Int) {
        val center = index.coerceAtLeast(0) / PAGE
        failed = false
        try {
            pages.keys.toList().filter { it !in center - 2..center + 2 }.forEach { pages.remove(it) }
            for (page in listOf(center, center + 1, center - 1)) {
                if (page < 0 || page in pages || page * PAGE >= (total ?: Int.MAX_VALUE)) continue
                val result = read(page * PAGE)
                total = result.total
                pages[page] = result.items
            }
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (_: Exception) {
            failed = true
        }
    }
}

@Composable
internal fun <T> rememberPages(
    key: Any,
    state: LazyListState,
    headerCount: Int = 0,
    read: suspend (Int) -> Batch<T>,
): Pages<T> {
    val pages = remember(key) { Pages(read) }
    LaunchedEffect(pages, state, headerCount) {
        snapshotFlow { (state.firstVisibleItemIndex - headerCount).coerceAtLeast(0) / PAGE }
            .collectLatest { pages.show(it * PAGE) }
    }
    return pages
}
