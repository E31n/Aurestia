package dev.aurestia.bridge

import android.Manifest
import android.content.ContentUris
import android.content.Context
import android.content.pm.PackageManager
import android.database.Cursor
import android.media.MediaMetadataRetriever
import android.net.Uri
import android.os.Build
import android.provider.DocumentsContract
import android.provider.DocumentsContract.Document
import android.provider.MediaStore
import android.provider.MediaStore.Audio.Media
import java.io.IOException
import kotlinx.serialization.encodeToString
import uniffi.au_ffi.MusicSink

val audioPermission: String
    get() = if (Build.VERSION.SDK_INT >= 33) Manifest.permission.READ_MEDIA_AUDIO else Manifest.permission.READ_EXTERNAL_STORAGE

internal val deviceAudio = Media.EXTERNAL_CONTENT_URI.toString()

internal fun Context.requireDeviceAudio() {
    if (checkSelfPermission(audioPermission) != PackageManager.PERMISSION_GRANTED) throw SecurityException()
}

internal fun Context.requireTrees(trees: List<Uri>) {
    val grants = contentResolver.persistedUriPermissions.filter { it.isReadPermission }.map { it.uri }.toSet()
    if (!grants.containsAll(trees)) throw SecurityException()
}

// Runs synchronously on Rust's blocking pool. Close every cursor on a failed
// page, cancellation or a permission change, even halfway through a subtree.
internal fun scanAndroidMusic(context: Context, roots: List<String>, sink: MusicSink): String? = try {
    val scan = MusicScan(context, sink)
    if (roots == listOf(deviceAudio)) scan.device() else scan.trees(roots.map(Uri::parse))
    scan.flush()
    null
} catch (_: SecurityException) {
    "permission"
} catch (_: Exception) {
    if (sink.cancelled()) "cancelled" else "read"
}

private class MusicScan(private val context: Context, private val sink: MusicSink) {
    private val tracks = mutableListOf<RemoteTrack>()
    private val unchanged = mutableListOf<String>()

    fun flush() {
        if (tracks.isEmpty() && unchanged.isEmpty()) return
        if (!sink.batch(contractJson.encodeToString(tracks), unchanged)) throw IOException()
        tracks.clear()
        unchanged.clear()
    }

    private fun checkActive() {
        if (sink.cancelled()) throw IOException()
    }

    private fun add(file: AudioFile, tags: () -> Tags?) {
        if (sink.unchanged(file.uri.toString(), file.size ?: 0, file.modified ?: 0)) {
            unchanged.add(file.uri.toString())
        } else {
            // A transient tag read failure must not earn an unchanged stamp.
            val metadata = tags()
            tracks.add(if (metadata == null) file.copy(modified = null).track(Tags()) else file.track(metadata))
        }
        if (tracks.size + unchanged.size >= 100) flush()
    }

    fun device() {
        context.requireDeviceAudio()
        // Shared storage includes the phone's primary volume. The internal
        // MediaStore collection contains system sounds such as stock ringtones.
        val volumes = if (Build.VERSION.SDK_INT >= 29) MediaStore.getExternalVolumeNames(context) else null
        val collections = if (volumes != null) {
            volumes.sorted().map { Media.getContentUri(it) }
        } else {
            listOf(Media.EXTERNAL_CONTENT_URI)
        }
        val columns = mutableListOf(
            Media._ID, Media.DISPLAY_NAME, Media.MIME_TYPE, Media.SIZE, Media.DATE_MODIFIED,
            Media.TITLE, Media.ARTIST, Media.ALBUM, Media.DURATION, Media.YEAR, Media.TRACK,
        )
        if (Build.VERSION.SDK_INT >= 30) {
            columns.add(Media.ALBUM_ARTIST)
            columns.add(Media.GENRE)
        }
        // Avoid querying the merged external collection alongside its
        // constituent volumes. Keep the volume name in durable queue IDs.
        if (collections.isEmpty()) throw IOException()
        for (collection in collections) {
            checkActive()
            val rows = context.contentResolver.query(collection, columns.toTypedArray(), null, null, null)
                ?: throw IOException()
            rows.use {
                while (it.moveToNext()) {
                    checkActive()
                    val uri = ContentUris.withAppendedId(collection, it.getLong(0))
                    val file = AudioFile(uri, it.getString(1), it.getString(2), it.positive(3), it.positive(4)?.times(1000))
                    add(file) {
                        val number = it.getInt(10)
                        Tags(
                            title = it.getString(5), artist = it.getString(6), album = it.getString(7),
                            duration = it.getLong(8), year = it.getInt(9),
                            disc = number / 1000, track = number % 1000,
                            albumArtist = if (it.columnCount > 11) it.getString(11) else null,
                            genre = if (it.columnCount > 12) it.getString(12) else null,
                        )
                    }
                }
            }
        }
        // A partial enumeration must not mark omitted songs as deleted.
        if (Build.VERSION.SDK_INT >= 29 && volumes != MediaStore.getExternalVolumeNames(context)) throw IOException()
        context.requireDeviceAudio()
    }

    fun trees(roots: List<Uri>) {
        context.requireTrees(roots)
        val columns = arrayOf(
            Document.COLUMN_DOCUMENT_ID, Document.COLUMN_DISPLAY_NAME, Document.COLUMN_MIME_TYPE,
            Document.COLUMN_SIZE, Document.COLUMN_LAST_MODIFIED,
        )
        // A document ID belongs to an authority, regardless of which tree
        // grant led to it. Seed every root before walking any descendants.
        val seen = mutableSetOf<Pair<String?, String>>()
        val folders = ArrayDeque<Pair<Uri, String>>()
        fun enqueue(tree: Uri, id: String) {
            if (seen.add(tree.authority to id)) folders.add(tree to id)
        }
        for (root in roots) enqueue(root, DocumentsContract.getTreeDocumentId(root))
        while (folders.isNotEmpty()) {
            checkActive()
            val (tree, parent) = folders.removeFirst()
            val children = DocumentsContract.buildChildDocumentsUriUsingTree(tree, parent)
            val rows = context.contentResolver.query(children, columns, null, null, null) ?: throw IOException()
            rows.use {
                while (it.moveToNext()) {
                    checkActive()
                    val id = it.getString(0) ?: throw IOException()
                    val name = it.getString(1)
                    val mime = it.getString(2)
                    if (mime == Document.MIME_TYPE_DIR) {
                        enqueue(tree, id)
                    } else if (audioDocument(name, mime) && seen.add(tree.authority to id)) {
                        val uri = DocumentsContract.buildDocumentUriUsingTree(tree, id)
                        val file = AudioFile(uri, name, mime, it.positive(3), it.positive(4))
                        add(file) { readTags(context, uri) }
                    }
                }
                if (it.extras.getBoolean(DocumentsContract.EXTRA_LOADING) || it.extras.containsKey(DocumentsContract.EXTRA_ERROR)) {
                    throw IOException()
                }
            }
        }
        context.requireTrees(roots)
    }
}

private fun Cursor.positive(index: Int): Long? = getLong(index).takeIf { it > 0 }

private fun audioDocument(name: String?, mime: String?): Boolean {
    if (mime?.startsWith("audio/", ignoreCase = true) == true || mime == "application/ogg") return true
    if (mime?.startsWith("video/", ignoreCase = true) == true || name == null) return false
    return name.substringAfterLast('.', "").lowercase() in extensions
}

private fun codec(name: String?, mime: String?) = when (name?.substringAfterLast('.', "")?.lowercase()) {
    "flac" -> Codec.Flac
    "mp3" -> Codec.Mp3
    "wav" -> Codec.Wav
    "aif", "aiff" -> Codec.Aiff
    "opus" -> Codec.Opus
    "aac", "m4a", "m4b" -> Codec.Aac
    else -> when (mime) {
        "audio/mpeg" -> Codec.Mp3
        "audio/flac" -> Codec.Flac
        "audio/opus" -> Codec.Opus
        "audio/vorbis" -> Codec.Vorbis
        else -> Codec.Other
    }
}

private fun String?.tag(): String? = this?.trim()?.takeIf { it.isNotEmpty() && it != MediaStore.UNKNOWN_STRING }
private fun Int?.number(): Int? = this?.takeIf { it in 1..65535 }

private data class Tags(
    val title: String? = null,
    val artist: String? = null,
    val album: String? = null,
    val albumArtist: String? = null,
    val genre: String? = null,
    val duration: Long? = null,
    val year: Int? = null,
    val disc: Int? = null,
    val track: Int? = null,
)

private data class AudioFile(val uri: Uri, val name: String?, val mime: String?, val size: Long?, val modified: Long?) {
    fun track(tags: Tags) = RemoteTrack(
        item = uri.toString(),
        title = tags.title.tag() ?: name?.substringBeforeLast('.').tag() ?: name.tag() ?: uri.lastPathSegment.orEmpty(),
        artists = listOfNotNull(tags.artist.tag()),
        album = tags.album.tag(),
        albumArtist = tags.albumArtist.tag(),
        discNo = tags.disc.number(),
        trackNo = tags.track.number(),
        year = tags.year.number(),
        genres = listOfNotNull(tags.genre.tag()),
        durationMs = (tags.duration ?: 0L).coerceIn(0L, Int.MAX_VALUE.toLong()).toInt(),
        format = AudioFormat(codec(name, mime), null, null, null, null),
        sizeBytes = size,
        path = name,
        coverKey = uri.toString(),
        mbidRecording = null,
        mbidAlbum = null,
        gain = ReplayGain(null, null, null, null),
        liked = null,
        rating = null,
        playCount = null,
        lastPlayedAt = null,
        addedAt = null,
        modifiedAt = modified,
        compilation = null,
    )
}

private inline fun <T> metadata(context: Context, uri: Uri, read: MediaMetadataRetriever.() -> T): T {
    val retriever = MediaMetadataRetriever()
    try {
        retriever.setDataSource(context, uri)
        return retriever.read()
    } finally {
        retriever.release()
    }
}

private fun readTags(context: Context, uri: Uri): Tags? = try {
    metadata(context, uri) {
        fun number(key: Int) = extractMetadata(key)?.substringBefore('/')?.trim()?.toIntOrNull()
        Tags(
            title = extractMetadata(MediaMetadataRetriever.METADATA_KEY_TITLE),
            artist = extractMetadata(MediaMetadataRetriever.METADATA_KEY_ARTIST),
            album = extractMetadata(MediaMetadataRetriever.METADATA_KEY_ALBUM),
            albumArtist = extractMetadata(MediaMetadataRetriever.METADATA_KEY_ALBUMARTIST),
            genre = extractMetadata(MediaMetadataRetriever.METADATA_KEY_GENRE),
            duration = extractMetadata(MediaMetadataRetriever.METADATA_KEY_DURATION)?.toLongOrNull(),
            year = number(MediaMetadataRetriever.METADATA_KEY_YEAR),
            disc = number(MediaMetadataRetriever.METADATA_KEY_DISC_NUMBER),
            track = number(MediaMetadataRetriever.METADATA_KEY_CD_TRACK_NUMBER),
        )
    }
} catch (denied: SecurityException) {
    throw denied
} catch (_: Exception) {
    // Media3 can play formats that the system tag reader does not understand.
    null
}

internal fun embeddedMusicCover(context: Context, uri: Uri): ByteArray? = runCatching {
    metadata(context, uri) { embeddedPicture?.takeIf { it.size <= 8 * 1024 * 1024 } }
}.getOrNull()
