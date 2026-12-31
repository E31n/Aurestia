package dev.aurestia.feature.player

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Text
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.*
import androidx.compose.ui.unit.dp
import androidx.compose.ui.test.junit4.v2.createComposeRule
import dev.aurestia.bridge.*
import dev.aurestia.design.AurestiaTheme
import dev.aurestia.design.route
import dev.aurestia.live.SpectrumStyle
import dev.aurestia.testing.FakeCore
import dev.aurestia.testing.enterKeyboardMode
import kotlinx.serialization.json.JsonObject
import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [36], qualifiers = "w412dp-h915dp")
class PlayerTest {
    @get:Rule val ui = createComposeRule()
    private val core = FakeCore()

    @Test fun repeat_announces_each_mode_and_cycles_back_to_off() {
        ui.setContent { AurestiaTheme(core.theme.value) { Transport(core, playing = false) } }
        val repeat = ui.onNodeWithContentDescription("Repeat")
        fun advance(state: String, next: RepeatMode) {
            repeat.assert(SemanticsMatcher.expectValue(SemanticsProperties.StateDescription, state)).performClick()
            assertEquals(Intent.Queue(QueueIntent.SetRepeat(next)), core.intents.last())
            ui.runOnIdle { core.queue.value = core.queue.value.copy(repeat = next) }
        }
        advance("Off", RepeatMode.All)
        advance("All tracks", RepeatMode.One)
        advance("One track", RepeatMode.Off)
    }

    @Test fun halo_is_selectable_and_saved() {
        ui.setContent {
            AurestiaTheme(core.theme.value) {
                Column { StageOptions(core, rememberSpectrumSettings(core)) }
            }
        }
        ui.onNodeWithText("Halo").performClick().assertIsSelected()
        for (unused in listOf("Tips", "Thickness", "Second layer", "Fade the colour")) {
            ui.onNodeWithText(unused).assertDoesNotExist()
        }
        ui.onNodeWithText("Colour style").assertDoesNotExist()
        ui.onNodeWithText("Tonal").assertDoesNotExist()
        ui.onNodeWithContentDescription("Blurred background").performClick()
        ui.onNodeWithContentDescription("Rotate with the music").performClick()
        val setting = (core.intents.last() as Intent.Settings).value as SettingsIntent.Set
        val saved = readSpectrum(setting.value as JsonObject)
        assertEquals(SpectrumStyle.Halo, saved.style)
        assertFalse((setting.value as JsonObject).containsKey("colorStyle"))
        assertFalse(saved.blurredBackground)
        assertTrue(saved.rotate)
    }

    private fun player(modifier: Modifier = Modifier, open: (Route) -> Unit = {}) {
        ui.setContent {
            AurestiaTheme(core.theme.value) {
                PlayerScreen(core, RouteKind.Player, {}, {}, modifier, onOpen = open) { Text("Verse") }
            }
        }
    }

    @Test fun layout_and_memory() {
        player()
        ui.onNodeWithContentDescription("Lyrics").performClick()
        ui.onNodeWithText("Verse").assertIsDisplayed()
        val setting = (core.intents.last() as Intent.Settings).value as SettingsIntent.Set
        assertEquals("\"Lyrics\"", setting.value.toString())
        assertEquals(PlayerLayout.Poster, initialLayout(RouteKind.Player, "Poster"))
        assertEquals(PlayerLayout.Queue, initialLayout(RouteKind.Queue, "Poster"))
    }

    @Test fun layout_swipe_and_memory() {
        player()
        ui.onNodeWithText("FLAC · 16 bit · 44.1 kHz").performTouchInput {
            swipe(center, center.copy(x = center.x - 120.dp.toPx()))
        }
        ui.onNodeWithText("Verse").assertIsDisplayed()
        assertTrue(core.intents.last() is Intent.Settings)
    }

    @Test fun format_opens_audio_details_and_output() {
        player()
        ui.onNodeWithText("FLAC · 16 bit · 44.1 kHz").performClick()
        ui.onNodeWithText("FLAC / 16 bit / 44.1 kHz / Local").assertIsDisplayed()
        ui.onNodeWithText("Output").assertIsDisplayed()
    }

    @Test fun metadata_opens_the_playing_artist_and_album() {
        val visits = mutableListOf<Route>()
        player { visits.add(it) }
        val track = core.tracks.first()
        ui.onNodeWithText("Local").assertIsDisplayed()
        ui.onNodeWithText(track.artists.single().name).performClick()
        ui.onNodeWithText(track.album!!.title).performClick()
        assertEquals(listOf(RouteKind.Artist.route(1), RouteKind.Album.route(1)), visits)
    }

    @Test fun compact_player_keeps_transport_and_view_switching() {
        player(Modifier.size(320.dp, 540.dp))
        ui.onNodeWithContentDescription("Play").assertIsDisplayed().performClick()
        assertEquals(Intent.Playback(PlaybackIntent.Toggle), core.intents.single())
        ui.onNodeWithContentDescription("Lyrics").assertIsDisplayed().performClick()
        ui.onNodeWithText("Verse").assertIsDisplayed()
        ui.onNodeWithContentDescription("Player").performClick()
        ui.onNodeWithText("Player").assertIsSelected()
        ui.onNodeWithContentDescription("Visualiser").assertIsDisplayed()
        ui.onNodeWithContentDescription("Queue").assertIsDisplayed()
    }

    @Test fun unavailable_format_uses_the_player_title() {
        core.playback.value = core.playback.value.copy(format = null, version = null)
        player()
        ui.onNodeWithText("Now playing").assertIsDisplayed()
        ui.onNodeWithText("Local").assertDoesNotExist()
    }

    @Test fun active_loop_bounds_seeking_and_can_be_cleared_from_the_player() {
        core.playback.value = core.playback.value.copy(loopRange = Span(40_000, 45_000))
        player()
        ui.onNodeWithContentDescription("Seek").performSemanticsAction(SemanticsActions.SetProgress) { it(.8f) }
        val seek = (core.intents.single() as Intent.Playback).value as PlaybackIntent.SeekTo
        assertEquals(44_999, seek.ms)
        ui.onNodeWithContentDescription("End A–B loop").performClick()
        assertEquals(Intent.Playback(PlaybackIntent.SetLoop(null)), core.intents.last())
    }

    @Test fun cover_swipe_changes_song() {
        player()
        ui.onNodeWithContentDescription(core.tracks.first().album!!.title).performTouchInput { swipeLeft() }
        assertEquals(Intent.Playback(PlaybackIntent.Next), core.intents.single())
    }

    @Test fun queue_drag_and_sections() {
        ui.setContent { AurestiaTheme(core.theme.value) { QueueScreen(core) } }
        ui.onNodeWithText("Now playing").assertIsDisplayed()
        ui.onNodeWithText("Next from the album or playlist").assertIsDisplayed()
        ui.onAllNodesWithContentDescription("Move song", useUnmergedTree = true)[1].performTouchInput {
            swipe(center, center.copy(y = center.y + 90.dp.toPx()))
        }
        assertEquals(Intent.Queue(QueueIntent.Move(1, 1, null)), core.intents.last())
        ui.onNodeWithText(core.tracks[2].title).performTouchInput { swipeLeft() }
        assertEquals(Intent.Queue(QueueIntent.Remove(1, listOf(2))), core.intents.last())
    }

    @Test fun queue_keyboard_actions_are_scoped_to_the_focused_song() {
        lateinit var root: android.view.View
        ui.setContent {
            root = androidx.compose.ui.platform.LocalView.current
            AurestiaTheme(core.theme.value) { QueueScreen(core) }
        }
        ui.runOnIdle { root.enterKeyboardMode() }
        ui.onNodeWithText(core.tracks[1].title).requestFocus().assertIsFocused().performKeyInput {
            withKeyDown(Key.CtrlLeft) { pressKey(Key.DirectionUp) }
            withKeyDown(Key.CtrlLeft) { pressKey(Key.DirectionDown) }
            pressKey(Key.Delete)
        }
        assertEquals(listOf(
            Intent.Queue(QueueIntent.Move(1, 1, 0)),
            Intent.Queue(QueueIntent.Move(1, 1, null)),
            Intent.Queue(QueueIntent.Remove(1, listOf(1))),
        ), core.intents.filterIsInstance<Intent.Queue>())
    }

    @Test fun queue_switcher() {
        val q = core.queue.value
        core.queue.value = q.copy(queues = q.queues + q.queues.first().copy(id = 2, name = "Second"))
        ui.setContent { AurestiaTheme(core.theme.value) { QueueScreen(core) } }
        ui.onNodeWithText(q.queues.first().name).performClick()
        ui.onNodeWithText("Second").performClick()
        assertEquals(Intent.Queue(QueueIntent.Switch(2)), core.intents.last())
    }

    @Test fun nerd_line() {
        ui.setContent { AurestiaTheme(core.theme.value) { Text(nerdLine(core.playback.value)) } }
        ui.onNodeWithText("FLAC / 16 bit / 44.1 kHz / Local").assertIsDisplayed()
    }
}
