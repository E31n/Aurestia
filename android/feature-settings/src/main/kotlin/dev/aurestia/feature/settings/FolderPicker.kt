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
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import java.io.File
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

@Composable
internal fun FolderPicker(add: (String) -> Unit) {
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
        if (readable) add(chosen) else unavailable = true
    }
    Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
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
    }
}
