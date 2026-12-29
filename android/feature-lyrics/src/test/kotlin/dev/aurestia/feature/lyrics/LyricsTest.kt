package dev.aurestia.feature.lyrics

import androidx.compose.runtime.*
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

    @Test fun click_seeks() {
        show()
        ui.onNodeWithText("Verse 21").performClick()
        val seek = (core.intents.last() as Intent.Playback).value as PlaybackIntent.SeekTo
        assertEquals(41900, seek.ms)
        assertEquals(core.playback.value.play, seek.play)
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
