package dev.aurestia.aurestia

import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import dev.aurestia.bridge.*
import dev.aurestia.design.route
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [36], qualifiers = "sw412dp-w412dp-h915dp", application = TestApp::class)
class PhoneLobbyTest {
    @get:Rule val ui = createAndroidComposeRule<MainActivity>()
    private val core get() = (ui.activity.application as TestApp).client

    @Test
    fun musicLobbyShowsNewArrivalsAndCanReturnFromShortcuts() {
        ui.onNodeWithText("Recently added").assertIsDisplayed()
        ui.onNodeWithText("New tracks").assertIsDisplayed()
        ui.onNodeWithText(core.tracks[1].title).performScrollTo().performClick()
        val target = PlayTarget.List(TrackFilter.All, TrackSort(TrackSortKey.Added, true))
        assertEquals(Intent.Queue(QueueIntent.Play(target, Start.Song(core.tracks[1].id), null)), core.intents.last())
        ui.onNodeWithContentDescription("Lobby options").performScrollTo().performClick()
        ui.onNodeWithContentDescription("Show music lobby").performClick()
        ui.onNodeWithText("Recently added").assertIsDisplayed()
    }

    @Test
    fun shortcutsReplaceWidgetsAndPlaybackStaysInTheMiniPlayer() {
        ui.onNodeWithContentDescription("Lobby options").performClick()
        val home = core.home.value
        val layout = Layout(listOf("now-playing", "lyrics", "radio", "mixes", "recent").map {
            Tile(it, it, Rect(0f, 0f, 24f, 14f))
        })
        core.home.value = home.copy(doc = home.doc.copy(layouts = Layouts(layout, layout)))
        // Every mounted widget in FakeCore would repeat the song title.
        ui.onAllNodesWithText(core.tracks.first().title).assertCountEquals(1)
        ui.onAllNodesWithText("3 songs").assertCountEquals(2)
        for (label in listOf("Queue", "Library", "Playlists", "Sources", "Downloads", "Bookmarks")) {
            ui.onNodeWithContentDescription(label).assertIsDisplayed().assertHasClickAction()
        }
        ui.onNodeWithContentDescription("Queue").performClick()
        ui.onNodeWithText("Now playing").assertIsDisplayed()
    }

    @Test
    fun hidingTheDockLeavesTheMiniPlayerAndARestoreButton() {
        ui.onNodeWithContentDescription("Lobby options").performClick()
        ui.onNodeWithContentDescription("Hide shortcuts and clock").performClick()
        ui.onNodeWithContentDescription("Queue").assertDoesNotExist()
        ui.onNodeWithText(core.tracks.first().title).assertIsDisplayed()
        ui.onNodeWithContentDescription("Show shortcuts and clock").performClick()
        ui.onNodeWithContentDescription("Queue").assertIsDisplayed()
    }

    @Test
    fun phoneEditorShowsOnlyShortcutsThatCanAppearOnTheLobby() {
        core.requests.value = listOf(Waiting(1, UiRequest.Open(RouteKind.WidgetBuilder.route())))
        ui.onNodeWithText("Lobby widgets").assertIsDisplayed()
        ui.onNodeWithText("Queue").assertHasClickAction()
        ui.onNodeWithText("Bookmarks").performScrollTo().assertHasClickAction()
        ui.onNodeWithText("Add a widget").assertDoesNotExist()
    }

    @Test
    fun editingUsesTheCurrentLayoutAndPreservesTileIdentity() {
        ui.onNodeWithContentDescription("Lobby options").performClick()
        val home = core.home.value
        val queue = Tile("my-queue", "queues", Rect(2f, 3f, 20f, 14f), hidden = true)
        val locked = queue.copy(id = "locked", widget = "library", hidden = false, locked = true)
        val layout = Layout(listOf(queue, locked))
        core.home.value = home.copy(doc = home.doc.copy(layouts = Layouts(portrait = layout)))
        ui.onNodeWithContentDescription("Queue").assertDoesNotExist()
        ui.onNodeWithContentDescription("Lobby options").performClick()
        ui.onNodeWithContentDescription("Library").assertIsNotEnabled()
        ui.onNodeWithContentDescription("Queue").assertIsOff().performClick()
        val edit = EditOp.SetTile(LayoutKind.Portrait, queue.copy(hidden = false))
        assertEquals(Intent.Home(HomeIntent.Edit(edit)), core.intents.last())
        ui.onNodeWithContentDescription("Sources").performClick()
        val added = ((core.intents.last() as Intent.Home).value as HomeIntent.Edit).op as EditOp.AddTile
        assertEquals(LayoutKind.Portrait, added.layout)
        assertEquals("sources", added.tile.widget)
        assertTrue(added.tile.hidden)
    }

    @Test
    @Config(fontScale = 2f, qualifiers = "sw320dp-w320dp-h568dp")
    fun largeTypeKeepsTheLastShortcutReachable() {
        ui.onNodeWithContentDescription("Lobby options").performClick()
        ui.onNodeWithContentDescription("Bookmarks").performScrollTo().assertIsDisplayed()
        ui.onNodeWithContentDescription("Lobby options").assertIsDisplayed()
    }

    @Test
    @Config(qualifiers = "sw360dp-w800dp-h360dp-land")
    fun aLandscapePhoneKeepsTheSameShortcutsWithoutATrack() {
        core.playback.value = core.playback.value.copy(track = null)
        ui.onNodeWithContentDescription("Sources").performScrollTo().assertIsDisplayed()
        ui.onNodeWithContentDescription("Lobby options").assertIsDisplayed()
        ui.onNodeWithText(core.tracks.first().title).assertDoesNotExist()
    }
}
