package dev.aurestia.feature.settings

import android.app.Activity
import android.content.Intent as AndroidIntent
import androidx.activity.ComponentActivity
import androidx.activity.compose.LocalActivityResultRegistryOwner
import androidx.activity.result.ActivityResultRegistry
import androidx.activity.result.ActivityResultRegistryOwner
import androidx.activity.result.contract.ActivityResultContract
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.core.app.ActivityOptionsCompat
import dev.aurestia.bridge.*
import dev.aurestia.design.*
import dev.aurestia.testing.FakeCore
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.async
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.yield
import kotlinx.serialization.json.Json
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

    @Test @Config(qualifiers = "w480dp-h196dp-land")
    fun search_stays_editable_with_little_height() {
        show(RouteKind.Settings.route())
        val input = ui.onNode(hasSetTextAction())
        input.performTextInput("gest")
        input.assertIsDisplayed().assertTextContains("gest").performImeAction()
        input.assertIsNotFocused()
        tap("Gestures")
        ui.onNodeWithText("Swipe right to queue").assertIsDisplayed()
    }

    @Test fun appearance_controls_the_whole_player_palette() {
        show(RouteKind.Settings.route())
        ui.onNodeWithText("Appearance").performScrollTo().performClick()
        ui.onNode(hasText("Use gradients") and isToggleable()).performScrollTo().assertIsOn()
        ui.onNodeWithText("Vibrant").performScrollTo().performClick()
        tap("Expressive")
        val saved = (core.intents.last() as Intent.Settings).value as SettingsIntent.Set
        assertEquals(SettingKey.Ui("appearance.colorStyle"), saved.key)
        assertEquals("\"expressive\"", saved.value.toString())
        val prefs = core.settings.value.copy(values = mapOf(
            saved.key to saved.value,
            SettingKey.Ui("visualizer.gradient") to Json.parseToJsonElement("false"),
        ))
        assertEquals(MusicColorStyle.Expressive, prefs.musicColorStyle())
        val palette = Palette(core.theme.value.tokens, prefs.musicColorStyle(), prefs.useGradients())
        assertEquals(palette.viz1, palette.viz3)
        assertNotEquals(Palette(core.theme.value.tokens).accent, palette.accent)
    }

    private fun checkSourceSwitch(route: Route) {
        val config = server(SourceKind.Subsonic, "Tunes", "music" + ".invalid", "listener", null)!!.copy(id = 44)
        core.sources.value = SourcesSlice(listOf(SourceStatus(config, SourceState.Idle, 0, null, 1)), emptyList(), null)
        show(route)
        ui.onNode(hasScrollToIndexAction()).performScrollToNode(hasText(config.name))
        ui.onNode(hasText(config.name) and isToggleable()).assertIsOn().performClick()
        assertEquals(Intent.Source(SourceIntent.SetEnabled(config.id, false)), core.intents.single())
    }

    @Test fun privacy_labels_the_source_switch() = checkSourceSwitch(RouteKind.Settings.route(text = "Privacy"))

    @Test fun sources_labels_the_source_switch() = checkSourceSwitch(RouteKind.Sources.route())

    @Test fun restore_search_leads_to_both_storage_actions() {
        show(RouteKind.Settings.route())
        val input = ui.onNode(hasSetTextAction())
        input.performTextInput("restore")
        input.performImeAction()
        tap("Downloads and storage")
        ui.onNodeWithText("Back up to JSON").performScrollTo().assertIsEnabled()
        ui.onNodeWithText("Restore from JSON").performScrollTo().assertIsEnabled()
        assertTrue(core.intents.isEmpty())
    }

    @Test fun cancelling_either_document_picker_leaves_both_actions_available() {
        val requests = mutableListOf<AndroidIntent>()
        val owner = object : ActivityResultRegistryOwner {
            override val activityResultRegistry = object : ActivityResultRegistry() {
                override fun <I, O> onLaunch(
                    requestCode: Int,
                    contract: ActivityResultContract<I, O>,
                    input: I,
                    options: ActivityOptionsCompat?,
                ) {
                    requests += contract.createIntent(ui.activity, input)
                    dispatchResult(requestCode, Activity.RESULT_CANCELED, null)
                }
            }
        }
        var queried = false
        core.answer = { queried = true; error("Picker cancelled") }
        ui.setContent {
            CompositionLocalProvider(LocalActivityResultRegistryOwner provides owner) {
                AurestiaTheme(core.theme.value) { BackupControls(rememberBackupActions(core)) }
            }
        }
        tap("Back up to JSON")
        tap("Restore from JSON")
        assertEquals(AndroidIntent.ACTION_CREATE_DOCUMENT, requests[0].action)
        assertEquals("application/json", requests[0].type)
        assertEquals(AndroidIntent.ACTION_OPEN_DOCUMENT, requests[1].action)
        assertTrue("application/json" in requests[1].getStringArrayExtra(AndroidIntent.EXTRA_MIME_TYPES).orEmpty())
        ui.onNodeWithText("Back up to JSON").assertIsEnabled()
        ui.onNodeWithText("Restore from JSON").assertIsEnabled()
        assertFalse(queried)
        assertTrue(core.intents.isEmpty())
    }

    @Test fun restore_dialog_shows_the_changes_and_allows_cancel_before_confirmation() {
        val summary = RestorePreview(settings = 3, sources = listOf("Studio"), skipped = 2)
        var cancelled = false
        var confirmed = false
        ui.setContent {
            AurestiaTheme(core.theme.value) {
                RestoreConfirmation(summary, onDismiss = { cancelled = true }, onConfirm = { confirmed = true })
            }
        }
        ui.onNodeWithText("Settings to apply · 3").assertExists()
        ui.onNodeWithText("Sources to add · 1").assertExists()
        ui.onNodeWithText("Sources skipped · 2").assertExists()
        ui.onNodeWithText("Studio").assertExists()
        tap("Cancel")
        assertTrue(cancelled)
        assertFalse(confirmed)
        tap("Restore")
        assertTrue(confirmed)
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
        val config = SourceConfig(4, SourceKind.Local, "Music", true, 0, null, null, kotlinx.serialization.json.JsonNull)
        core.sources.value = SourcesSlice(listOf(SourceStatus(config, SourceState.Idle, 2, null, 1)), emptyList(), null)
        show(RouteKind.Sources.route())
        ui.onNodeWithText("Music").assertIsDisplayed()
        tap("Scan again")
        assertEquals(Intent.Source(SourceIntent.Rescan(config.id, false)), core.intents.single())
    }

    @Test fun library_picker_applies_only_visible_ids_without_replacing_credentials() {
        val config = server(SourceKind.Subsonic, "Music", "music.invalid", "listener", null)!!.copy(
            id = 7,
            options = Json.parseToJsonElement("""{"apiKey":true,"libraryIds":["gone"]}"""),
        )
        core.sources.value = SourcesSlice(listOf(SourceStatus(config, SourceState.Idle, 1, null, 1)), emptyList(), null)
        val queries = mutableListOf<Query>()
        core.answer = { query ->
            queries += query
            QueryResult.SourceLibraries(listOf(listOf("01", "Studio"), listOf("02", "Concerts")))
        }
        show(RouteKind.Sources.route())
        tap("Edit")
        ui.onNodeWithText("Choose libraries").performScrollTo().assertIsDisplayed()
        assertTrue(queries.isEmpty())
        tap("Choose libraries")
        assertEquals(listOf(Query.SourceLibraries(7)), queries)
        ui.onNodeWithText("Some saved libraries", substring = true).assertExists()
        ui.onNodeWithText("Apply").assertIsNotEnabled()
        tap("Studio")
        tap("Cancel")
        assertTrue(core.intents.isEmpty())
        tap("Choose libraries")
        ui.onNodeWithText("Apply").assertIsNotEnabled()
        tap("Concerts")
        tap("Apply")
        val expected = config.copy(options = Json.parseToJsonElement("""{"apiKey":true,"libraryIds":["02"]}"""))
        assertEquals(Intent.Source(SourceIntent.Update(expected, null)), core.intents.single())
        core.sources.value = SourcesSlice(listOf(SourceStatus(expected, SourceState.Idle, 1, null, 1)), emptyList(), null)
        ui.onNodeWithText("Saving source…").assertDoesNotExist()
    }

    @Test fun library_picker_can_clear_a_filter_even_when_discovery_fails() {
        val config = server(SourceKind.Jellyfin, "Music", "music.invalid", "listener", null)!!.copy(
            id = 9,
            options = Json.parseToJsonElement("""{"userId":"u","libraryIds":["old"]}"""),
        )
        core.sources.value = SourcesSlice(listOf(SourceStatus(config, SourceState.Idle, 1, null, 1)), emptyList(), null)
        core.answer = { error("unavailable") }
        show(RouteKind.Sources.route())
        tap("Edit")
        ui.onNodeWithText("Choose libraries").performScrollTo().performClick()
        ui.onNodeWithText("Could not load music libraries.").assertIsDisplayed()
        core.answer = { QueryResult.SourceLibraries(emptyList()) }
        tap("Try again")
        ui.onNodeWithText("This server returned no music libraries.").assertIsDisplayed()
        tap("Use all libraries")
        val expected = config.copy(options = Json.parseToJsonElement("""{"userId":"u"}"""))
        assertEquals(Intent.Source(SourceIntent.Update(expected, null)), core.intents.single())
    }

    @Test fun library_save_waits_for_selection_and_rejects_a_stale_editor() = runTest {
        val config = server(SourceKind.Jellyfin, "Music", "music.invalid", "listener", null)!!.copy(
            id = 9,
            options = Json.parseToJsonElement("""{"userId":"u"}"""),
        )
        val available = setOf("a", "b")
        assertNull(config.selectLibraries(available, setOf("gone")))
        val filtered = config.selectLibraries(available, setOf("b"))!!
        assertEquals(config, filtered.selectLibraries(available, available))
        fun publish(source: SourceConfig, count: Int) {
            core.sources.value = SourcesSlice(listOf(SourceStatus(source, SourceState.Idle, count, null, 1)), emptyList(), null)
        }
        publish(config, 1)
        val saving = async(start = CoroutineStart.UNDISPATCHED) { core.saveSource(filtered, null, config) }
        publish(config, 2)
        yield()
        assertFalse(saving.isCompleted)
        publish(filtered, 2)
        assertTrue(saving.await())
        assertFalse(core.saveSource(config, null, config))
        assertEquals(1, core.intents.size)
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
        ui.onNodeWithText("Test connection").performScrollTo().performClick()
        ui.onNodeWithText("Save").performScrollTo().performClick()
        val added = (core.intents.single() as Intent.Source).value as SourceIntent.Add
        assertEquals(SourceKind.HttpPlugin, added.config.kind)
        assertEquals("https://$host", added.config.baseUrl)
        assertNull(added.secret)
        ui.onNodeWithText("Saving source…").assertExists()
        core.sources.value = SourcesSlice(listOf(SourceStatus(added.config.copy(id = 22), SourceState.Idle, 0, null, 1)),
            emptyList(), null)
        ui.onNodeWithText("Saving source…").assertDoesNotExist()
        ui.onNodeWithText("Local collection").assertExists()
    }

    @Test fun only_an_explicit_test_sends_the_current_password() {
        val tested = mutableListOf<Secret?>()
        core.answer = { query ->
            tested += (query as Query.TestSource).secret
            QueryResult.SourceHealth(Health(0, "Music", null, 2, null))
        }
        show(RouteKind.Onboarding.route())
        tap("On my server")
        ui.onNodeWithText("Address").performTextInput("music" + ".invalid")
        ui.onNodeWithText("Username").performTextInput("listener")
        ui.onNodeWithText("Password").performTextInput("part")
        ui.mainClock.advanceTimeBy(1500)
        assertTrue(tested.isEmpty())
        ui.onNodeWithText("Password").performTextInput("two")
        ui.onNodeWithText("Test connection").performScrollTo().performClick()
        ui.onNodeWithText("Save").assertExists()
        assertEquals(listOf(Secret("parttwo")), tested)
        ui.onNodeWithText("Password").performTextReplacement("changed")
        ui.mainClock.advanceTimeBy(1500)
        ui.onNodeWithText("Save").assertDoesNotExist()
        assertEquals(1, tested.size)
    }

    @Test fun unchanged_disabled_server_waits_for_credential_commit() = runTest {
        val saved = server(SourceKind.Jellyfin, "Music", "music.invalid", "listener", null)!!.copy(id = 7, enabled = false)
        core.sources.value = SourcesSlice(listOf(SourceStatus(saved, SourceState.Idle, 0, null, 1)), emptyList(), null)
        fun ack(sequence: Long, id: String) = Waiting(sequence,
            Notice(NoticeLevel.Success, "sources.credentials-saved", mapOf("id" to id), null))
        core.notices.value = listOf(ack(1, "7"))
        val saving = async(start = CoroutineStart.UNDISPATCHED) { core.saveSource(saved, Secret("updated")) }
        core.notices.value = listOf(ack(2, "9"))
        yield()
        assertFalse(saving.isCompleted)
        core.notices.value = listOf(ack(3, "7"))
        assertTrue(saving.await())
    }

    @Test fun editing_waits_for_the_correct_source_and_times_out_on_rejection() = runTest {
        val saved = server(SourceKind.Jellyfin, "First", "music" + ".invalid", "user", null)!!.copy(id = 5)
        val edited = saved.copy(name = "Updated")
        fun row(config: SourceConfig) = SourceStatus(config, SourceState.Idle, 0, null, 1)
        core.sources.value = SourcesSlice(listOf(row(saved)), emptyList(), null)
        val pending = async(start = CoroutineStart.UNDISPATCHED) { core.saveSource(edited, null) }
        assertEquals(Intent.Source(SourceIntent.Update(edited, null)), core.intents.single())
        core.sources.value = SourcesSlice(listOf(row(saved), row(edited.copy(id = 9))), emptyList(), null)
        yield()
        assertFalse(pending.isCompleted)
        core.sources.value = SourcesSlice(listOf(row(edited)), emptyList(), null)
        assertTrue(pending.await())
        assertFalse(core.saveSource(saved, null))
    }

    @Test fun restored_edit_targets_the_original_source_and_drops_the_secret() {
        val config = server(SourceKind.Subsonic, "Tunes", "music" + ".invalid", "listener", null)!!.copy(id = 44)
        core.sources.value = SourcesSlice(listOf(SourceStatus(config, SourceState.Idle, 0, null, 1)), emptyList(), null)
        val visible = androidx.compose.runtime.mutableStateOf(true)
        ui.setContent {
            AurestiaTheme(core.theme.value) {
                val holder = androidx.compose.runtime.saveable.rememberSaveableStateHolder()
                if (visible.value) holder.SaveableStateProvider("sources") { Sources(core) {} }
            }
        }
        tap("Edit")
        ui.onNodeWithText("Password").performTextInput("unsaved")
        ui.runOnIdle { visible.value = false }
        ui.waitForIdle()
        ui.runOnIdle { visible.value = true }
        ui.onNodeWithText("Edit").assertExists()
        ui.onNodeWithText("On this phone").assertDoesNotExist()
        core.answer = { q ->
            assertEquals(Query.TestSource(config, null), q)
            QueryResult.SourceHealth(Health(0, "Tunes", null, 2, null))
        }
        ui.onNodeWithText("Test connection").performScrollTo().performClick()
        ui.onNodeWithText("Save").assertExists()
        core.sources.value = SourcesSlice(emptyList(), emptyList(), null)
        ui.onNodeWithText("This source is unavailable.", substring = true).assertExists()
        ui.onNodeWithText("Save").assertDoesNotExist()
    }

    @Test fun phone_setup_offers_in_place_audio_and_separate_file_import() {
        show(RouteKind.Onboarding.route())
        tap("On this phone")
        ui.onNodeWithText("All device audio").assertIsDisplayed()
        ui.onNodeWithText("Choose one folder").performScrollTo().assertIsDisplayed()
        ui.onNodeWithText("Choose multiple folders").performScrollTo().assertIsDisplayed()
        ui.onNodeWithText("private copies", substring = true).performScrollTo().assertIsDisplayed()
        ui.onNodeWithText("Import files").performScrollTo().performClick()
        val intent = org.robolectric.Shadows.shadowOf(ui.activity as android.app.Activity).nextStartedActivity
        assertEquals(android.content.Intent.ACTION_OPEN_DOCUMENT, intent.action)
        assertTrue(intent.getBooleanExtra(android.content.Intent.EXTRA_ALLOW_MULTIPLE, false))
    }

    @Test fun import_problems_are_actionable() {
        assertEquals(R.string.pref_copy_permission, importError(SecurityException()))
        assertEquals(R.string.pref_copy_storage, importError(MusicImportException(ImportProblem.Storage)))
        assertEquals(R.string.pref_copy_source, importError(MusicImportException(ImportProblem.Source)))
        assertEquals(R.string.pref_copy_limit, importError(MusicImportException(ImportProblem.Limit)))
    }

    @Test fun connection_problems_are_named() {
        assertEquals(R.string.pref_certificate, problem(ErrorCode.Certificate("")))
        assertEquals(R.string.pref_wrong_password, problem(ErrorCode.Unauthorized))
        assertEquals(R.string.pref_bad_address, problem(ErrorCode.NotFound))
        assertEquals(R.string.pref_network, problem(ErrorCode.Offline))
    }

    @Test fun every_setting_key_appears_once() {
        val keys = sections.values.flatten().map { it.key }.filterNot { it.startsWith("ui.") }
        // The Android sink has no automatic mix transition. Do not present a no-op switch.
        val ignored = setOf("playback.automix", "dotted.name", "desktop.close_action", "downloads.folder", "discord.presence", "playback.dsp")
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
