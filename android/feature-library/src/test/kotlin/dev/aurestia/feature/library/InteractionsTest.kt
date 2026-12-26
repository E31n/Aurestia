package dev.aurestia.feature.library

import org.junit.Assert.*
import org.junit.Test
import kotlinx.coroutines.test.runTest

class InteractionsTest {
    @Test fun swipe_right_queues_swipe_left_likes() {
        assertEquals(Swipe.Queue, Swipes().action(70f))
        assertEquals(Swipe.Like, Swipes().action(-70f))
        assertNull(Swipes(queue = false).action(70f))
        assertNull(Swipes(like = false).action(-70f))
        assertNull(Swipes().action(-20f))
    }

    @Test fun multi_select_by_long_press() {
        val selected = Selection<Long>()
        selected.toggle(0, 50L)
        selected.toggle(7, 50L)
        selected.toggle(3, 30L)
        selected.toggle(0, 50L)
        assertEquals(listOf(30L, 50L), selected.ordered().values.toList())
        selected.clear()
        assertTrue(selected.empty)
    }

    @Test fun playlist_reorder_by_handle() {
        assertEquals(5, dropIndex(2, 177f, 60, 10))
        assertEquals(0, dropIndex(1, -500f, 60, 10))
        assertEquals(9, dropIndex(8, 180f, 60, 10))
        assertEquals(2, dropIndex(2, 20f, 60, 10))
    }

    @Test fun fast_scroller_with_letters() = runTest {
        val names = listOf("1", "a", "e", "g", "g", "z")
        assertEquals(3, firstLetter(names.size, 'G') { names[it] })
        assertEquals(5, firstLetter(names.size, 'T') { names[it] })
        assertEquals(0, firstLetter(names.size, '#') { names[it] })
        assertEquals(5, firstLetter(names.size, 'Z') { names[it] })
    }

    @Test fun recent_searches_are_unique_and_bounded() {
        val old = listOf("Alpha", "Beta") + List(8) { it.toString() }
        assertEquals(listOf("beta", "Alpha"), rememberTerm(old, " beta ").take(2))
        assertEquals(old, rememberTerm(old, " "))
        assertEquals(10, rememberTerm(old, "new").size)
    }
}
