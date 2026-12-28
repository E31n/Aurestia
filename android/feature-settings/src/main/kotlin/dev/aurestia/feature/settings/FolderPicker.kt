package dev.aurestia.feature.settings

import android.content.ActivityNotFoundException
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import dev.aurestia.bridge.CoreClient
import dev.aurestia.bridge.ImportProblem
import dev.aurestia.bridge.MusicImportException
import dev.aurestia.bridge.importMusicFiles
import dev.aurestia.bridge.importMusicFolder
import dev.aurestia.bridge.musicFolderStart
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch

internal fun importError(failure: Exception): Int = when (failure) {
    is ActivityNotFoundException -> R.string.pref_picker_missing
    is SecurityException -> R.string.pref_copy_permission
    is MusicImportException -> when (failure.problem) {
        ImportProblem.Limit -> R.string.pref_copy_limit
        ImportProblem.Storage -> R.string.pref_copy_storage
        ImportProblem.Read -> R.string.pref_copy_fail
        ImportProblem.Source -> R.string.pref_copy_source
    }
    else -> R.string.pref_copy_fail
}

@Composable
internal fun FolderPicker(core: CoreClient, done: () -> Unit) {
    val app = LocalContext.current.applicationContext
    val scope = rememberCoroutineScope()
    val filesName = stringResource(R.string.pref_selected_files)
    var copying by remember { mutableStateOf<Job?>(null) }
    var error by remember { mutableStateOf<Int?>(null) }

    fun start(load: suspend () -> Int) {
        if (copying != null) return
        error = null
        copying = scope.launch {
            try {
                if (load() > 0) done() else error = R.string.pref_copy_empty
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (failure: Exception) {
                error = importError(failure)
            } finally {
                copying = null
            }
        }
    }

    fun pick(launch: () -> Unit) {
        error = null
        try {
            launch()
        } catch (failure: ActivityNotFoundException) {
            error = importError(failure)
        } catch (failure: SecurityException) {
            error = importError(failure)
        }
    }

    val tree = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocumentTree()) { uri ->
        if (uri != null) start { core.importMusicFolder(app, uri) }
    }
    val files = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { uris ->
        if (uris.isNotEmpty()) start { core.importMusicFiles(app, uris, filesName) }
    }

    Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
        if (copying != null) {
            LinearProgressIndicator(Modifier.fillMaxWidth())
            Text(stringResource(R.string.pref_copy_progress))
            Action(R.string.pref_cancel) { copying?.cancel() }
            return@Column
        }
        Text(stringResource(R.string.pref_copy_help))
        error?.let { Text(stringResource(it), color = MaterialTheme.colorScheme.error) }
        val button = Modifier.fillMaxWidth().heightIn(min = 48.dp)
        Button({ pick { tree.launch(musicFolderStart()) } }, button) {
            Text(stringResource(R.string.pref_copy))
        }
        Text(stringResource(R.string.pref_files_help))
        FilledTonalButton({ pick { files.launch(arrayOf("audio/*", "application/ogg", "application/octet-stream")) } }, button) {
            Text(stringResource(R.string.pref_files))
        }
    }
}
