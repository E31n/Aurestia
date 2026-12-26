package dev.aurestia.aurestia

import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream
import java.io.IOException
import kotlinx.coroutines.*
import org.junit.Assert.*
import org.junit.Test

class ExternalAudioTest {
    @Test
    fun honorsByteLimitAcrossChunks() = runBlocking {
        val bytes = ByteArray(65_537) { it.toByte() }
        val full = ByteArrayOutputStream()
        copyAudio(bytes.inputStream(), full, bytes.size.toLong())
        assertArrayEquals(bytes, full.toByteArray())

        val partial = ByteArrayOutputStream()
        try {
            copyAudio(bytes.inputStream(), partial, bytes.size.toLong() - 1)
            fail("The import exceeded its byte limit")
        } catch (_: IOException) {
            assertTrue(partial.size() < bytes.size)
        }
    }

    @Test
    fun cancellationDuringReadStopsWrites() = runBlocking {
        val output = ByteArrayOutputStream()
        val job = launch {
            val owner = this
            val input = object : ByteArrayInputStream(ByteArray(10)) {
                override fun read(buffer: ByteArray, offset: Int, length: Int): Int {
                    owner.cancel()
                    return super.read(buffer, offset, length)
                }
            }
            copyAudio(input, output, 100)
        }
        job.join()
        assertTrue(job.isCancelled)
        assertEquals(0, output.size())
    }
}
