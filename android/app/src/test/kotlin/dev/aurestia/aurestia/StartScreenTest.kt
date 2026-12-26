package dev.aurestia.aurestia

import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithText
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

class TestApp : android.app.Application(), ScreenHost {
    override val client = dev.aurestia.testing.FakeCore()
}

@RunWith(RobolectricTestRunner::class)
// Run Robolectric on API 36: minor SDK 37.1 has no separate image, and API 36 is cached locally.
@Config(sdk = [36], application = TestApp::class)
class StartScreenTest {

    @get:Rule
    val composeRule = createAndroidComposeRule<MainActivity>()

    @Test
    fun startScreenShowsAurestia() {
        assertTextFullyInsideScreen("Aurestia")
    }

    @Test
    @Config(qualifiers = "w800dp-h360dp-land-night")
    fun startScreenSurvivesDarkLandscape() {
        assertTextFullyInsideScreen("Aurestia")
    }

    @Test
    @Config(qualifiers = "ldrtl-w360dp-h640dp")
    fun startScreenSurvivesRtl() {
        assertTextFullyInsideScreen("Aurestia")
    }

    @Test
    @Config(fontScale = 2.0f, qualifiers = "w320dp-h568dp")
    fun startScreenSurvivesLargeFontScale() {
        assertTextFullyInsideScreen("Aurestia")
    }

    private fun assertTextFullyInsideScreen(text: String) {
        val node = composeRule.onNodeWithText(text)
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
        assertTrue("Text width must be positive", semanticsNode.size.width > 0)
        assertTrue("Text height must be positive", semanticsNode.size.height > 0)
        assertTrue("Text left ($left) is outside screen left (0)", left >= 0f)
        assertTrue("Text top ($top) is outside screen top (0)", top >= 0f)
        assertTrue("Text right ($right) exceeds screen width ($screenWidth)", right <= screenWidth)
        assertTrue("Text bottom ($bottom) exceeds screen height ($screenHeight)", bottom <= screenHeight)
    }
}
