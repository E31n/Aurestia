package dev.aurestia.feature.settings

import dev.aurestia.bridge.CoreClient
import dev.aurestia.bridge.Intent
import dev.aurestia.bridge.Query
import dev.aurestia.bridge.QueryResult
import dev.aurestia.bridge.RestorePreview
import dev.aurestia.bridge.Private
import dev.aurestia.bridge.SettingsIntent
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import java.io.IOException
import java.io.InputStream
import java.io.OutputStream

private const val MAX_BACKUP_BYTES = 2 * 1024 * 1024

internal class BackupTooLarge : IOException()

// Keep the preview and its exact input together in memory. Never reopen a mutable document to confirm.
internal class PendingRestore(private val data: Private, val summary: RestorePreview) {
    fun confirm(core: CoreClient) = core.dispatch(Intent.Settings(SettingsIntent.RestorePreferences(data)))
}

internal suspend fun CoreClient.writeBackup(open: () -> OutputStream?) {
    val json = (query(Query.ExportPreferences) as QueryResult.PreferencesBackup).value.value
    if (json.length > MAX_BACKUP_BYTES) throw BackupTooLarge()
    val bytes = json.encodeToByteArray(throwOnInvalidSequence = true)
    if (bytes.size > MAX_BACKUP_BYTES) throw BackupTooLarge()
    currentCoroutineContext().ensureActive()
    (open() ?: throw IOException()).use { it.write(bytes) }
}

internal suspend fun CoreClient.previewBackup(open: () -> InputStream?): PendingRestore {
    // Providers may omit or misreport size. Read one extra byte to detect overflow without truncating.
    val bytes = ByteArray(MAX_BACKUP_BYTES + 1)
    var size = 0
    (open() ?: throw IOException()).use { input ->
        while (true) {
            currentCoroutineContext().ensureActive()
            val count = input.read(bytes, size, bytes.size - size)
            if (count < 0) break
            if (count == 0) throw IOException()
            size += count
            if (size > MAX_BACKUP_BYTES) throw BackupTooLarge()
        }
    }
    val data = Private(bytes.decodeToString(endIndex = size, throwOnInvalidSequence = true))
    val summary = (query(Query.PreviewRestore(data)) as QueryResult.RestorePreview).value
    return PendingRestore(data, summary)
}
