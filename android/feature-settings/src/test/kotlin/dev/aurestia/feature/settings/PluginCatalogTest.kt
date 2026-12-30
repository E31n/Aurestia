package dev.aurestia.feature.settings

import androidx.activity.ComponentActivity
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import dev.aurestia.bridge.*
import dev.aurestia.design.AurestiaTheme
import dev.aurestia.testing.FakeCore
import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [36], qualifiers = "w412dp-h892dp")
class PluginCatalogTest {
    @get:Rule val ui = createAndroidComposeRule<ComponentActivity>()
    private val core = FakeCore()
    private val repo = "E31n/Aurestia-Plugins"
    private val plugin = CatalogPlugin(
        id = "mix", title = "Studio mix", version = "1.2", description = "Find a mix", author = "Studio",
        asset = "mix.zip", sha256 = "asset-hash", hosts = listOf("mix.example"),
    )

    private fun scrollTo(text: String) {
        ui.onNode(SemanticsMatcher.keyIsDefined(SemanticsActions.ScrollToIndex)).performScrollToNode(hasText(text))
    }

    private fun browse() {
        val requests = mutableListOf<Query>()
        core.answer = {
            requests += it
            QueryResult.PluginCatalog(
                PluginCatalog(repository = repo, version = "v2", digest = "catalog-hash", plugins = listOf(plugin)),
            )
        }
        ui.setContent { AurestiaTheme(core.theme.value) { Settings(core, "plugins", {}, {}) } }
        scrollTo("Browse official plugins")
        assertTrue(requests.isEmpty())
        ui.onNodeWithText("Browse official plugins").performClick()
        ui.waitForIdle()
        assertEquals(listOf(Query.PluginCatalog(repo)), requests)
        scrollTo(plugin.title)
    }

    @Test fun review_can_be_cancelled_and_only_confirmation_installs_the_reviewed_digest() {
        browse()
        val toggle = ui.onNode(hasText(plugin.title) and isToggleable())
        toggle.assertIsOff().assertTextContains(plugin.description)
            .assertTextContains("Version 1.2 · by Studio").assertTextContains("Network access · mix.example")
            .performClick()
        ui.onNodeWithText("mix.example").assertExists()
        ui.onNodeWithText("Cancel").performClick()
        assertTrue(core.intents.none { it is Intent.Source })
        toggle.assertIsOff().performClick()
        ui.onNodeWithText("Install and enable").performClick()
        ui.waitForIdle()
        val install = PluginChange.Install(repository = repo, id = plugin.id, digest = "catalog-hash")
        assertEquals(listOf(Intent.Source(SourceIntent.Plugin(install))), core.intents.filterIsInstance<Intent.Source>())

        val progress = PluginInstall(repository = repo, id = plugin.id, busy = true, error = null)
        core.sources.value = core.sources.value.copy(pluginInstall = progress)
        toggle.assertIsNotEnabled()
        ui.onNodeWithText("Installing and enabling…").assertExists()
        core.sources.value = core.sources.value.copy(pluginInstall = progress.copy(busy = false, error = "offline"))
        toggle.assertIsEnabled()
        scrollTo("Try again")
        ui.onNodeWithText("Try again").performClick()
        ui.onNodeWithText("Install and enable").assertExists()
    }

    @Test fun an_id_installed_during_review_has_only_its_existing_controls() {
        browse()
        ui.onNode(hasText(plugin.title) and isToggleable()).performClick()
        ui.onNodeWithText("Install and enable").assertExists()
        val installed = PluginStatus(
            id = plugin.id, name = "Other mix", description = "", version = "1", author = "Other",
            icon = "", on = false, state = PluginState.Off, page = null, reaches = null, options = emptyList(),
        )
        core.sources.value = core.sources.value.copy(plugins = listOf(installed))
        ui.onNodeWithText("Install and enable").assertDoesNotExist()
        ui.onNode(hasText(plugin.title) and isToggleable()).assertDoesNotExist()
        ui.onNodeWithText("Use the installed plugin controls", substring = true).assertExists()
        scrollTo(installed.name)
        ui.onNode(hasText(installed.name) and isToggleable()).assertIsOff()
        assertTrue(core.intents.none { it is Intent.Source })
    }
}
