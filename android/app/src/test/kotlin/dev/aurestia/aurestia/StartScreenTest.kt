package dev.aurestia.aurestia

import android.content.res.Configuration
import android.graphics.Insets
import android.view.WindowInsets
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.unit.dp
import dev.aurestia.bridge.ArtProblem
import dev.aurestia.bridge.ArtState
import dev.aurestia.bridge.Intent
import dev.aurestia.bridge.ThemeIntent
import dev.aurestia.testing.FakeCore
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.async
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

class TestApp : android.app.Application(), ScreenHost {
    override val client = FakeCore()
}

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [36], application = TestApp::class)
class SystemAppearanceTest {
    @get:Rule val ui = createComposeRule()

    @Test fun system_changes_are_reported_even_with_an_explicit_theme() {
        val core = FakeCore()
        val night = mutableStateOf(false)
        ui.setContent {
            val configuration = Configuration(LocalConfiguration.current).apply {
                uiMode = if (night.value) Configuration.UI_MODE_NIGHT_YES else Configuration.UI_MODE_NIGHT_NO
            }
            CompositionLocalProvider(LocalConfiguration provides configuration) { SystemAppearance(core) }
        }
        ui.runOnIdle { night.value = true }
        ui.runOnIdle { night.value = false }
        ui.runOnIdle {
            assertEquals(listOf(false, true, false).map { Intent.Theme(ThemeIntent.SystemLooks(it)) }, core.intents)
        }
    }
}

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [36], application = TestApp::class)
@OptIn(ExperimentalCoroutinesApi::class)
class LaunchScreenTest {
    @Test fun nothing_is_drawn_before_the_app_is_ready() {
        val view = android.view.View(org.robolectric.RuntimeEnvironment.getApplication())
        var ready = false
        view.holdLaunchScreen { ready }
        assertTrue("held", view.viewTreeObserver.dispatchOnPreDraw())
        ready = true
        assertFalse("drawn", view.viewTreeObserver.dispatchOnPreDraw())
        ready = false
        assertFalse("never held again", view.viewTreeObserver.dispatchOnPreDraw())
    }

    @Test fun waits_for_the_pictures_of_the_lobby_but_not_for_ever() = runTest {
        val core = FakeCore()
        core.home.value = core.home.value.copy(scene = ArtState.Loading("scene"))
        val waiting = async { core.awaitLobby(); testScheduler.currentTime }
        advanceTimeBy(300)
        assertFalse(waiting.isCompleted)
        core.home.value = core.home.value.copy(scene = ArtState.Fallback("scene", ArtProblem.Offline))
        assertEquals(300L, waiting.await())
        core.home.value = core.home.value.copy(scene = ArtState.Loading("scene"))
        core.awaitLobby()
        assertEquals(1800L, testScheduler.currentTime)
    }
}

@RunWith(RobolectricTestRunner::class)
// Run Robolectric on API 36: minor SDK 37.1 has no separate image, and API 36 is cached locally.
@Config(sdk = [36], application = TestApp::class)
class StartScreenTest {

    @get:Rule
    val composeRule = createAndroidComposeRule<MainActivity>()

    @Test
    fun startScreenShowsLobbyOptions() {
        assertLobbyOptionsInsideScreen()
    }

    @Test
    @Config(qualifiers = "w800dp-h360dp-land-night")
    fun startScreenSurvivesDarkLandscape() {
        assertLobbyOptionsInsideScreen()
        val core = (composeRule.activity.application as TestApp).client
        assertEquals(Intent.Theme(ThemeIntent.SystemLooks(true)), core.intents.single())
    }

    @Test
    @Config(qualifiers = "ldrtl-w360dp-h640dp")
    fun startScreenSurvivesRtl() {
        assertLobbyOptionsInsideScreen()
    }

    @Test
    @Config(fontScale = 2.0f, qualifiers = "w320dp-h568dp")
    fun startScreenSurvivesLargeFontScale() {
        assertLobbyOptionsInsideScreen()
    }

    @Test
    @Config(qualifiers = "w320dp-h568dp")
    fun keyboardLeavesRoomToReadAndEditSearch() {
        composeRule.onNodeWithText("Search").performClick()
        val field = composeRule.onNode(hasSetTextAction())
        field.performTextInput("night")
        val decor = composeRule.activity.window.decorView
        val keyboard = decor.height / 2
        composeRule.runOnIdle {
            val insets = WindowInsets.Builder()
                .setInsets(WindowInsets.Type.ime(), Insets.of(0, 0, 0, keyboard))
                .setVisible(WindowInsets.Type.ime(), true)
                .build()
            decor.dispatchApplyWindowInsets(insets)
        }
        field.performTextInput(" sky")
        field.assertIsDisplayed().assertIsFocused().assertTextContains("night sky").assertHeightIsAtLeast(48.dp)
        assertTrue(field.fetchSemanticsNode().boundsInWindow.bottom <= decor.height - keyboard)
    }

    private fun assertLobbyOptionsInsideScreen() {
        val node = composeRule.onNodeWithContentDescription("Lobby options")
        node.assertIsDisplayed()

        val semanticsNode = node.fetchSemanticsNode()
        val left = semanticsNode.positionInWindow.x
        val top = semanticsNode.positionInWindow.y
        val right = left + semanticsNode.size.width
        val bottom = top + semanticsNode.size.height

        val decorView = composeRule.activity.window.decorView
        val screenWidth = decorView.width.toFloat()
        val screenHeight = decorView.height.toFloat()

        assertTrue("Screen width must be positive", screenWidth > 0f)
        assertTrue("Screen height must be positive", screenHeight > 0f)
        assertTrue("Button width must be positive", semanticsNode.size.width > 0)
        assertTrue("Button height must be positive", semanticsNode.size.height > 0)
        assertTrue("Button left ($left) is outside screen left (0)", left >= 0f)
        assertTrue("Button top ($top) is outside screen top (0)", top >= 0f)
        assertTrue("Button right ($right) exceeds screen width ($screenWidth)", right <= screenWidth)
        assertTrue("Button bottom ($bottom) exceeds screen height ($screenHeight)", bottom <= screenHeight)
    }
}
