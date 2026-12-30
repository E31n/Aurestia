package dev.aurestia.feature.sound

import androidx.activity.ComponentActivity
import androidx.compose.ui.semantics.SemanticsActions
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
class SoundTest {
    @get:Rule val ui = createAndroidComposeRule<ComponentActivity>()
    private val core = FakeCore()
    private val visits = mutableListOf<Route>()
    private fun show(route: Route) {
        val registry = ScreenRegistry().also { registerSound(it) }
        ui.setContent { AurestiaTheme(core.theme.value) { registry.Show(core, route, { visits.add(it) }, {}) } }
    }

    private fun tap(text: String) {
        ui.onNodeWithText(text).assertIsDisplayed().performClick()
        ui.waitForIdle()
    }

    @Test fun selecting_an_imported_band_changes_only_that_band_in_the_original_order() {
        val high = EqBand(EqShape.HighShelf, 8000f, 2f, .7f, true)
        val low = EqBand(EqShape.LowShelf, 125f, 1f, .9f, false)
        val curve = EqCurve(-3f, listOf(high, low))
        core.playback.value = core.playback.value.copy(dsp = core.playback.value.dsp.copy(eq = curve))
        show(RouteKind.Sound.route())
        tap("8k")
        ui.onNodeWithContentDescription("8000 Hz").performSemanticsAction(SemanticsActions.SetProgress) { it(4f) }
        assertEquals(Intent.Playback(PlaybackIntent.SetEq(curve.copy(bands = listOf(high.copy(gainDb = 4f), low)))),
            core.intents.last())
    }

    @Test fun preset_changes_all_ten_bands() {
        val curve = flat.copy(preampDb = -2f)
        core.sound.value = SoundSlice(listOf(EqProfile(1, "Warm", EqOrigin.Builtin, curve)), emptyList(), null)
        show(RouteKind.Sound.route())
        tap("Warm")
        assertEquals(Intent.Playback(PlaybackIntent.SetEq(curve)), core.intents.single())
    }

    @Test fun ambient_adds_a_layer() {
        show(RouteKind.Ambient.route())
        tap("Rain")
        assertEquals(Intent.Playback(PlaybackIntent.SetAmbient(listOf(AmbientLayer("rain", .25f)))), core.intents.single())
    }
}
