package dev.aurestia.feature.settings

import android.content.ActivityNotFoundException
import android.content.ContentResolver
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import dev.aurestia.bridge.CoreClient
import dev.aurestia.bridge.RestorePreview
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

private const val JSON_TYPE = "application/json"

internal class BackupActions(
    val busy: Boolean,
    val message: Int?,
    val export: () -> Unit,
    val restore: () -> Unit,
)

@Composable
internal fun rememberBackupActions(core: CoreClient): BackupActions {
    val resolver = LocalContext.current.applicationContext.contentResolver
    val scope = rememberCoroutineScope()
    var picking by rememberSaveable { mutableStateOf(false) }
    var working by remember { mutableStateOf(false) }
    var message by remember { mutableStateOf<Int?>(null) }
    var pending by remember(core) { mutableStateOf<PendingRestore?>(null) }

    fun <T> perform(failure: Int, task: suspend () -> T, done: (T) -> Unit) {
        if (working) return
        working = true
        message = null
        scope.launch {
            try {
                done(withContext(Dispatchers.IO) { task() })
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (_: BackupTooLarge) {
                message = R.string.pref_backup_limit
            } catch (_: SecurityException) {
                message = R.string.pref_backup_permission
            } catch (_: Exception) {
                message = failure
            } finally {
                working = false
            }
        }
    }

    fun pick(launch: () -> Unit) {
        if (picking || working || pending != null) return
        message = null
        picking = true
        try {
            launch()
        } catch (_: ActivityNotFoundException) {
            picking = false
            message = R.string.pref_picker_missing
        } catch (_: SecurityException) {
            picking = false
            message = R.string.pref_backup_permission
        }
    }

    val create = rememberLauncherForActivityResult(remember { ActivityResultContracts.CreateDocument(JSON_TYPE) }) { uri ->
        picking = false
        if (uri != null) {
            perform(R.string.pref_backup_write_failed, {
                require(uri.scheme == ContentResolver.SCHEME_CONTENT)
                core.writeBackup { resolver.openOutputStream(uri, "wt") }
            }) { message = R.string.pref_backup_saved }
        }
    }
    val open = rememberLauncherForActivityResult(remember { ActivityResultContracts.OpenDocument() }) { uri ->
        picking = false
        if (uri != null) {
            perform(R.string.pref_backup_read_failed, {
                require(uri.scheme == ContentResolver.SCHEME_CONTENT)
                core.previewBackup { resolver.openInputStream(uri) }
            }) { pending = it }
        }
    }

    pending?.let { restore ->
        RestoreConfirmation(
            restore.summary,
            onDismiss = { pending = null },
            onConfirm = {
                if (pending === restore) {
                    pending = null
                    // Encoding the restore intent can also involve the entire document.
                    perform(R.string.pref_restore_failed, { restore.confirm(core) }) { }
                }
            },
        )
    }
    return BackupActions(
        busy = picking || working || pending != null,
        message = message,
        export = { pick { create.launch("Aurestia-backup.json") } },
        restore = { pick { open.launch(arrayOf(JSON_TYPE, "text/json", "text/plain", "application/octet-stream")) } },
    )
}

@Composable
internal fun BackupControls(actions: BackupActions) {
    Column(Modifier.fillMaxWidth().padding(vertical = 8.dp)) {
        Text(stringResource(R.string.pref_backup_title), style = MaterialTheme.typography.titleLarge)
        Text(
            stringResource(R.string.pref_backup_help),
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        Action(R.string.pref_backup_export, !actions.busy, actions.export)
        Action(R.string.pref_backup_import, !actions.busy, actions.restore)
        if (actions.busy) LinearProgressIndicator(Modifier.fillMaxWidth())
        actions.message?.let { id ->
            val colors = MaterialTheme.colorScheme
            Text(stringResource(id), color = if (id == R.string.pref_backup_saved) colors.onSurface else colors.error)
        }
    }
}

@Composable
internal fun RestoreConfirmation(summary: RestorePreview, onDismiss: () -> Unit, onConfirm: () -> Unit) {
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(stringResource(R.string.pref_restore_title)) },
        text = {
            LazyColumn(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                item {
                    Text(stringResource(R.string.pref_restore_settings, summary.settings))
                    Text(stringResource(R.string.pref_restore_sources, summary.sources.size))
                    Text(stringResource(R.string.pref_restore_skipped, summary.skipped))
                }
                item { Text(stringResource(R.string.pref_restore_help)) }
                if (summary.sources.isNotEmpty()) {
                    item { Text(stringResource(R.string.pref_restore_disabled)) }
                    items(summary.sources) { name -> Text(name) }
                }
            }
        },
        dismissButton = { Action(R.string.pref_cancel, onClick = onDismiss) },
        confirmButton = { Action(R.string.pref_restore_confirm, onClick = onConfirm) },
    )
}
