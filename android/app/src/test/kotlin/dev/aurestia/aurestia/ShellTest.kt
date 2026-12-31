package dev.aurestia.aurestia

import android.net.Uri
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.unit.dp
import dev.aurestia.bridge.*
import dev.aurestia.design.route
import dev.aurestia.testing.enterKeyboardMode
import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [36], qualifiers = "w412dp-h915dp", application = TestApp::class)
class ShellTest {
    @get:Rule val ui = createAndroidComposeRule<MainActivity>()
    private val core get() = (ui.activity.application as TestApp).client

    private fun tab(label: String) =
        ui.onNode(hasText(label) and SemanticsMatcher.expectValue(SemanticsProperties.Role, Role.Tab))

    @Test fun navigation_labels_targets_and_selection() {
        for (label in listOf("Lobby", "Library", "Search", "Tools")) {
            tab(label).assertIsDisplayed().assertHasClickAction()
                .assertWidthIsAtLeast(48.dp).assertHeightIsAtLeast(48.dp)
        }
        tab("Lobby").assertIsSelected()
        tab("Tools").assertIsNotSelected().performClick()
        tab("Tools").assertIsSelected()
        tab("Lobby").assertIsNotSelected().performClick()
        tab("Lobby").assertIsSelected()
    }

    @Test fun phone_lobby_mini_player_opens_on_tap() {
        ui.onNodeWithTag("mini-player").assertIsDisplayed().assertTextContains(core.tracks.first().title)
            .assertHasClickAction().performClick()
        ui.onNodeWithContentDescription("Minimise player").assertIsDisplayed()
    }

    @Test fun keyboard_player_returns_focus_to_the_mini_player_on_escape() {
        ui.runOnIdle { ui.activity.window.decorView.enterKeyboardMode() }
        ui.onNodeWithTag("mini-player").requestFocus().assertIsFocused().performKeyInput { pressKey(Key.Enter) }
        ui.onNodeWithContentDescription("Minimise player").assertIsFocused().performKeyInput {
            pressKey(Key.Escape)
        }
        ui.onNodeWithTag("mini-player").assertIsFocused()
    }

    @Test fun registry_and_fallback() {
        assertNotNull(screens()[RouteKind.Queue])
        assertNotNull(screens()[RouteKind.Search])
        core.requests.value = listOf(Waiting(1, UiRequest.Open(RouteKind.WidgetBuilder.route())))
        ui.onNodeWithText("Lobby widgets").assertIsDisplayed()
        assertNotNull(screens()[RouteKind.Customise])
        var opened: Route? = null
        val edit = UiRequest.Command("home.loosen", listOf(Permission.Do("app")))
        assertNull(runCommand(core, edit) { opened = it })
        assertEquals(RouteKind.Customise, opened?.kind)
        assertEquals(R.string.shell_command_refused, runCommand(core, edit.copy(grants = emptyList())) {})
        assertTrue(core.requests.value.isEmpty())
    }

    @Test fun requests_are_carried_out() {
        core.requests.value = listOf(Waiting(1, UiRequest.Browse(Private("about:blank"), true)),
            Waiting(2, UiRequest.Open(RouteKind.Queue.route())))
        ui.onNodeWithText("Open this address?").assertIsDisplayed()
        ui.onNodeWithText("Cancel").performClick()
        ui.onNodeWithText("Now playing").assertIsDisplayed()
        assertTrue(core.requests.value.isEmpty())
    }

    @Test fun commands_require_their_specific_grant() {
        ui.waitForIdle()
        val startup = core.intents.toList()
        assertEquals(listOf(Intent.Theme(ThemeIntent.SystemLooks(false))), startup)
        val command = UiRequest.Command("like-song", listOf(Permission.Do("app")))
        assertEquals(R.string.shell_command_refused, runCommand(core, command) {})
        assertEquals(startup, core.intents)
        assertNull(runCommand(core, command.copy(grants = listOf(Permission.Do("library")))) {})
        assertTrue(core.intents.drop(startup.size).single() is Intent.Library)
        assertEquals(R.string.shell_command_unknown, runCommand(core, UiRequest.Command("window-close", null)) {})
    }

    @Test fun mini_player_expands_with_the_finger() {
        assertTrue(settlePlayer(.5f, 0f))
        assertFalse(settlePlayer(.4f, 0f))
        assertTrue(settlePlayer(.2f, -900f))
        tab("Tools").performClick()
        ui.onNodeWithText(core.tracks.first().title).performTouchInput {
            swipe(center, center.copy(y = center.y - height * 10f), durationMillis = 160)
        }
        ui.onNodeWithContentDescription("Minimise player").assertIsDisplayed()
    }

    @Test fun rotation_and_process_death_keep_the_place() {
        tab("Tools").performClick()
        ui.onNodeWithText("Queue").performClick()
        ui.onNodeWithText("Now playing").assertIsDisplayed()
        ui.activityRule.scenario.recreate()
        ui.onNodeWithText("Now playing").assertIsDisplayed()
    }

    @Test fun opens_audio_files_and_links() {
        assertEquals(RouteKind.Album.route(17), routeForLink(Uri.parse("aurestia://album/17")))
        assertNull(routeForLink(Uri.parse("aurestia://album/invalid")))
        val uri = Uri.parse("content://music/song")
        val incoming = android.content.Intent(android.content.Intent.ACTION_VIEW).setDataAndType(uri, "audio/flac")
        assertEquals(uri, ui.activity.incoming(incoming))
    }

    @Test @Config(qualifiers = "sw700dp-w900dp-h700dp-land")
    fun edge_to_edge() {
        ui.onNodeWithText("Aurestia").assertIsDisplayed()
        ui.onNodeWithText("Search").assertIsDisplayed()
        ui.onNodeWithTag("mini-player").assertDoesNotExist()
        tab("Tools").performClick()
        ui.onNodeWithTag("mini-player").assertIsDisplayed()
        ui.onNodeWithText("Queue").assertIsDisplayed()
    }
}
