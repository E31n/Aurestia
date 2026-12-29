package dev.aurestia.aurestia

import android.graphics.Bitmap
import androidx.compose.ui.graphics.asAndroidBitmap
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import dev.aurestia.bridge.*
import dev.aurestia.design.route
import org.junit.Assume.assumeTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.io.File

/** Draws the real pages for looking at them. Runs only with `AU_PICTURES=<folder>`. */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [36], qualifiers = "w412dp-h915dp-xhdpi", application = TestApp::class)
class PicturesTest {
    @get:Rule val ui = createAndroidComposeRule<MainActivity>()
    private val core get() = (ui.activity.application as TestApp).client
    private var request = 100L

    private fun take(name: String) {
        ui.waitForIdle()
        val folder = File(System.getenv("AU_PICTURES")!!).apply { mkdirs() }
        val image = ui.onAllNodes(isRoot()).onFirst().captureToImage().asAndroidBitmap()
        File(folder, "$name.png").outputStream().use { image.compress(Bitmap.CompressFormat.PNG, 100, it) }
    }

    private fun page(kind: RouteKind, name: String = kind.name.lowercase()) {
        core.requests.value = listOf(Waiting(request++, UiRequest.Open(kind.route())))
        take(name)
    }

    @Test fun pages() {
        assumeTrue(System.getenv("AU_PICTURES") != null)
        take("lobby")
        ui.onNodeWithText("Library").performClick()
        take("library")
        ui.onNodeWithText("Search").performClick()
        take("search")
        ui.onNodeWithText("Tools").performClick()
        take("tools")
        page(RouteKind.Tracks)
        page(RouteKind.Sources)
        page(RouteKind.Settings)
        page(RouteKind.Player)
        page(RouteKind.Queue)
        page(RouteKind.Lyrics)
    }
}
