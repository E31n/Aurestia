package dev.aurestia.feature.settings

import android.content.ActivityNotFoundException
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import dev.aurestia.bridge.CoreClient
import dev.aurestia.bridge.PendingPlugin
import dev.aurestia.bridge.PluginAlreadyInstalled
import dev.aurestia.bridge.previewPluginFolder
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch

internal class PluginImport(val busy: Boolean, val message: Int?, val pick: () -> Unit)

// Keep the picker and confirmation alive even when the first settings row scrolls off screen.
@Composable
internal fun rememberPluginImport(core: CoreClient): PluginImport {
    val app = LocalContext.current.applicationContext
    val scope = rememberCoroutineScope()
    var pending by remember(core) { mutableStateOf<PendingPlugin?>(null) }
    var busy by remember(core) { mutableStateOf(false) }
    var message by remember(core) { mutableStateOf<Int?>(null) }

    fun runImport(failure: Int, work: suspend () -> Unit) {
        if (busy) return
        busy = true
        message = null
        scope.launch {
            try {
                work()
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (_: PluginAlreadyInstalled) {
                message = R.string.plugin_duplicate
            } catch (_: Exception) {
                message = failure
            } finally {
                busy = false
            }
        }
    }

    val picker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocumentTree()) { uri ->
        if (uri != null) runImport(R.string.plugin_invalid) {
            val candidate = previewPluginFolder(app.contentResolver, uri)
            if (core.sources.value.plugins.any { it.id == candidate.id }) throw PluginAlreadyInstalled()
            pending = candidate
        }
    }
    pending?.let { candidate ->
        AlertDialog(
            onDismissRequest = { pending = null },
            title = { Text(stringResource(R.string.plugin_review)) },
            text = {
                Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text(candidate.name, style = MaterialTheme.typography.titleMedium)
                    Text(listOf(candidate.id, candidate.version).filter(String::isNotBlank).joinToString(" · "))
                    Text(stringResource(R.string.plugin_network), style = MaterialTheme.typography.titleSmall)
                    Text(candidate.hosts.joinToString("\n").ifEmpty { stringResource(R.string.plugin_offline) })
                    Text(stringResource(R.string.plugin_review_help))
                }
            },
            confirmButton = {
                Action(R.string.plugin_install) {
                    pending = null
                    runImport(R.string.plugin_install_failed) {
                        candidate.install(app, core)
                        message = R.string.plugin_installed
                    }
                }
            },
            dismissButton = { Action(R.string.pref_cancel) { pending = null } },
        )
    }
    return PluginImport(busy, message) {
        message = null
        try {
            picker.launch(null)
        } catch (_: ActivityNotFoundException) {
            message = R.string.plugin_no_picker
        } catch (_: SecurityException) {
            message = R.string.plugin_no_picker
        }
    }
}

@Composable
internal fun PluginImportControls(importer: PluginImport) {
    Column(verticalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.padding(vertical = 12.dp)) {
        Text(stringResource(R.string.plugin_folder_help))
        Button(importer.pick, Modifier.fillMaxWidth().heightIn(min = 48.dp), enabled = !importer.busy) {
            Text(stringResource(R.string.plugin_pick))
        }
        if (importer.busy) LinearProgressIndicator(Modifier.fillMaxWidth())
        importer.message?.let { message ->
            Text(stringResource(message), color = if (message == R.string.plugin_installed)
                MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.error)
        }
    }
}
