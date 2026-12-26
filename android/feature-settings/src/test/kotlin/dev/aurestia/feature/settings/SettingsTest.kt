package dev.aurestia.feature.settings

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
class SettingsTest {
    @get:Rule val ui = createAndroidComposeRule<ComponentActivity>()
    private val core = FakeCore()
    private val visits = mutableListOf<Route>()
    private fun show(route: Route) {
        val registry = ScreenRegistry().also { registerSettings(it) }
        ui.setContent { AurestiaTheme(core.theme.value) { registry.Show(core, route, { visits.add(it) }, {}) } }
    }

    private fun tap(text: String) {
        ui.onNodeWithText(text).assertIsDisplayed().performClick()
        ui.waitForIdle()
    }

    @Test fun settings_reset() {
        val key = SettingKey.Ui("swipeQueue")
        core.settings.value = SettingsSlice(mapOf(key to kotlinx.serialization.json.JsonPrimitive(false)), emptyList())
        show(RouteKind.Settings.route(text = "gestures"))
        ui.onNodeWithText("Swipe right to queue").assertIsDisplayed()
        tap("Reset")
        assertEquals(Intent.Settings(SettingsIntent.Reset(key)), core.intents.single())
    }

    @Test fun onboarding() {
        show(RouteKind.Onboarding.route())
        ui.onNodeWithText("Where is your music?").assertIsDisplayed()
        tap("Set up later")
        assertEquals(RouteKind.Home.route(), visits.single())
    }

    @Test fun sources() {
        val config = folder("/Music")
        core.sources.value = SourcesSlice(listOf(SourceStatus(config, SourceState.Idle, 2, null, 1)), emptyList(), null)
        show(RouteKind.Sources.route())
        ui.onNodeWithText("Music").assertIsDisplayed()
        tap("Scan again")
        assertEquals(Intent.Source(SourceIntent.Rescan(config.id, false)), core.intents.single())
    }

    @Test fun add_plugin_after_connection_test() {
        val host = "catalog" + ".invalid"
        core.answer = { q ->
            assertTrue(q is Query.TestSource)
            QueryResult.SourceHealth(Health(0, "Local collection", null, 2, null))
        }
        show(RouteKind.Sources.route())
        tap("Add source")
        tap("Navidrome or Subsonic")
        tap("Plugin address")
        ui.onNodeWithText("Address").performTextInput(host)
        ui.mainClock.advanceTimeBy(800)
        ui.onNodeWithText("Save").performScrollTo().performClick()
        val added = (core.intents.single() as Intent.Source).value as SourceIntent.Add
        assertEquals(SourceKind.HttpPlugin, added.config.kind)
        assertEquals("https://$host", added.config.baseUrl)
        assertNull(added.secret)
    }

    @Test fun music_permission_denied() {
        show(RouteKind.Onboarding.route())
        tap("On this phone")
        tap("Allow music access")
        val activity = ui.activity
        ui.runOnIdle {
            val shadow = org.robolectric.Shadows.shadowOf(activity as android.app.Activity)
            val request = shadow.lastRequestedPermission
            activity.onRequestPermissionsResult(request.requestCode, request.requestedPermissions,
                intArrayOf(android.content.pm.PackageManager.PERMISSION_DENIED))
        }
        ui.onNodeWithText("Music access is off.", substring = true).assertIsDisplayed()
        ui.onNodeWithText("Choose a folder").assertIsDisplayed()
        ui.onNodeWithText("Import a folder").performScrollTo().assertIsDisplayed()
    }

    @Test fun connection_problems_are_named() {
        assertEquals(R.string.pref_certificate, problem(ErrorCode.Certificate("")))
        assertEquals(R.string.pref_wrong_password, problem(ErrorCode.Unauthorized))
        assertEquals(R.string.pref_bad_address, problem(ErrorCode.NotFound))
        assertEquals(R.string.pref_network, problem(ErrorCode.Offline))
    }

    @Test fun every_setting_key_appears_once() {
        val keys = sections.values.flatten().map { it.key }.filterNot { it.startsWith("ui.") }
        val ignored = setOf("dotted.name", "desktop.close_action", "downloads.folder", "discord.presence", "playback.dsp")
        val expected = SettingKey::class.java.declaredFields.filter { it.type == String::class.java &&
            java.lang.reflect.Modifier.isStatic(it.modifiers) }.map {
            it.isAccessible = true
            it.get(null) as String
        }.toSet() - ignored
        assertEquals(expected, keys.toSet())
        assertEquals(keys.size, keys.distinct().size)
    }

    @Test fun privacy_lists_every_service() {
        val services = sections.getValue(Section.Privacy).map { it.key }
        assertTrue(services.containsAll(listOf("lyrics.online", "covers.online", "scrobble.listenbrainz",
            "scrobble.lastfm", "art.zerochan_user", "lyrics.translate_service", "connect.relay")))
    }

    @Test fun about() {
        show(RouteKind.Settings.route(text = "about"))
        ui.onNodeWithText("Aurestia " + core.system.value.version).assertIsDisplayed()
        tap("Solar")
        ui.onNodeWithText("Cancel").assertExists()
    }
}
