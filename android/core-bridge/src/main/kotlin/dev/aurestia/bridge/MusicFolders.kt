package dev.aurestia.bridge

import android.content.Context
import android.net.Uri
import android.provider.DocumentsContract
import android.provider.DocumentsContract.Document
import androidx.activity.ComponentActivity
import androidx.activity.result.contract.ActivityResultContracts
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch
import java.io.File
import java.io.IOException
import java.nio.file.Files
import java.nio.file.StandardCopyOption
import java.util.UUID
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.*

/** Register during onCreate, then invoke the returned function from the add-folder button. */
fun ComponentActivity.registerMusicFolderPicker(
    core: CoreClient,
    scope: CoroutineScope,
    complete: (Result<Int>) -> Unit,
): () -> Unit {
    val app = applicationContext
    val picker = registerForActivityResult(ActivityResultContracts.OpenDocumentTree()) { tree ->
        if (tree != null) scope.launch {
            val result = try {
                Result.success(core.importMusicFolder(app, tree))
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (failure: IOException) {
                Result.failure(failure)
            } catch (failure: SecurityException) {
                Result.failure(failure)
            }
            complete(result)
        }
    }
    return { picker.launch(null) }
}

/** Pass the result of ActivityResultContracts.OpenDocumentTree while its grant is live. */
suspend fun CoreClient.importMusicFolder(context: Context, tree: Uri): Int = withContext(Dispatchers.IO) {
    val resolver = context.contentResolver
    val id = UUID.nameUUIDFromBytes(tree.toString().toByteArray()).toString()
    val root = File(context.noBackupFilesDir, "music/$id")
    val doc = DocumentsContract.getTreeDocumentId(tree)
    val queue = ArrayDeque<Pair<String, File>>()
    val seen = mutableSetOf<String>()
    val columns = arrayOf(Document.COLUMN_DOCUMENT_ID, Document.COLUMN_DISPLAY_NAME, Document.COLUMN_MIME_TYPE)
    val extensions = setOf("flac", "mp3", "m4a", "mp4", "m4b", "opus", "ogg", "oga", "wav", "aiff", "aif", "aac")
    queue.add(doc to root)
    var count = 0
    while (queue.isNotEmpty()) {
        val (folder, dir) = queue.removeFirst()
        if (!seen.add(folder)) continue
        val children = DocumentsContract.buildChildDocumentsUriUsingTree(tree, folder)
        val cursor = resolver.query(children, columns, null, null, null) ?: throw IOException()
        cursor.use {
            while (it.moveToNext()) {
                currentCoroutineContext().ensureActive()
                val child = it.getString(0) ?: continue
                val name = it.getString(1) ?: continue
                if (name.isBlank() || name == "." || name == ".." || '/' in name || '\\' in name) continue
                val file = File(dir, name)
                val mime = it.getString(2).orEmpty()
                if (mime == Document.MIME_TYPE_DIR) {
                    queue.add(child to file)
                    continue
                }
                if (file.extension.lowercase() !in extensions || mime.startsWith("video/")) continue
                dir.mkdirs()
                val temporary = File.createTempFile("import-", ".part", dir)
                try {
                    val uri = DocumentsContract.buildDocumentUriUsingTree(tree, child)
                    val stream = resolver.openInputStream(uri) ?: throw IOException()
                    stream.use { input -> temporary.outputStream().use { output -> input.copyTo(output) } }
                    Files.move(temporary.toPath(), file.toPath(), StandardCopyOption.ATOMIC_MOVE, StandardCopyOption.REPLACE_EXISTING)
                    count++
                } finally {
                    temporary.delete()
                }
            }
        }
    }
    if (count > 0) {
        val options = buildJsonObject {
            putJsonArray("roots") {
                addJsonObject { put("id", id); put("path", root.absolutePath) }
            }
        }
        val name = doc.substringAfterLast('/').substringAfterLast(':').ifBlank { id }
        val config = SourceConfig(0, SourceKind.Local, name, true, 0, null, null, options)
        dispatch(Intent.Source(SourceIntent.Add(config, null)))
    }
    count
}
