package dev.aurestia.feature.settings

import android.content.ActivityNotFoundException
import android.content.pm.PackageManager
import android.net.Uri
import android.provider.DocumentsContract
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import dev.aurestia.bridge.CoreClient
import dev.aurestia.bridge.ImportProblem
import dev.aurestia.bridge.MusicImportException
import dev.aurestia.bridge.audioPermission
import dev.aurestia.bridge.importMusicFiles
import dev.aurestia.bridge.indexDeviceAudio
import dev.aurestia.bridge.indexMusicTrees
import dev.aurestia.bridge.isAndroidMusic
import dev.aurestia.bridge.musicFolderStart
import dev.aurestia.bridge.musicTrees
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
    val deviceName = stringResource(R.string.pref_device_audio)
    val foldersName = stringResource(R.string.pref_music_folders)
    val sources by core.sources.collectAsState()
    val existing = sources.sources.firstOrNull { it.config.isAndroidMusic }?.config
    var multiple by rememberSaveable { mutableStateOf(false) }
    var folders by rememberSaveable { mutableStateOf(arrayListOf<Uri>()) }
    var saving by remember { mutableStateOf<Job?>(null) }
    var copying by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<Int?>(null) }

    fun start(copyFiles: Boolean = false, load: suspend () -> Int) {
        if (saving != null) return
        copying = copyFiles
        error = null
        saving = scope.launch {
            try {
                if (load() > 0) done() else error = R.string.pref_copy_empty
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (failure: Exception) {
                error = importError(failure)
            } finally {
                saving = null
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

    fun useDevice() = start { core.indexDeviceAudio(app, deviceName) }
    val permission = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { allowed ->
        if (allowed) useDevice() else error = R.string.pref_audio_denied
    }
    val tree = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocumentTree()) { uri ->
        if (uri != null) {
            if (multiple) {
                if (uri !in folders) folders = ArrayList(folders + uri)
            } else {
                start { core.indexMusicTrees(app, listOf(uri), foldersName) }
            }
        }
    }
    val files = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { uris ->
        if (uris.isNotEmpty()) start(copyFiles = true) { core.importMusicFiles(app, uris, filesName) }
    }

    Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
        if (saving != null) {
            LinearProgressIndicator(Modifier.fillMaxWidth())
            Text(stringResource(if (copying) R.string.pref_copy_progress else R.string.pref_saving))
            if (copying) Action(R.string.pref_cancel) { saving?.cancel() }
            return@Column
        }
        Text(stringResource(R.string.pref_music_help))
        if (existing != null) Text(stringResource(R.string.pref_music_replace, existing.name))
        error?.let { Text(stringResource(it), color = MaterialTheme.colorScheme.error) }
        val button = Modifier.fillMaxWidth().heightIn(min = 48.dp)
        if (multiple) {
            Text(stringResource(R.string.pref_many_help))
            for (folder in folders) {
                Row(Modifier.fillMaxWidth()) {
                    Text(DocumentsContract.getTreeDocumentId(folder), Modifier.weight(1f))
                    Action(R.string.pref_remove) { folders = ArrayList(folders - folder) }
                }
            }
            FilledTonalButton({ pick { tree.launch(musicFolderStart()) } }, button) {
                Text(stringResource(R.string.pref_add_folder))
            }
            Button({ start { core.indexMusicTrees(app, folders, foldersName) } }, button, enabled = folders.isNotEmpty()) {
                Text(stringResource(R.string.pref_save))
            }
            Action(R.string.pref_cancel) { multiple = false; error = null }
            return@Column
        }
        Button({
            if (app.checkSelfPermission(audioPermission) == PackageManager.PERMISSION_GRANTED) useDevice()
            else pick { permission.launch(audioPermission) }
        }, button) { Text(deviceName) }
        FilledTonalButton({ pick { tree.launch(musicFolderStart()) } }, button) {
            Text(stringResource(R.string.pref_one_folder))
        }
        FilledTonalButton({
            multiple = true
            error = null
            folders = ArrayList(existing?.musicTrees().orEmpty())
            if (folders.isEmpty()) pick { tree.launch(musicFolderStart()) }
        }, button) { Text(stringResource(R.string.pref_many_folders)) }
        Text(stringResource(R.string.pref_files_help))
        FilledTonalButton({ pick { files.launch(arrayOf("audio/*", "application/ogg", "application/octet-stream")) } }, button) {
            Text(stringResource(R.string.pref_files))
        }
    }
}
