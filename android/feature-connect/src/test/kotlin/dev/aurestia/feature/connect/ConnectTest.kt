package dev.aurestia.feature.connect

import androidx.activity.ComponentActivity
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import dev.aurestia.bridge.*
import dev.aurestia.design.*
import dev.aurestia.testing.FakeCore
import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [36], qualifiers = "w412dp-h892dp")
class ConnectTest {
    @get:Rule val ui = createAndroidComposeRule<ComponentActivity>()
    private val core = FakeCore()
    private val visits = mutableListOf<Route>()
    private fun show(route: Route) {
        val registry = ScreenRegistry().also { registerConnect(it) }
        ui.setContent { AurestiaTheme(core.theme.value) { registry.Show(core, route, { visits.add(it) }, {}) } }
    }

    private fun tap(text: String) {
        ui.onNodeWithText(text).assertIsDisplayed().performClick()
        ui.waitForIdle()
    }

    @Test fun take_over_from_the_desktop() {
        val pc = PeerDevice("pc", "Study", DeviceKind.Desktop, true, core.tracks.first().title)
        core.connect.value = ConnectSlice(LinkState.Online, listOf(pc), null, null, null)
        show(RouteKind.Connect.route())
        ui.onNodeWithText("Study").assertIsDisplayed()
        tap("Play here")
        assertEquals(Intent.Connect(ConnectIntent.MoveHere(pc.id)), core.intents.single())
    }

    @Test fun no_devices() {
        show(RouteKind.Connect.route())
        tap("Create pairing link")
        assertEquals(Intent.Connect(ConnectIntent.MakePairLink), core.intents.single())
    }
}
