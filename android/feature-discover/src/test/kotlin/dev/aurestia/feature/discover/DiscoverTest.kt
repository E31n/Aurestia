package dev.aurestia.feature.discover

import androidx.activity.ComponentActivity
import androidx.compose.runtime.mutableStateOf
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
import java.time.LocalDate
import java.util.Locale

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [36], qualifiers = "w412dp-h892dp")
class DiscoverTest {
    @get:Rule val ui = createAndroidComposeRule<ComponentActivity>()
    private val core = FakeCore()
    private val visits = mutableListOf<Route>()
    private val visible = mutableStateOf(true)
    private fun show(route: Route) {
        val registry = ScreenRegistry().also { registerDiscover(it) }
        ui.setContent { if (visible.value) AurestiaTheme(core.theme.value) { registry.Show(core, route, { visits.add(it) }, {}) } }
    }

    private fun tap(text: String) {
        ui.onNodeWithText(text).assertIsDisplayed().performClick()
        ui.waitForIdle()
    }

    private fun expect(target: PlayTarget) {
        assertEquals(Intent.Queue(QueueIntent.Play(target, Start.First, null)), core.intents.first())
    }

    @Test fun calendar_includes_silent_days_and_keeps_totals_across_year_boundaries() {
        val today = LocalDate.of(2026, 1, 3)
        val days = listOf(DayTotal(20251230, 60000), DayTotal(20260103, 120000))
        val week = calendarBars(days, StatsRange.Week, today, Locale.US)
        assertEquals(LocalDate.of(2025, 12, 28), week.start)
        assertEquals(listOf(0L, 0L, 60000L, 0L, 0L, 0L, 120000L), week.bars.map { it.ms })
        val year = calendarBars(days, StatsRange.Year, today, Locale.US)
        assertEquals(180000L, year.bars.sumOf { it.ms })
        assertEquals(listOf(60000L, 120000L), year.bars.takeLast(2).map { it.ms })
    }

    @Test fun daily_mix_uses_the_personal_mix_target() {
        core.answer = { QueryResult.Mixes(listOf(MixCard(MixKind.ForYou, null, emptyList(), 5))) }
        show(RouteKind.Mixes.route())
        tap("For you")
        expect(PlayTarget.Mix(MixKind.ForYou))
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

    @Test fun short_listens_count_toward_time_before_a_play_qualifies() {
        core.answer = { QueryResult.Stats(StatsReport(0, 42_000, 0, 0, emptyList(),
            emptyList(), emptyList(), emptyList(), emptyList())) }
        show(RouteKind.Stats.route())
        ui.onNodeWithText("<1 min").assertIsDisplayed()
    }

    @Test fun stats_share_picture_contains_no_server_names() {
        val name = "Private device name"
        val ranked = listOf(Ranked(1, name, 2, 60000, 9))
        val stats = StatsReport(3, 120000, 1, 1, ranked, ranked, ranked, emptyList(), emptyList())
        assertEquals(ListeningTotals(3, 120000, 1, 1), stats.totals())
        assertFalse(stats.totals().toString().contains(name))
    }

    @Test fun bookmarks() {
        core.answer = { QueryResult.Bookmarks(listOf(Bookmark(2, 3, 1000, null, "Chorus", "", 0))) }
        show(RouteKind.Bookmarks.route())
        tap("Chorus")
        assertEquals(Intent.Queue(QueueIntent.Play(PlayTarget.Tracks(listOf(3L)), Start.Bookmark(1000), null)),
            core.intents.single())
    }

    @Test fun range_waits_for_the_song_to_play_even_when_the_duration_is_known() {
        core.answer = { QueryResult.Bookmarks(listOf(Bookmark(2, 3, 1000, 4000, "Chorus", "", 0))) }
        show(RouteKind.Bookmarks.route())
        tap("Chorus")
        val loading = core.playback.value.copy(play = 2, track = core.tracks[2], status = PlayStatus.Loading)
        ui.runOnIdle { core.playback.value = loading }
        ui.waitForIdle()
        assertEquals(Intent.Queue(QueueIntent.Play(PlayTarget.Tracks(listOf(3L)), Start.Bookmark(1000), null)),
            core.intents.single())

        ui.runOnIdle { core.playback.value = loading.copy(status = PlayStatus.Playing) }
        ui.waitForIdle()
        assertEquals(Intent.Playback(PlaybackIntent.SetLoop(Span(1000, 4000))), core.intents.drop(1).single())
    }

    @Test fun leaving_bookmarks_during_loading_keeps_the_selected_loop() {
        core.answer = { QueryResult.Bookmarks(listOf(Bookmark(2, 3, 1000, 4000, "Chorus", "", 0))) }
        show(RouteKind.Bookmarks.route())
        tap("Chorus")
        ui.runOnIdle { visible.value = false }
        ui.onNodeWithText("Chorus").assertDoesNotExist()
        core.playback.value = core.playback.value.copy(play = 2, track = core.tracks[2], status = PlayStatus.Playing)
        assertEquals(Intent.Playback(PlaybackIntent.SetLoop(Span(1000, 4000))), core.intents.drop(1).single())
    }

    @Test fun range_does_not_follow_a_later_play_of_the_same_song() {
        core.answer = { QueryResult.Bookmarks(listOf(Bookmark(2, 3, 1000, 4000, "Chorus", "", 0))) }
        show(RouteKind.Bookmarks.route())
        tap("Chorus")
        val loading = core.playback.value.copy(play = 2, track = core.tracks[2], status = PlayStatus.Loading)
        ui.runOnIdle { core.playback.value = loading }
        ui.runOnIdle { core.playback.value = loading.copy(play = 3, status = PlayStatus.Playing) }
        ui.waitForIdle()
        assertEquals(1, core.intents.size)
    }

    @Test fun paused_song_can_resume_a_range_without_changing_play_id() {
        val paused = core.playback.value.copy(status = PlayStatus.Paused, loopRange = Span(1000, 4000))
        core.playback.value = paused
        core.answer = { QueryResult.Bookmarks(listOf(Bookmark(2, 1, 5000, 8000, "Bridge", "", 0))) }
        show(RouteKind.Bookmarks.route())
        tap("Bridge")
        assertEquals(listOf(
            Intent.Playback(PlaybackIntent.SetLoop(null)),
            Intent.Queue(QueueIntent.Play(PlayTarget.Tracks(listOf(1L)), Start.Bookmark(5000), null)),
        ), core.intents)
        ui.runOnIdle { core.playback.value = paused.copy(status = PlayStatus.Playing, loopRange = null) }
        ui.waitForIdle()
        assertEquals(Intent.Playback(PlaybackIntent.SetLoop(Span(5000, 8000))), core.intents.drop(2).single())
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
