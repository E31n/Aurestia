package dev.aurestia.aurestia

import android.content.Context
import android.net.Uri
import android.provider.OpenableColumns
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import dev.aurestia.bridge.*
import kotlinx.coroutines.*
import kotlinx.coroutines.flow.first
import kotlinx.serialization.json.*
import java.io.File
import java.io.IOException
import java.util.UUID

@Composable
internal fun ExternalAudio(core: CoreClient, uri: Uri, done: () -> Unit) {
    val context = LocalContext.current
    var importing by remember(uri) { mutableStateOf(false) }
    var failed by remember(uri) { mutableStateOf(false) }
    LaunchedEffect(importing, uri) {
        if (importing) {
            try {
                importAudio(context, core, uri)
                done()
            } catch (_: TimeoutCancellationException) { failed = true }
            catch (e: CancellationException) { throw e }
            catch (_: Exception) { failed = true }
            finally { importing = false }
        }
    }
    AlertDialog(onDismissRequest = done,
        title = { Text(stringResource(if (failed) R.string.shell_failed else R.string.shell_import_title)) },
        text = { if (importing) LinearProgressIndicator() else Text(stringResource(R.string.shell_import_help)) },
        confirmButton = { TextButton({ importing = true }, enabled = !importing) { Text(stringResource(R.string.shell_save)) } },
        dismissButton = { TextButton(done) { Text(stringResource(R.string.shell_browse_cancel)) } })
}

// A content grant is temporary. Keep an app-private copy only after the user opts in.
private suspend fun importAudio(context: Context, core: CoreClient, uri: Uri) = withContext(Dispatchers.IO) {
    require(uri.scheme == "content")
    val resolver = context.contentResolver
    val name = resolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use {
        if (it.moveToFirst()) it.getString(0) else null
    } ?: throw IOException()
    val extension = name.substringAfterLast('.', "").lowercase()
    require(extension in setOf("flac", "mp3", "m4a", "m4b", "opus", "ogg", "oga", "wav", "aiff", "aif", "aac"))
    val id = UUID.nameUUIDFromBytes(uri.toString().toByteArray()).toString()
    val root = File(context.noBackupFilesDir, "music/$id")
    root.mkdirs()
    val file = File(root, "$id.$extension")
    val temp = File.createTempFile("copy-", ".part", root)
    try {
        val input = resolver.openInputStream(uri) ?: throw IOException()
        input.use { source -> temp.outputStream().use { output -> source.copyTo(output) } }
        ensureActive()
        if (!temp.renameTo(file)) throw IOException()
    } finally { temp.delete() }
    val options = buildJsonObject { putJsonArray("roots") {
        addJsonObject { put("id", id); put("path", root.absolutePath) }
    } }
    fun SourcesSlice.source() = sources.find { it.config.kind == SourceKind.Local && it.config.options == options }
    val source = core.sources.value.source()
    if (source == null) {
        val config = SourceConfig(0, SourceKind.Local, name, true, 0, null, null, options)
        core.dispatch(Intent.Source(SourceIntent.Add(config, null)))
    } else core.dispatch(Intent.Source(SourceIntent.Rescan(source.config.id, true)))
    val ready = withTimeout(30000) { core.sources.first { (it.source()?.tracks ?: 0) > 0 } }
    val sourceId = requireNotNull(ready.source()).config.id
    val songs = PlayTarget.List(TrackFilter.Source(sourceId), TrackSort(TrackSortKey.Title, false))
    core.dispatch(Intent.Queue(QueueIntent.Play(songs, Start.First, null)))
}
