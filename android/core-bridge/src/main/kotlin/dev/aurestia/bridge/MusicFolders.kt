package dev.aurestia.bridge

import android.content.ContentResolver
import android.content.Context
import android.net.Uri
import android.provider.DocumentsContract
import android.provider.DocumentsContract.Document
import android.provider.OpenableColumns
import androidx.activity.ComponentActivity
import androidx.activity.result.contract.ActivityResultContracts
import java.io.File
import java.io.IOException
import java.io.InputStream
import java.nio.file.Files
import java.nio.file.StandardCopyOption.ATOMIC_MOVE
import java.util.UUID
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.runInterruptible
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.serialization.json.*

enum class ImportProblem { Limit, Storage, Read, Source }

class MusicImportException(val problem: ImportProblem) : IOException(problem.name)

private const val MAX_ENTRIES = 50_000
private const val MAX_FILES = 10_000
private const val MAX_BYTES = 4L * 1024 * 1024 * 1024
private const val RESERVE = 64L * 1024 * 1024
private val imports = Mutex()
private val extensions = setOf("flac", "mp3", "m4a", "mp4", "m4b", "opus", "ogg", "oga", "wav", "aiff", "aif", "aac")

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
            } catch (failure: Exception) {
                Result.failure(failure)
            }
            complete(result)
        }
    }
    return { picker.launch(musicFolderStart()) }
}

/** Ask DocumentsUI to open a selectable subfolder instead of the protected storage root.
 * Providers without this directory can fall back to their usual starting location. */
fun musicFolderStart(): Uri =
    DocumentsContract.buildDocumentUri("com.android.externalstorage.documents", "primary:Music")

private fun Uri.importId() = UUID.nameUUIDFromBytes(toString().toByteArray()).toString()

private fun safeName(name: String) = name.isNotBlank() && !name.startsWith('.') &&
    '/' !in name && '\\' !in name && '\u0000' !in name && name.toByteArray().size <= 255

/** Consume the temporary SAF grant. No provider URI or shared path goes to the engine. */
suspend fun CoreClient.importMusicFolder(context: Context, tree: Uri): Int = withContext(Dispatchers.IO) {
    if (tree.scheme != ContentResolver.SCHEME_CONTENT) throw MusicImportException(ImportProblem.Read)
    val resolver = context.contentResolver
    val root = File(context.noBackupFilesDir, "music/" + tree.importId())
    val doc = DocumentsContract.getTreeDocumentId(tree)
    val name = doc.substringAfterLast('/').substringAfterLast(':').ifBlank { root.name }
    val columns = arrayOf(Document.COLUMN_DOCUMENT_ID, Document.COLUMN_DISPLAY_NAME, Document.COLUMN_MIME_TYPE, Document.COLUMN_SIZE)
    stageMusic(root, populate = {
        val queue = ArrayDeque<Pair<String, String>>()
        val seen = mutableSetOf(doc)
        queue.add(doc to "")
        var entries = 0
        while (queue.isNotEmpty()) {
            currentCoroutineContext().ensureActive()
            val (folder, dir) = queue.removeFirst()
            val children = DocumentsContract.buildChildDocumentsUriUsingTree(tree, folder)
            val cursor = resolver.query(children, columns, null, null, null) ?: throw MusicImportException(ImportProblem.Read)
            cursor.use {
                while (it.moveToNext()) {
                    currentCoroutineContext().ensureActive()
                    if (++entries > MAX_ENTRIES) throw MusicImportException(ImportProblem.Limit)
                    val child = it.getString(0) ?: continue
                    val title = it.getString(1) ?: continue
                    if (!safeName(title) || !seen.add(child)) continue
                    val mime = it.getString(2)
                    if (mime == Document.MIME_TYPE_DIR) {
                        if (dir.count { ch -> ch == '/' } >= 32) throw MusicImportException(ImportProblem.Limit)
                        queue.add(child to if (dir.isEmpty()) title else "$dir/$title")
                    } else {
                        copy(dir, title, mime, if (it.isNull(3)) null else it.getLong(3)) {
                            resolver.openInputStream(DocumentsContract.buildDocumentUriUsingTree(tree, child))
                        }
                    }
                }
                if (it.extras.getBoolean(DocumentsContract.EXTRA_LOADING) || it.extras.containsKey(DocumentsContract.EXTRA_ERROR)) {
                    throw MusicImportException(ImportProblem.Read)
                }
            }
        }
    }) { acceptMusic(root, name) }
}

/** One source for individual documents, including picks from Downloads and volume roots. */
suspend fun CoreClient.importMusicFiles(context: Context, files: List<Uri>, name: String): Int = withContext(Dispatchers.IO) {
    if (files.size > MAX_FILES) throw MusicImportException(ImportProblem.Limit)
    val resolver = context.contentResolver
    val root = File(context.noBackupFilesDir, "music/selected")
    val columns = arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE)
    stageMusic(root, keepOthers = { sources.value.sources.any { it.config.hasRoot(root) } }, populate = {
        for (uri in files.distinct()) {
            currentCoroutineContext().ensureActive()
            if (uri.scheme != ContentResolver.SCHEME_CONTENT) throw MusicImportException(ImportProblem.Read)
            val cursor = resolver.query(uri, columns, null, null, null) ?: throw MusicImportException(ImportProblem.Read)
            cursor.use {
                if (!it.moveToFirst()) throw MusicImportException(ImportProblem.Read)
                val title = it.getString(0) ?: throw MusicImportException(ImportProblem.Read)
                copy(uri.importId(), title, resolver.getType(uri), if (it.isNull(1)) null else it.getLong(1)) {
                    resolver.openInputStream(uri)
                }
            }
        }
    }) { acceptMusic(root, name) }
}

internal class MusicStage(private val staging: File, private var remaining: Long) {
    var count = 0
        private set

    suspend fun copy(dir: String, name: String, mime: String?, size: Long? = null, open: () -> InputStream?) {
        if (!safeName(name) || name.substringAfterLast('.', "").lowercase() !in extensions ||
            mime?.startsWith("video/", ignoreCase = true) == true) return
        if (dir.isNotEmpty() && !dir.split('/').all(::safeName)) throw MusicImportException(ImportProblem.Read)
        if (count >= MAX_FILES) throw MusicImportException(ImportProblem.Limit)
        val target = File(File(staging, dir), name)
        val expected = size?.takeIf { it > 0 }
        checkSpace(expected ?: 0)
        val parent = target.parentFile ?: throw IOException()
        if (!parent.isDirectory && !parent.mkdirs()) throw IOException()
        if (!target.createNewFile()) throw MusicImportException(ImportProblem.Read)
        val context = currentCoroutineContext()
        runInterruptible {
            val stream = open() ?: throw MusicImportException(ImportProblem.Read)
            stream.use { input ->
                target.outputStream().use { output ->
                    val buffer = ByteArray(64 * 1024)
                    var total = 0L
                    while (true) {
                        context.ensureActive()
                        val length = input.read(buffer)
                        if (length < 0) break
                        if (length == 0) throw MusicImportException(ImportProblem.Read)
                        checkSpace(length.toLong())
                        output.write(buffer, 0, length)
                        remaining -= length
                        total += length
                    }
                    if (total == 0L || expected != null && total != expected) throw MusicImportException(ImportProblem.Read)
                }
            }
        }
        count++
    }

    private fun checkSpace(bytes: Long) {
        if (bytes > remaining) throw MusicImportException(ImportProblem.Limit)
        if (staging.usableSpace < RESERVE + bytes) throw MusicImportException(ImportProblem.Storage)
    }

    // Link the old, unselected documents into the new snapshot without copying their bytes.
    suspend fun retainOthers(root: File) {
        if (!root.exists()) return
        for (dir in root.listFiles() ?: throw IOException()) {
            currentCoroutineContext().ensureActive()
            val next = File(staging, dir.name)
            if (next.exists()) continue
            if (!next.mkdir()) throw IOException()
            for (file in dir.listFiles() ?: throw IOException()) {
                Files.createLink(File(next, file.name).toPath(), file.toPath())
            }
        }
    }
}

// Restore the old folder before Rust opens the saved providers after a crash
// between the two directory renames. Ignore all unrelated private files.
internal fun recoverMusicImports(parent: File) {
    val previous = Regex("""[.](selected|[a-f0-9]{8}-(?:[a-f0-9]{4}-){3}[a-f0-9]{12})[.]previous""")
    for (backup in parent.listFiles().orEmpty()) {
        val name = previous.matchEntire(backup.name)?.groupValues?.get(1) ?: continue
        val root = File(parent, name)
        if (backup.isDirectory && !root.exists()) backup.moveTo(root)
    }
}

private fun File.moveTo(target: File) = Files.move(toPath(), target.toPath(), ATOMIC_MOVE)

// A scan can only see completed files. Recover an interrupted swap before staging the next selection.
internal suspend fun stageMusic(
    root: File,
    keepOthers: () -> Boolean = { false },
    limitBytes: Long = MAX_BYTES,
    populate: suspend MusicStage.() -> Unit,
    accept: suspend () -> Unit,
): Int = imports.withLock {
    val parent = root.parentFile ?: throw IOException()
    val staging = File(parent, ".import")
    val backup = File(parent, "." + root.name + ".previous")
    if (backup.exists()) {
        if (!root.exists()) backup.moveTo(root) else if (!backup.deleteRecursively()) throw IOException()
    }
    if (!staging.deleteRecursively() || !staging.mkdirs()) throw IOException()
    try {
        val batch = MusicStage(staging, limitBytes)
        batch.populate()
        if (batch.count == 0) return@withLock 0
        if (keepOthers()) batch.retainOthers(root)
        currentCoroutineContext().ensureActive()
        // Once dispatch is queued it cannot be cancelled. Finish the bounded acknowledgement
        // even if the screen goes away so a published source keeps its files.
        withContext(NonCancellable) {
            if (root.exists()) root.moveTo(backup)
            try {
                staging.moveTo(root)
                accept()
            } catch (failure: Exception) {
                if (root.exists()) root.moveTo(staging)
                if (backup.exists()) backup.moveTo(root)
                throw failure
            }
            backup.deleteRecursively()
        }
        batch.count
    } finally {
        staging.deleteRecursively()
    }
}

private fun SourceConfig.hasRoot(root: File): Boolean {
    if (kind != SourceKind.Local) return false
    val roots = (options as? JsonObject)?.get("roots") as? JsonArray ?: return false
    return roots.any { ((it as? JsonObject)?.get("path") as? JsonPrimitive)?.content == root.absolutePath }
}

internal fun sourceForImport(root: File, name: String, sources: List<SourceStatus>): SourceIntent {
    val status = sources.firstOrNull { it.config.hasRoot(root) }
    val existing = status?.config
    if (existing != null) {
        if (existing.enabled && status.state is SourceState.Failed) return SourceIntent.Update(existing, null)
        return if (existing.enabled) SourceIntent.Rescan(existing.id, true) else SourceIntent.SetEnabled(existing.id, true)
    }
    val options = buildJsonObject {
        putJsonArray("roots") {
            addJsonObject {
                put("id", root.name)
                put("path", root.absolutePath)
            }
        }
    }
    return SourceIntent.Add(SourceConfig(0, SourceKind.Local, name, true, 0, null, null, options), null)
}

private suspend fun CoreClient.acceptMusic(root: File, name: String) {
    val action = sourceForImport(root, name, sources.value.sources)
    try {
        dispatch(Intent.Source(action))
        withTimeoutOrNull(15_000) {
            sources.first { slice -> slice.sources.any { it.config.enabled && it.config.hasRoot(root) && it.state !is SourceState.Failed } }
        } ?: throw MusicImportException(ImportProblem.Source)
        // Re-enabling an already indexed source does not queue a fresh scan.
        when (action) {
            is SourceIntent.SetEnabled -> dispatch(Intent.Source(SourceIntent.Rescan(action.id, true)))
            is SourceIntent.Update -> dispatch(Intent.Source(SourceIntent.Rescan(action.config.id, true)))
            else -> Unit
        }
    } catch (_: CoreException) {
        throw MusicImportException(ImportProblem.Source)
    }
}
