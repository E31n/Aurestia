package dev.aurestia.feature.discover

import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.createComposeRule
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
@Config(sdk = [35])
class DiscoverTest {
    @get:Rule val ui = createComposeRule()
    private val core = FakeCore()
    private val visits = mutableListOf<Route>()
    private fun show(route: Route) {
        val registry = ScreenRegistry().also { registerDiscover(it) }
        ui.setContent { AurestiaTheme(core.theme.value) { registry.Show(core, route, { visits.add(it) }, {}) } }
    }

    private fun tap(text: String) {
        ui.onNodeWithText(text).assertIsDisplayed().performClick()
        ui.waitForIdle()
    }

    private fun expect(target: PlayTarget) {
        assertEquals(Intent.Queue(QueueIntent.Play(target, Start.First, null)), core.intents.first())
    }

    @Test fun mixes() {
        core.answer = { QueryResult.Mixes(listOf(MixCard(MixKind.MostPlayed, null, emptyList(), 3))) }
        show(RouteKind.Mixes.route())
        tap("Most played")
        expect(PlayTarget.Mix(MixKind.MostPlayed))
    }

    @Test fun recent() {
        show(RouteKind.Recent.route())
        tap(core.tracks.first().title)
        expect(PlayTarget.Tracks(listOf(1L)))
    }

    @Test fun statistics() {
        val ranked = Ranked(1, "Top recording", 3, 60000, null)
        core.answer = { QueryResult.Stats(StatsReport(3, 60000, 1, 1, listOf(ranked),
            emptyList(), emptyList(), emptyList(), emptyList())) }
        show(RouteKind.Stats.route())
        tap("Top recording")
        expect(PlayTarget.Tracks(listOf(1L)))
    }

    @Test fun bookmarks() {
        core.answer = { QueryResult.Bookmarks(listOf(Bookmark(2, 3, 1000, null, "Chorus", "", 0))) }
        show(RouteKind.Bookmarks.route())
        tap("Chorus")
        expect(PlayTarget.Tracks(listOf(3L)))
    }

    @Test fun empty_states() {
        show(RouteKind.Mixes.route())
        tap("Find music")
        assertEquals(RouteKind.Search.route(), visits.single())
    }

    @Test fun recover_from_error() {
        core.answer = { error("offline") }
        show(RouteKind.Recent.route())
        core.answer = { QueryResult.Recent(listOf(RecentItem(0, null, core.tracks.first()))) }
        tap("Try again")
        ui.onNodeWithText(core.tracks.first().title).assertIsDisplayed()
    }
}
