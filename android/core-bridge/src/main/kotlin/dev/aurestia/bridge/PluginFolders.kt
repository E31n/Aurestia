package dev.aurestia.bridge

import android.content.ContentResolver
import android.content.Context
import android.net.Uri
import android.provider.DocumentsContract
import android.provider.DocumentsContract.Document
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import uniffi.au_ffi.inspectScriptPlugin
import java.io.File
import java.io.IOException
import java.nio.file.Files
import java.nio.file.StandardCopyOption.ATOMIC_MOVE

private const val MANIFEST = "plugin.json"
private const val MANIFEST_LIMIT = 64 * 1024
private const val SCRIPT_LIMIT = 2 * 1024 * 1024
private val imports = Mutex()

class PluginAlreadyInstalled : IOException()

// Hold the exact files that were reviewed. No persisted access to the selected tree is needed.
class PendingPlugin internal constructor(
    val id: String,
    val name: String,
    val version: String,
    val hosts: List<String>,
    private val entry: String,
    private val manifest: ByteArray,
    private val script: ByteArray,
) {
    suspend fun install(context: Context, core: CoreClient) = withContext(Dispatchers.IO) {
        imports.withLock {
            val data = context.noBackupFilesDir
            val plugins = File(data, "plugins")
            val sources = core.sources.value
            check(sources.pluginFolder == plugins.absolutePath)
            val target = File(plugins, "script-$id")
            if (target.exists() || sources.plugins.any { it.id == id }) throw PluginAlreadyInstalled()
            if (!plugins.isDirectory && !plugins.mkdirs()) throw IOException()
            // Stage outside the scanned directory so even a concurrent Reload sees both files or neither.
            val stage = Files.createTempDirectory(data.toPath(), "plugin-import-").toFile()
            try {
                File(stage, MANIFEST).writeBytes(manifest)
                File(stage, entry).writeBytes(script)
                currentCoroutineContext().ensureActive()
                Files.move(stage.toPath(), target.toPath(), ATOMIC_MOVE)
            } finally {
                if (stage.exists()) stage.deleteRecursively()
            }
            core.dispatch(Intent.Source(SourceIntent.Plugin(PluginChange.Reload)))
        }
    }
}

suspend fun previewPluginFolder(resolver: ContentResolver, tree: Uri): PendingPlugin = withContext(Dispatchers.IO) {
    require(tree.scheme == ContentResolver.SCHEME_CONTENT && DocumentsContract.isTreeUri(tree))
    val directory = DocumentsContract.buildChildDocumentsUriUsingTree(tree, DocumentsContract.getTreeDocumentId(tree))
    val columns = arrayOf(Document.COLUMN_DISPLAY_NAME, Document.COLUMN_DOCUMENT_ID, Document.COLUMN_MIME_TYPE)
    val files = mutableMapOf<String, Uri>()
    (resolver.query(directory, columns, null, null, null) ?: throw IOException()).use { rows ->
        while (rows.moveToNext()) {
            currentCoroutineContext().ensureActive()
            if (rows.getString(2) == Document.MIME_TYPE_DIR) continue
            val name = rows.getString(0) ?: continue
            if (name.length > 64) continue
            require(files.size < 512 && name !in files)
            files[name] = DocumentsContract.buildDocumentUriUsingTree(tree, rows.getString(1))
        }
    }
    suspend fun read(name: String, limit: Int): ByteArray {
        val uri = files[name] ?: throw IOException()
        val buffer = ByteArray(limit + 1)
        var size = 0
        (resolver.openInputStream(uri) ?: throw IOException()).use { stream ->
            while (true) {
                currentCoroutineContext().ensureActive()
                val n = stream.read(buffer, size, buffer.size - size)
                if (n < 0) break
                if (n == 0 || size + n > limit) throw IOException()
                size += n
            }
        }
        if (size == 0) throw IOException()
        return buffer.copyOf(size)
    }
    val manifest = read(MANIFEST, MANIFEST_LIMIT)
    val info = inspectScriptPlugin(manifest.decodeToString(throwOnInvalidSequence = true))
    val script = read(info.entry, SCRIPT_LIMIT)
    require(script.decodeToString(throwOnInvalidSequence = true).isNotBlank())
    PendingPlugin(info.id, info.name, info.version, info.hosts, info.entry, manifest, script)
}
