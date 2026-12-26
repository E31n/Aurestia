package dev.aurestia.bridge

import java.util.concurrent.atomic.AtomicLong
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.yield
import org.junit.Assert.*
import org.junit.Test

class CoreTest {
    @Test fun turning_the_phone_loses_nothing() = runTest {
        val ids = AtomicLong()
        val inbox = Inbox<UiRequest>(ids)
        val notices = Inbox<Notice>(ids)
        val requests = Channel<UiRequest>(Channel.UNLIMITED)
        val messages = Channel<Notice>(Channel.UNLIMITED)
        repeat(17) { requests.send(UiRequest.Raise) }
        messages.send(Notice(NoticeLevel.Info, "hello", emptyMap(), null))
        backgroundScope.launch { inbox.collect { requests.receive() } }
        backgroundScope.launch { notices.collect { messages.receive() } }
        yield()
        val first = inbox.items.value.first()
        assertEquals(16, inbox.items.value.size)
        assertEquals(first, inbox.items.value.first())
        assertNotEquals(first.id, notices.items.value.single().id)
        inbox.done(first.id)
        inbox.done(first.id)
        yield()
        assertEquals(16, inbox.items.value.size)
        assertFalse(inbox.items.value.contains(first))
    }

    @Test fun errors_become_exceptions_with_codes() {
        val error = CoreError(ErrorCode.Certificate("0123"), "test", false, null)
        assertEquals(error.code, CoreException(error).code)
    }
}
