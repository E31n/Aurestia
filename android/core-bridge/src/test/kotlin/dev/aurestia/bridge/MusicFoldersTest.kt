package dev.aurestia.bridge

import java.io.File
import java.io.IOException
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.test.runTest
import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

class MusicFoldersTest {
    @get:Rule val files = TemporaryFolder()

    @Test fun only_finished_imports_replace_the_previous_copy() = runTest {
        val root = files.newFolder("music")
        val old = File(root, "song.mp3").apply { writeText("old") }
        val rejected = IOException("source rejected")
        try {
            stageMusic(root, populate = {
                copy("", "song.mp3", "audio/mpeg") { "new".byteInputStream() }
            }) {
                assertEquals("new", old.readText())
                throw rejected
            }
            fail("rejected source")
        } catch (failure: IOException) {
            assertEquals(rejected.message, failure.message)
        }
        assertEquals("old", old.readText())
        assertEquals(listOf(root), files.root.listFiles()!!.toList())
    }

    @Test fun cancelled_or_oversized_streams_leave_nothing() = runTest {
        val root = File(files.root, "music")
        for (cancel in listOf(false, true)) {
            try {
                stageMusic(root, limitBytes = 4, populate = {
                    copy("", "one.aac", null) { "one".byteInputStream() }
                    copy("", "two.aac", null) {
                        if (cancel) throw CancellationException()
                        "two".byteInputStream()
                    }
                }) { fail("incomplete import") }
                fail("expected abort")
            } catch (failure: MusicImportException) {
                assertFalse(cancel)
                assertEquals(ImportProblem.Limit, failure.problem)
            } catch (_: CancellationException) {
                assertTrue(cancel)
            }
            assertTrue(files.root.listFiles()!!.isEmpty())
        }
    }

    @Test fun truncated_stream_cannot_replace_an_interrupted_import() = runTest {
        val root = File(files.root, "music")
        val backup = files.newFolder(".music.previous")
        File(backup, "song.mp3").writeText("complete")
        try {
            stageMusic(root, populate = {
                copy("", "song.mp3", "audio/mpeg", 10) { "partial".byteInputStream() }
            }) { fail("short stream") }
            fail("expected read error")
        } catch (failure: MusicImportException) {
            assertEquals(ImportProblem.Read, failure.problem)
        }
        assertEquals("complete", File(root, "song.mp3").readText())
        assertEquals(listOf(root), files.root.listFiles()!!.toList())
    }

    @Test fun unsupported_video_hidden_and_escaping_names_never_open() = runTest {
        val root = File(files.root, "music")
        val count = stageMusic(root, populate = {
            for (name in listOf("../song.mp3", "sub/song.wav", "bad\\song.flac", ".song.ogg", "text.txt")) {
                copy("", name, null) { error("unsafe name") }
            }
            copy("", "movie.mp4", "video/mp4") { error("video") }
        }) { fail("empty import") }
        assertEquals(0, count)
        assertFalse(root.exists())
    }

    @Test fun deleted_source_does_not_restore_old_selections() = runTest {
        val root = files.newFolder("selected")
        File(root, "old").mkdir()
        File(root, "old/a.wav").writeText("old")
        stageMusic(root, keepOthers = { false }, populate = {
            copy("new", "b.wav", "audio/wav") { "new".byteInputStream() }
        }) {}
        assertFalse(File(root, "old").exists())
        assertTrue(File(root, "new/b.wav").isFile)
    }

    @Test fun recovery_before_native_open_only_moves_import_backups() {
        val backup = files.newFolder(".selected.previous")
        File(backup, "complete").writeText("ok")
        val unrelated = files.newFolder(".other.previous")
        recoverMusicImports(files.root)
        assertTrue(File(files.root, "selected/complete").isFile)
        assertTrue(unrelated.isDirectory)
    }

    @Test fun selections_merge_and_reselecting_a_document_reuses_the_source() = runTest {
        val root = File(files.root, "selected")
        val add = sourceForImport(root, "Files", emptyList()) as SourceIntent.Add
        val saved = add.config.copy(id = 12)
        val status = SourceStatus(saved, SourceState.Idle, 1, null, 0)
        for ((id, bytes) in listOf("a" to "first", "b" to "other", "a" to "updated")) {
            val count = stageMusic(root, keepOthers = { true }, populate = {
                copy(id, "same.FLAC", "audio/flac") { bytes.byteInputStream() }
            }) {}
            assertEquals(1, count)
        }
        assertEquals("updated", File(root, "a/same.FLAC").readText())
        assertEquals("other", File(root, "b/same.FLAC").readText())
        assertEquals(SourceIntent.Rescan(12, true), sourceForImport(root, "Files", listOf(status)))
        assertEquals(SourceIntent.SetEnabled(12, true),
            sourceForImport(root, "Files", listOf(status.copy(config = saved.copy(enabled = false)))))
    }
}
