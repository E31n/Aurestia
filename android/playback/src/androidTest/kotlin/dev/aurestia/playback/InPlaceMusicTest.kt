package dev.aurestia.playback

import android.content.ContentValues
import android.provider.MediaStore
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.filters.SdkSuppress
import androidx.test.platform.app.InstrumentationRegistry
import dev.aurestia.bridge.*
import java.io.File
import java.nio.ByteBuffer
import java.nio.ByteOrder
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith

/** Use a disposable emulator. The test APK has its own profile and creates one silent recording. */
@RunWith(AndroidJUnit4::class)
@SdkSuppress(minSdkVersion = 30)
class InPlaceMusicTest {
    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val app = instrumentation.targetContext

    private fun open(): Core {
        lateinit var backend: ExoAudioBackend
        instrumentation.runOnMainSync { backend = ExoAudioBackend(app, startSession = {}) }
        return Core(app, backend, Platform(app))
    }

    @Test fun mediaStoreAudioIsIndexedAndPlayedWithoutImport() {
        instrumentation.uiAutomation.grantRuntimePermission(app.packageName, audioPermission)
        val title = "AuSilent" + System.nanoTime()
        val resolver = app.contentResolver
        val values = ContentValues().apply {
            put(MediaStore.Audio.Media.DISPLAY_NAME, "$title.wav")
            put(MediaStore.Audio.Media.MIME_TYPE, "audio/wav")
            put(MediaStore.Audio.Media.RELATIVE_PATH, "Music/AurestiaQA/nested/")
            put(MediaStore.Audio.Media.IS_PENDING, 1)
        }
        val uri = checkNotNull(resolver.insert(MediaStore.Audio.Media.EXTERNAL_CONTENT_URI, values))
        try {
            val pcm = ByteBuffer.allocate(44100 * 2 * 3 + 44).order(ByteOrder.LITTLE_ENDIAN)
            pcm.put("RIFF".toByteArray()).putInt(pcm.capacity() - 8).put("WAVEfmt ".toByteArray())
                .putInt(16).putShort(1).putShort(1).putInt(44100).putInt(88200).putShort(2).putShort(16)
                .put("data".toByteArray()).putInt(pcm.capacity() - 44)
            checkNotNull(resolver.openOutputStream(uri)).use { it.write(pcm.array()) }
            resolver.update(uri, ContentValues().apply { put(MediaStore.Audio.Media.IS_PENDING, 0) }, null, null)
            open().use { core ->
                runBlocking {
                    core.indexDeviceAudio(app, "QA device audio")
                    val track = withTimeout(30_000) {
                        var songs = emptyList<Track>()
                        while (songs.isEmpty()) {
                            delay(150)
                            songs = (core.query(Query.Search(title, 5)) as QueryResult.Search).value.tracks
                        }
                        songs.single()
                    }
                    core.dispatch(Intent.Queue(QueueIntent.Play(PlayTarget.Tracks(listOf(track.id)), Start.First, null)))
                    withTimeout(20_000) {
                        core.playback.first { it.track?.id == track.id && it.status == PlayStatus.Playing && it.positionMs > 0 }
                    }
                    assertFalse(File(app.noBackupFilesDir, "music").walk().any { it.name == "$title.wav" })
                }
            }
        } finally {
            resolver.delete(uri, null, null)
        }
    }

    @Test fun scriptStartsOnlyAfterEnableAndCanBeRemoved() {
        val id = "qa-" + System.nanoTime()
        val folder = File(app.noBackupFilesDir, "plugins/script-$id")
        check(folder.mkdirs())
        try {
            File(folder, "plugin.json").writeText("""{"id":"$id","main":"main.js","name":"$id","hosts":[]}""")
            File(folder, "main.js").writeText("""export default { videoSearch: true,
                search: () => [{id:"preview", title:"Test interview", video:true}] };""")
            open().use { core ->
                runBlocking {
                    fun change(value: PluginChange) = core.dispatch(Intent.Source(SourceIntent.Plugin(value)))
                    assertFalse(core.sources.value.plugins.single { it.id == id }.on)
                    assertNotEquals("true", core.settings.value.values[SettingKey.PluginsAutoUpdate]?.toString())
                    change(PluginChange.Toggle(id, true))
                    val running = withTimeout(25_000) {
                        core.sources.first { slice -> slice.plugins.any { it.id == id && it.state == PluginState.Running } }
                    }
                    val source = running.sources.single { it.config.name == id }.config.id
                    val hits = core.query(Query.SearchSource(source, "preview", 5)) as QueryResult.Live
                    assertTrue(hits.value.single().video)
                    change(PluginChange.Toggle(id, false))
                    withTimeout(15_000) {
                        core.sources.first { slice -> slice.sources.any { it.config.id == source && !it.config.enabled } }
                    }
                    change(PluginChange.RemoveFiles(id))
                    withTimeout(10_000) { core.sources.first { slice -> slice.plugins.none { it.id == id } } }
                    assertFalse(folder.exists())
                    core.dispatch(Intent.Source(SourceIntent.Remove(source)))
                }
            }
        } finally {
            File(folder, "plugin.json").delete()
            File(folder, "main.js").delete()
            folder.delete()
        }
    }
}
