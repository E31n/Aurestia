package dev.aurestia.aurestia

import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.onNodeWithText
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [36])
class StartScreenTest {

    @get:Rule
    val composeRule = createComposeRule()

    @Test
    fun startScreenShowsAurestia() {
        composeRule.setContent {
            AurestiaApp()
        }

        composeRule.onNodeWithText("Aurestia").assertIsDisplayed()
    }

    @Test
    @Config(qualifiers = "w800dp-h360dp-land-night")
    fun startScreenSurvivesDarkLandscape() {
        composeRule.setContent {
            AurestiaApp()
        }

        composeRule.onNodeWithText("Aurestia").assertIsDisplayed()
    }

    @Test
    @Config(qualifiers = "ldrtl-w360dp-h640dp")
    fun startScreenSurvivesRtl() {
        composeRule.setContent {
            AurestiaApp()
        }

        composeRule.onNodeWithText("Aurestia").assertIsDisplayed()
    }

    @Test
    @Config(fontScale = 2.0f, qualifiers = "w320dp-h568dp")
    fun startScreenSurvivesLargeFontScale() {
        composeRule.setContent {
            AurestiaApp()
        }

        composeRule.onNodeWithText("Aurestia").assertIsDisplayed()
    }
}
