package dev.aurestia.feature.discover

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
class DiscoverTest {
    @get:Rule val ui = createAndroidComposeRule<ComponentActivity>()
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

    @Test fun stats_share_picture_contains_no_server_names() {
        val name = "Private device name"
        val ranked = listOf(Ranked(1, name, 2, 60000, 9))
        val stats = StatsReport(3, 120000, 1, 1, ranked, ranked, ranked, emptyList(), emptyList())
        assertEquals(ListeningTotals(3, 2, 1, 1), stats.totals())
        assertFalse(stats.totals().toString().contains(name))
    }

    @Test fun bookmarks() {
        core.answer = { QueryResult.Bookmarks(listOf(Bookmark(2, 3, 1000, null, "Chorus", "", 0))) }
        show(RouteKind.Bookmarks.route())
        tap("Chorus")
        assertEquals(Intent.Queue(QueueIntent.Play(PlayTarget.Tracks(listOf(3L)), Start.Bookmark(1000), null)),
            core.intents.single())
    }

    @Test fun save_at_current_playhead_and_refresh_when_write_finishes() {
        var marks = emptyList<Bookmark>()
        core.answer = { QueryResult.Bookmarks(marks) }
        core.playback.value = core.playback.value.copy(status = PlayStatus.Playing, atMonoMs = 0, positionMs = 900)
        core.now = 600
        show(RouteKind.Bookmarks.route())
        tap("Bookmark now")
        val add = (core.intents.single() as Intent.Library).value as LibraryIntent.AddBookmark
        assertEquals(1500, add.startMs)
        ui.runOnIdle {
            marks = listOf(Bookmark(7, add.track, add.startMs, null, "New marker", "", 0))
            core.library.value = core.library.value.copy(revision = core.library.value.revision + 1)
        }
        ui.onNodeWithText("New marker").assertIsDisplayed()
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
