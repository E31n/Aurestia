package dev.aurestia.feature.settings

import android.Manifest
import android.os.Build
import android.os.Environment
import android.provider.DocumentsContract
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
import dev.aurestia.bridge.importMusicFolder
import java.io.File
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

@Composable
internal fun FolderPicker(core: CoreClient, done: () -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var copying by remember { mutableStateOf(false) }
    var failed by remember { mutableStateOf(false) }
    val copy = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocumentTree()) { uri ->
        if (uri != null) scope.launch {
            copying = true
            failed = false
            try {
                if (core.importMusicFolder(context, uri) > 0) done() else failed = true
            } catch (cancelled: CancellationException) { throw cancelled }
            catch (_: Exception) { failed = true }
            finally { copying = false }
        }
    }
    var denied by remember { mutableStateOf(false) }
    var unavailable by remember { mutableStateOf(false) }
    var path by remember { mutableStateOf<String?>(null) }
    val tree = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocumentTree()) { uri ->
        if (uri == null) return@rememberLauncherForActivityResult
        val selected = if (uri.authority == "com.android.externalstorage.documents") {
            localPath(DocumentsContract.getTreeDocumentId(uri), Environment.getExternalStorageDirectory().path)
        } else null
        unavailable = selected == null
        path = selected
    }
    val permission = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { allowed ->
        denied = !allowed
        if (allowed) tree.launch(null)
    }
    LaunchedEffect(path) {
        val chosen = path ?: return@LaunchedEffect
        val readable = withContext(Dispatchers.IO) { File(chosen).let { it.isDirectory && it.canRead() } }
        path = null
        if (readable) {
            core.saveSource(folder(chosen))
            done()
        } else unavailable = true
    }
    Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
        if (copying) {
            LinearProgressIndicator(Modifier.fillMaxWidth())
            Text(stringResource(R.string.pref_copy_help))
            return@Column
        }
        Text(stringResource(R.string.pref_audio_reason))
        if (denied) Text(stringResource(R.string.pref_denied))
        if (unavailable) Text(stringResource(R.string.pref_folder_error), color = MaterialTheme.colorScheme.error)
        Button({
            permission.launch(if (Build.VERSION.SDK_INT >= 33) Manifest.permission.READ_MEDIA_AUDIO
                else Manifest.permission.READ_EXTERNAL_STORAGE)
        }, Modifier.fillMaxWidth().heightIn(min = 48.dp)) {
            Text(stringResource(R.string.pref_allow))
        }
        TextButton({ tree.launch(null) }, Modifier.fillMaxWidth().heightIn(min = 48.dp)) {
            Text(stringResource(R.string.pref_pick))
        }
        Text(stringResource(R.string.pref_copy_help))
        if (failed) Text(stringResource(R.string.pref_copy_fail), color = MaterialTheme.colorScheme.error)
        TextButton({ copy.launch(null) }, Modifier.fillMaxWidth().heightIn(min = 48.dp)) {
            Text(stringResource(R.string.pref_copy))
        }
    }
}
