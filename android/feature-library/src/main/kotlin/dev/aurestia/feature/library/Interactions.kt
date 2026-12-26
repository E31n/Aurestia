package dev.aurestia.feature.library

import androidx.compose.runtime.mutableStateMapOf
import kotlin.math.roundToInt

internal enum class Swipe { Queue, Like }

internal data class Swipes(val queue: Boolean = true, val like: Boolean = true) {
    fun action(distanceDp: Float): Swipe? = when {
        queue && distanceDp >= 64f -> Swipe.Queue
        like && distanceDp <= -64f -> Swipe.Like
        else -> null
    }
}

// A playlist can contain the same recording more than once. Preserve both
// positions for removal and play selections in list order, even across pages.
internal class Selection<T> {
    private val entries = mutableStateMapOf<Int, T>()
    val empty get() = entries.isEmpty()
    val count get() = entries.size
    operator fun contains(index: Int) = index in entries
    fun toggle(index: Int, value: T) {
        if (index in entries) entries.remove(index) else entries[index] = value
    }
    fun ordered() = entries.toSortedMap()
    fun clear() = entries.clear()
}

internal fun dropIndex(index: Int, distance: Float, height: Int, count: Int): Int =
    (index + (distance / height.coerceAtLeast(1)).roundToInt()).coerceIn(0, (count - 1).coerceAtLeast(0))

// Probe the sorted library by offset, without loading or indexing every song.
internal suspend fun firstLetter(count: Int, letter: Char, sortKey: suspend (Int) -> String): Int {
    if (letter == '#' || count == 0) return 0
    var left = 0
    var right = count
    val prefix = letter.lowercase()
    while (left < right) {
        val middle = left + (right - left) / 2
        if (sortKey(middle).lowercase() < prefix) left = middle + 1 else right = middle
    }
    return left.coerceAtMost(count - 1)
}

internal fun rememberTerm(old: List<String>, input: String): List<String> {
    val term = input.trim()
    if (term.isEmpty() || term.length > 200) return old
    return (listOf(term) + old.filterNot { it.equals(term, ignoreCase = true) }).take(10)
}
