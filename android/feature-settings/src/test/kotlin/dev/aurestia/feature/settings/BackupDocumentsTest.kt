package dev.aurestia.feature.settings

import dev.aurestia.bridge.Intent
import dev.aurestia.bridge.Query
import dev.aurestia.bridge.QueryResult
import dev.aurestia.bridge.RestorePreview
import dev.aurestia.bridge.Private
import dev.aurestia.bridge.SettingsIntent
import dev.aurestia.testing.FakeCore
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.test.runTest
import org.junit.Assert.*
import org.junit.Test
import java.io.ByteArrayOutputStream
import java.io.IOException
import java.nio.charset.CharacterCodingException

class BackupDocumentsTest {
    private val core = FakeCore()
    private val limit = 2 * 1024 * 1024

    @Test fun confirm_uses_the_exact_previewed_utf8_even_if_the_document_changes() = runTest {
        val data = Private("""{"name":"Café 🎧"}""" + "\n")
        val summary = RestorePreview(settings = 3, sources = listOf("Café 🎧"), skipped = 1)
        core.answer = { query ->
            when (query) {
                Query.ExportPreferences -> QueryResult.PreferencesBackup(data)
                Query.PreviewRestore(data) -> QueryResult.RestorePreview(summary)
                else -> error("Unexpected query")
            }
        }
        val file = ByteArrayOutputStream()
        core.writeBackup { file }
        assertArrayEquals(data.value.encodeToByteArray(), file.toByteArray())
        val pending = core.previewBackup { file.toByteArray().inputStream() }
        assertEquals(summary, pending.summary)
        assertTrue(core.intents.isEmpty())
        file.reset()
        pending.confirm(core)
        assertEquals(Intent.Settings(SettingsIntent.RestorePreferences(data)), core.intents.single())
    }

    @Test fun reads_at_most_one_byte_past_the_limit_and_accepts_the_exact_limit() = runTest {
        val input = ByteArray(limit + 20) { 32 }.inputStream()
        assertThrows(BackupTooLarge::class.java) { runBlocking { core.previewBackup { input } } }
        assertEquals(19, input.available())

        core.answer = { query ->
            assertEquals(Query.PreviewRestore(Private(" ".repeat(limit))), query)
            QueryResult.RestorePreview(RestorePreview(settings = 0, sources = emptyList(), skipped = 0))
        }
        core.previewBackup { ByteArray(limit) { 32 }.inputStream() }
        assertTrue(core.intents.isEmpty())
    }

    @Test fun oversized_utf8_export_does_not_open_the_destination() {
        core.answer = { QueryResult.PreferencesBackup(Private("é".repeat(limit / 2 + 1))) }
        assertThrows(BackupTooLarge::class.java) {
            runBlocking { core.writeBackup { error("Opened destination") } }
        }
    }

    @Test fun malformed_utf8_and_missing_streams_fail_without_a_restore() {
        core.answer = { query ->
            assertEquals(Query.ExportPreferences, query)
            QueryResult.PreferencesBackup(Private("{}"))
        }
        assertThrows(CharacterCodingException::class.java) {
            runBlocking { core.previewBackup { byteArrayOf(0xc3.toByte()).inputStream() } }
        }
        assertThrows(IOException::class.java) { runBlocking { core.previewBackup { null } } }
        assertThrows(IOException::class.java) { runBlocking { core.writeBackup { null } } }
        assertTrue(core.intents.isEmpty())
    }
}
