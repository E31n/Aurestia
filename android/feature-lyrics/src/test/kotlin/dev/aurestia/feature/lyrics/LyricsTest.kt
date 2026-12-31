package dev.aurestia.feature.lyrics

import androidx.compose.runtime.*
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.v2.createComposeRule
import dev.aurestia.bridge.*
import dev.aurestia.design.AurestiaTheme
import dev.aurestia.testing.FakeCore
import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [36], qualifiers = "w412dp-h915dp")
class LyricsTest {
    @get:Rule val ui = createComposeRule()
    private val core = FakeCore()
    private var visible by mutableStateOf(true)
    private lateinit var view: android.view.View

    private fun show() {
        val lines = List(60) { i -> LyricLine(i * 2000, i * 2000 + 2000, "Verse $i", emptyList(),
            Voice.Main, emptyList(), "Reading $i", "Meaning $i") }
        val doc = LyricsDoc(LyricsOrigin.Embedded, SyncLevel.Line, null, lines, emptyList())
        core.lyrics.value = core.lyrics.value.copy(doc = doc, state = LyricsState.Ready, offsetMs = 100)
        ui.setContent {
            AurestiaTheme(core.theme.value) {
                view = LocalView.current
                if (visible) LyricsScreen(core)
            }
        }
        ui.waitForIdle()
    }

    @Test fun practice_marks_stay_ordered_even_at_the_edges() {
        val marks = Span(5000, 8000)
        assertEquals(Span(7000, 8000), marks.markAt(7000, 10000, true))
        assertEquals(Span(9000, 10000), marks.markAt(9000, 10000, true))
        assertEquals(Span(0, 2000), marks.markAt(2000, 10000, false))
        assertEquals(Span(9999, 10000), marks.markAt(10000, 10000, true))
        assertEquals(Span(0, 1), marks.markAt(0, 10000, false))
    }

    @Test fun practice_waveform_seeks_with_the_keyboard() {
        show()
        ui.onNodeWithText("Practice").performClick()
        ui.onNodeWithContentDescription("Playback position").requestFocus().performKeyInput {
            pressKey(Key.DirectionLeft)
        }
        val seek = (core.intents.last() as Intent.Playback).value as PlaybackIntent.SeekTo
        assertEquals(37000, seek.ms)
    }

    @Test fun practice_uses_the_playhead_and_preserves_the_range_when_saving() {
        show()
        ui.onNodeWithText("Practice").performClick()
        ui.onNodeWithText("Set A", substring = true).performClick()
        ui.runOnIdle { core.playback.value = core.playback.value.copy(positionMs = 53000) }
        ui.onNodeWithText("Set B", substring = true).performClick()
        ui.onNodeWithContentDescription("A–B loop").performClick()
        assertEquals(Intent.Playback(PlaybackIntent.SetLoop(Span(42000, 53000))), core.intents.last())
        ui.onNodeWithText("Save loop").performScrollTo().performClick()
        val mark = (core.intents.last() as Intent.Library).value as LibraryIntent.AddBookmark
        assertEquals(core.tracks.first().id, mark.track)
        assertEquals(42000, mark.startMs)
        assertEquals(53000, mark.endMs)
    }

    @Test fun click_seeks() {
        show()
        ui.onNodeWithText("Verse 21").performClick()
        val seek = (core.intents.last() as Intent.Playback).value as PlaybackIntent.SeekTo
        assertEquals(41900, seek.ms)
        assertEquals(core.playback.value.play, seek.play)
    }

    @Test fun accessibility_scroll_pauses_following_without_seeking() {
        show()
        ui.onNodeWithText("Back to now").assertDoesNotExist()
        ui.onNode(hasScrollToIndexAction()).performScrollToIndex(36)
        ui.onNodeWithText("Back to now").assertIsDisplayed()
        ui.runOnIdle { core.playback.value = core.playback.value.copy(positionMs = 44000) }
        ui.onNodeWithText("Verse 36").assertIsDisplayed()
        ui.onNodeWithText("Back to now").performClick()
        ui.onNodeWithText("Verse 22").assertIsDisplayed()
        ui.onNodeWithText("Back to now").assertDoesNotExist()
        assertFalse(core.intents.any { it is Intent.Playback && it.value is PlaybackIntent.SeekTo })
    }

    @Test fun manual_search_can_choose_a_result_when_no_lyrics_were_selected() {
        show()
        ui.runOnIdle {
            core.lyrics.value = core.lyrics.value.copy(doc = null, state = LyricsState.NotFound)
        }
        ui.onNodeWithText("Search lyrics…").performClick()
        ui.onNodeWithText("Search").performClick()
        val query = (core.intents.last() as Intent.Lyrics).value as LyricsIntent.Search
        assertEquals(core.tracks.first().title, query.title)
        ui.runOnIdle {
            val hit = LyricsChoice("choice-7", LyricsOrigin.Lrclib, SyncLevel.Line, null, "Studio Ensemble")
            core.lyrics.value = core.lyrics.value.copy(choices = listOf(hit))
        }
        ui.onNodeWithText("No lyrics found").assertDoesNotExist()
        ui.onNodeWithText("Studio Ensemble").performClick()
        assertEquals(Intent.Lyrics(LyricsIntent.Select("choice-7")), core.intents.last())
    }

    @Test fun search_shows_progress_even_with_an_existing_version_and_can_return_to_it() {
        show()
        ui.onNodeWithContentDescription("Lyrics options").performClick()
        ui.onNodeWithText("Search lyrics…").performClick()
        ui.onNodeWithText("Search").performClick()
        ui.runOnIdle { core.lyrics.value = core.lyrics.value.copy(state = LyricsState.Loading) }
        ui.onNodeWithText("Searching LRCLIB…").assertExists()
        ui.onNodeWithText("Verse 21").assertDoesNotExist()
        ui.runOnIdle { core.lyrics.value = core.lyrics.value.copy(state = LyricsState.Ready) }
        ui.onNodeWithText("No lyrics found on search").assertExists()
        ui.onNodeWithText("Keep current lyrics").performClick()
        ui.onNodeWithText("Verse 21").assertExists()
    }

    @Test fun offline_paste_keeps_timestamps_and_rejects_an_empty_save() {
        show()
        ui.runOnIdle {
            core.lyrics.value = core.lyrics.value.copy(doc = null, state = LyricsState.NotFound)
            core.settings.value = core.settings.value.copy(
                values = mapOf(SettingKey.PrivacyOfflineOnly to kotlinx.serialization.json.JsonPrimitive(true))
            )
        }
        ui.onNodeWithText("Search lyrics…").assertDoesNotExist()
        ui.onNodeWithText("Paste your own…").performClick()
        ui.onNodeWithText("Save").assertIsNotEnabled()
        val body = "[00:03.00]Verse 1\n[00:06.00]Verse 2"
        ui.onNode(hasSetTextAction()).performTextInput(body)
        ui.onNodeWithText("Save").performClick()
        assertEquals(Intent.Lyrics(LyricsIntent.SetTrackText(core.tracks.first().id, body)), core.intents.last())
    }

    @Test fun custom_lyrics_removal_needs_confirmation() {
        show()
        ui.runOnIdle {
            val lyrics = core.lyrics.value
            core.lyrics.value = lyrics.copy(doc = lyrics.doc!!.copy(origin = LyricsOrigin.User))
        }
        ui.onNodeWithContentDescription("Lyrics options").performClick()
        ui.onNodeWithText("Paste your own…").performClick()
        ui.onNodeWithText("Remove custom lyrics").performClick()
        assertTrue(core.intents.none { it is Intent.Lyrics && it.value is LyricsIntent.SetTrackText })
        ui.onNode(hasText("Remove custom lyrics") and hasClickAction()).performClick()
        assertEquals(Intent.Lyrics(LyricsIntent.SetTrackText(core.tracks.first().id, "")), core.intents.last())
    }

    @Test fun layers_switch() {
        show()
        ui.onNodeWithContentDescription("Lyrics options").performClick()
        ui.onNodeWithText("Translation").performClick()
        val request = (core.intents.last() as Intent.Lyrics).value as LyricsIntent.SetLayers
        assertTrue(request.layers.translation)
        ui.runOnIdle { core.lyrics.value = core.lyrics.value.copy(layers = request.layers) }
        ui.onNodeWithText("Meaning 21").assertExists()
    }

    @Test fun timing_keeps_the_displayed_version_and_resets_both_controls() {
        show()
        ui.runOnIdle { core.lyrics.value = core.lyrics.value.copy(timingKey = "version") }
        ui.onNodeWithText("Timing").performClick()
        ui.onNodeWithText("Faster").performClick()
        ui.onNodeWithText("Earlier (+0.1 s)").performClick()
        fun last() = (core.intents.last() as Intent.Lyrics).value as LyricsIntent.SetTiming
        assertEquals(LyricsIntent.SetTiming(core.lyrics.value.track!!, "version", 200, 1), last())
        ui.onNodeWithText("Reset timing").performClick()
        assertEquals(LyricsIntent.SetTiming(core.lyrics.value.track!!, "version", 0, 0), last())
    }

    @Test fun scroll_pauses_following() {
        show()
        ui.onNodeWithText("Verse 21").performTouchInput { swipeUp() }
        ui.onNodeWithText("Back to now").assertIsDisplayed().performClick()
        ui.onNodeWithText("Verse 21").assertIsDisplayed()
    }

    @Test fun keeps_screen_on_only_while_visible() {
        show()
        ui.runOnIdle { assertTrue(view.keepScreenOn); visible = false }
        ui.runOnIdle { assertFalse(view.keepScreenOn) }
    }
}
