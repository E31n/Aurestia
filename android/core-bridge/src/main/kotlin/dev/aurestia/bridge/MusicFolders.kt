package dev.aurestia.bridge

import android.content.ContentResolver
import android.content.Context
import android.content.Intent.FLAG_GRANT_READ_URI_PERMISSION
import android.net.Uri
import android.provider.DocumentsContract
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

private const val MAX_FILES = 10_000
private const val MAX_BYTES = 4L * 1024 * 1024 * 1024
private const val RESERVE = 64L * 1024 * 1024
private val imports = Mutex()
internal val extensions = setOf("flac", "mp3", "m4a", "mp4", "m4b", "opus", "ogg", "oga", "wav", "aiff", "aif", "aac")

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

private const val MUSIC_ROOT = "android-audio"

private fun SourceConfig.musicPaths(): List<String> {
    if (kind != SourceKind.Local) return emptyList()
    val roots = (options as? JsonObject)?.get("roots") as? JsonArray ?: return emptyList()
    return roots.mapNotNull {
        val root = it as? JsonObject ?: return@mapNotNull null
        if ((root["id"] as? JsonPrimitive)?.content != MUSIC_ROOT) return@mapNotNull null
        (root["path"] as? JsonPrimitive)?.content
    }
}

val SourceConfig.isAndroidMusic get() = musicPaths().isNotEmpty()

fun SourceConfig.musicTrees(): List<Uri> = musicPaths().filterNot { it == deviceAudio }.map(Uri::parse)

private fun Context.releaseTrees(trees: Collection<Uri>) {
    for (tree in trees) runCatching {
        contentResolver.releasePersistableUriPermission(tree, FLAG_GRANT_READ_URI_PERMISSION)
    }
}

// The core publishes the new selection only after the source write succeeds.
// Keep grants for disabled sources and ignore grants taken by other features.
internal suspend fun CoreClient.watchMusicGrants(context: Context) {
    var previous = sources.value.sources.flatMap { it.config.musicTrees() }.toSet()
    sources.collect { slice ->
        val current = slice.sources.flatMap { it.config.musicTrees() }.toSet()
        val dropped = previous - current
        previous = current
        if (dropped.isNotEmpty()) imports.withLock {
            context.releaseTrees(dropped - sources.value.sources.flatMap { it.config.musicTrees() }.toSet())
        }
    }
}

suspend fun CoreClient.indexDeviceAudio(context: Context, name: String): Int = withContext(Dispatchers.IO) {
    context.requireDeviceAudio()
    imports.withLock { saveMusicSelection(listOf(deviceAudio), name) }
}

/** Keep a single, editable selection. An empty tree list can never widen access to device audio. */
suspend fun CoreClient.indexMusicTrees(context: Context, trees: List<Uri>, name: String): Int = withContext(Dispatchers.IO) {
    val roots = trees.distinct()
    if (roots.isEmpty() || roots.any { it.scheme != ContentResolver.SCHEME_CONTENT || !DocumentsContract.isTreeUri(it) }) {
        throw MusicImportException(ImportProblem.Read)
    }
    imports.withLock {
        val granted = context.contentResolver.persistedUriPermissions.filter { it.isReadPermission }.map { it.uri }.toSet()
        val added = roots - granted
        var submitted = false
        try {
            for (root in added) {
                context.contentResolver.takePersistableUriPermission(root, FLAG_GRANT_READ_URI_PERMISSION)
            }
            context.requireTrees(roots)
            currentCoroutineContext().ensureActive()
            saveMusicSelection(roots.map(Uri::toString), name) { submitted = true }
        } catch (failure: Exception) {
            // The acknowledgement may time out while the source is still queued.
            // Once submitted, the source watcher owns release of these grants.
            if (!submitted) {
                val saved = sources.value.sources.flatMap { it.config.musicTrees() }.toSet()
                context.releaseTrees(added - saved)
            }
            throw failure
        }
    }
}

/** Activity shortcut for one folder. The result counts selected roots, before the asynchronous scan. */
suspend fun CoreClient.importMusicFolder(context: Context, tree: Uri): Int =
    indexMusicTrees(context, listOf(tree), DocumentsContract.getTreeDocumentId(tree).substringAfterLast('/').ifBlank { "Music" })

private suspend fun CoreClient.saveMusicSelection(
    paths: List<String>,
    name: String,
    onSubmitted: () -> Unit = {},
): Int = withContext(NonCancellable) {
    val options = buildJsonObject {
        putJsonArray("roots") {
            for (path in paths) addJsonObject {
                put("id", MUSIC_ROOT)
                put("path", path)
            }
        }
    }
    val old = sources.value.sources.firstOrNull { it.config.isAndroidMusic }?.config
    val config = old?.copy(name = name, options = options)
        ?: SourceConfig(0, SourceKind.Local, name, true, 0, null, null, options)
    try {
        if (old == null) {
            dispatch(Intent.Source(SourceIntent.Add(config, null)))
        } else if (old != config) {
            dispatch(Intent.Source(SourceIntent.Update(config, null)))
        }
        onSubmitted()
        // Update preserves the old enabled flag. Wait for the new options before
        // enabling so a rejected edit cannot restart the previous selection.
        withTimeoutOrNull(15_000) {
            sources.first { slice ->
                slice.sources.any { it.config.musicPaths() == paths && (old == null || it.config.id == old.id) }
            }
            if (old != null && !old.enabled) {
                dispatch(Intent.Source(SourceIntent.SetEnabled(old.id, true)))
                sources.first { slice -> slice.sources.any { it.config.id == old.id && it.config.enabled } }
            }
            if (old != null && (!old.enabled || old == config)) {
                dispatch(Intent.Source(SourceIntent.Rescan(old.id, true)))
            }
        } ?: throw MusicImportException(ImportProblem.Source)
    } catch (_: CoreException) {
        throw MusicImportException(ImportProblem.Source)
    }
    paths.size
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
