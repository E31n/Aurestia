package dev.aurestia.feature.library

import androidx.activity.ComponentActivity
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.*
import androidx.compose.ui.unit.dp
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import dev.aurestia.bridge.*
import dev.aurestia.design.*
import dev.aurestia.testing.FakeCore
import kotlinx.coroutines.CompletableDeferred
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [36], qualifiers = "w412dp-h892dp")
class LibraryTest {
    @get:Rule val ui = createAndroidComposeRule<ComponentActivity>()
    private val core = FakeCore()
    private val visits = mutableListOf<Route>()
    private fun show(route: Route, back: () -> Unit = {}) {
        val registry = ScreenRegistry().also { registerLibrary(it) }
        ui.setContent { AurestiaTheme(core.theme.value) { registry.Show(core, route, { visits.add(it) }, back) } }
    }

    private fun tap(text: String) {
        ui.onNodeWithText(text).assertIsDisplayed().performClick()
        ui.waitForIdle()
    }

    private val song get() = core.tracks.first()
    private fun expectPlay(target: PlayTarget, start: Start = Start.First, shuffle: ShuffleMode? = null) {
        assertEquals(Intent.Queue(QueueIntent.Play(target, start, shuffle)), core.intents.last())
    }

    @Test fun library() {
        show(RouteKind.Tracks.route(text = "library"))
        ui.onNodeWithText("Songs").assertIsDisplayed()
        tap("Albums")
        assertEquals(RouteKind.Albums.route(), visits.single())
    }

    @Test fun library_links_directly_to_playlists_and_liked_songs() {
        show(RouteKind.Tracks.route(text = "library"))
        tap("Playlists")
        tap("Liked songs")
        assertEquals(listOf(RouteKind.Playlists.route(), RouteKind.Playlist.route()), visits)
    }

    @Test fun songs() {
        show(RouteKind.Tracks.route())
        tap(song.title)
        expectPlay(PlayTarget.List(TrackFilter.All, TrackSort(TrackSortKey.Title, false)), Start.Song(song.id))
    }

    @Test fun song_menu_targets_the_named_track_without_playing_it() {
        show(RouteKind.Tracks.route())
        val track = core.tracks[1]
        ui.onNodeWithContentDescription("More actions for ${track.title} by ${track.artists.first().name}")
            .assertTouchWidthIsEqualTo(48.dp).assertTouchHeightIsEqualTo(48.dp)
            .performTouchInput { click() }
        tap("Play next")
        assertEquals(Intent.Queue(QueueIntent.PlayNext(track.target())), core.intents.single())
    }

    @Test
    @Config(fontScale = 2f, qualifiers = "w360dp-h800dp")
    fun large_text_keeps_the_duration_outside_the_song_menu_button() {
        show(RouteKind.Tracks.route())
        val time = ui.onNodeWithText("3:20", useUnmergedTree = true).assertIsDisplayed().getUnclippedBoundsInRoot()
        val more = ui.onNodeWithContentDescription("More actions for ${song.title} by ${song.artists.first().name}")
        assertTrue(time.right <= more.assertTouchWidthIsEqualTo(48.dp).getUnclippedBoundsInRoot().left)
        more.performClick()
        ui.onNodeWithText("Play next").assertIsDisplayed()
        ui.onNodeWithText("Download").assertIsDisplayed()
    }

    @Test fun albums() {
        show(RouteKind.Albums.route())
        tap(song.album!!.title)
        assertEquals(RouteKind.Album.route(1), visits.single())
    }

    @Test fun album() {
        show(RouteKind.Album.route(1))
        tap(song.title)
        expectPlay(PlayTarget.Album(1), Start.Song(song.id))
    }

    @Test fun artists() {
        show(RouteKind.Artists.route())
        tap(song.artists.first().name)
        assertEquals(RouteKind.Artist.route(1), visits.single())
    }

    @Test fun biography_is_requested_only_on_tap_and_shown_as_plain_text() {
        val answer = core.answer
        val requests = mutableListOf<Query>()
        val bio = "One <b>band</b> & two records"
        core.answer = { query ->
            if (query is Query.ArtistBio) {
                requests += query
                QueryResult.ArtistBio(bio)
            } else answer(query)
        }
        show(RouteKind.Artist.route(1))
        ui.onNodeWithText("Artist biography").assertIsDisplayed()
        assertTrue(requests.isEmpty())
        tap("Artist biography")
        ui.onNodeWithText(bio).assertIsDisplayed()
        core.library.value = core.library.value.copy(revision = 2)
        ui.waitForIdle()
        assertEquals(listOf(Query.ArtistBio(1)), requests)
        tap("Close")
        ui.onNodeWithText(bio).assertDoesNotExist()
    }

    @Test fun biography_failure_can_retry_and_an_absent_biography_does_not_block_playback() {
        val answer = core.answer
        var fail = true
        core.answer = { query ->
            if (query is Query.ArtistBio) {
                if (fail) error("unavailable")
                QueryResult.ArtistBio(null)
            } else answer(query)
        }
        show(RouteKind.Artist.route(1))
        tap("Artist biography")
        ui.onNodeWithText("Could not load the biography.").assertIsDisplayed()
        fail = false
        tap("Try again")
        ui.onNodeWithText("No biography is available.").assertIsDisplayed()
        tap("Close")
        ui.onNodeWithContentDescription("Play").performClick()
        expectPlay(PlayTarget.Artist(1), shuffle = ShuffleMode.Off)
    }

    @Test fun artist() {
        show(RouteKind.Artist.route(1))
        ui.onAllNodesWithText(song.artists.first().name).onFirst().assertIsDisplayed()
        ui.onNodeWithContentDescription("Play").performClick()
        expectPlay(PlayTarget.Artist(1), shuffle = ShuffleMode.Off)
    }

    @Test fun liked_songs() {
        show(RouteKind.Playlist.route())
        tap(song.title)
        expectPlay(PlayTarget.Liked, Start.Song(song.id))
    }

    private fun playlists() {
        val list = Playlist(8, "Evening", PlaylistKind.Manual, 3, 1000, null, null, SyncState.LocalOnly, 0, null)
        core.answer = { query ->
            if (query == Query.Playlists) QueryResult.Playlists(listOf(list))
            else QueryResult.Tracks(TrackPage(core.tracks, 3, 0))
        }
    }

    @Test fun playlist_index() {
        playlists()
        show(RouteKind.Playlists.route())
        ui.onNodeWithText("Evening").assertIsDisplayed()
        ui.onNodeWithContentDescription("Play").performClick()
        expectPlay(PlayTarget.Playlist(8), shuffle = ShuffleMode.Off)
    }

    @Test fun playlist() {
        playlists()
        show(RouteKind.Playlist.route(8))
        tap(song.title)
        expectPlay(PlayTarget.Playlist(8), Start.Place(0))
    }

    @Test fun folders() {
        val config = SourceConfig(1, SourceKind.Local, "Music", true, 0, null, null, kotlinx.serialization.json.JsonNull)
        core.sources.value = SourcesSlice(listOf(SourceStatus(config, SourceState.Idle, 3, null, 1)), emptyList(), null)
        core.answer = { QueryResult.Folder(FolderPage("", null, emptyList(), TrackPage(core.tracks, 3, 0))) }
        show(RouteKind.Folders.route(1))
        tap(song.title)
        expectPlay(PlayTarget.Folder(1, ""), Start.Song(song.id))
    }

    @Test fun indexed_search_is_immediate_and_live_search_only_runs_after_typing_stops() {
        val config = SourceConfig(1, SourceKind.HttpPlugin, "Live", true, 0, null, null,
            kotlinx.serialization.json.JsonNull)
        core.sources.value = SourcesSlice(listOf(
            SourceStatus(config, SourceState.Idle, 0, null, 2),
            SourceStatus(config.copy(id = 2), SourceState.Idle, 0, null, 3),
        ), emptyList(), null)
        val indexed = mutableListOf<String>()
        val live = mutableListOf<Pair<SourceId, String>>()
        val answer = core.answer
        core.answer = { q ->
            when (q) {
                is Query.Search -> { indexed.add(q.text); answer(q) }
                is Query.SearchSource -> {
                    live.add(q.source to q.text)
                    QueryResult.Live(emptyList())
                }
                else -> answer(q)
            }
        }
        show(RouteKind.Search.route())
        val field = ui.onNode(hasSetTextAction())
        field.assertIsFocused()
        ui.mainClock.autoAdvance = false
        try {
            field.performTextInput("Win")
            ui.mainClock.advanceTimeBy(64)
            assertEquals(listOf("Win"), indexed)
            ui.onNodeWithText("Sources").performClick()
            ui.mainClock.advanceTimeBy(160)
            field.performTextInput("dow")
            ui.mainClock.advanceTimeBy(240)
            assertTrue(live.isEmpty())
            ui.mainClock.advanceTimeBy(160)
            assertEquals(listOf(config.id to "Window"), live)
            core.library.value = core.library.value.copy(revision = 2)
            ui.mainClock.advanceTimeBy(400)
            assertEquals(listOf(config.id to "Window"), live)
            field.performTextInput("s")
            ui.mainClock.advanceTimeBy(96)
            ui.onNodeWithContentDescription("Clear search").performClick()
            ui.mainClock.advanceTimeBy(400)
            assertEquals(1, live.size)
            field.performTextInput("Salt")
            ui.mainClock.advanceTimeBy(400)
            ui.onNodeWithText("Library").assertIsSelected()
            assertEquals(listOf("Win", "Salt"), indexed)
            assertEquals(listOf(config.id to "Window"), live)
        } finally {
            ui.mainClock.autoAdvance = true
        }
    }

    @Test fun lyric_hit_starts_at_the_line_without_waiting_for_another_playback_event() {
        val model = LibraryModel(core) {}
        val track = core.tracks.first()
        model.playLine(LyricHit(track, "Verse 1", 12345))
        model.playLine(LyricHit(track, "Verse 2", null))
        assertEquals(listOf(
            Intent.Queue(QueueIntent.Play(track.target(), Start.Bookmark(12345), null)),
            Intent.Queue(QueueIntent.Play(track.target(), Start.First, null)),
        ), core.intents)
    }

    @Test fun timed_line_clears_only_the_current_songs_loop_before_playing() {
        val model = LibraryModel(core) {}
        val current = core.tracks.first()
        val other = core.tracks.last()
        core.playback.value = core.playback.value.copy(loopRange = Span(1000, 4000))
        model.playLine(LyricHit(other, "Other verse", 12345))
        model.playLine(LyricHit(current, "Current verse", 12345))
        assertEquals(listOf(
            Intent.Queue(QueueIntent.Play(other.target(), Start.Bookmark(12345), null)),
            Intent.Playback(PlaybackIntent.SetLoop(null)),
            Intent.Queue(QueueIntent.Play(current.target(), Start.Bookmark(12345), null)),
        ), core.intents)
    }

    @Test fun search() {
        show(RouteKind.Search.route(text = "Window"))
        ui.mainClock.advanceTimeBy(250)
        tap(song.title)
        assertTrue(core.intents.first() is Intent.Settings)
        expectPlay(PlayTarget.Tracks(core.tracks.map { it.id }), Start.Song(song.id))
    }

    @Test fun search_refresh_retires_old_rows_and_selection_before_the_answer_arrives() {
        val answer = core.answer
        val refresh = CompletableDeferred<QueryResult>()
        var reads = 0
        core.answer = { q ->
            if (q is Query.Search) reads++
            if (q is Query.Search && reads > 1) refresh.await() else answer(q)
        }
        show(RouteKind.Search.route(text = "Window"))
        ui.onNodeWithText(song.title).performTouchInput { longClick() }
        ui.onNodeWithText("1 selected").assertIsDisplayed()
        core.library.value = core.library.value.copy(revision = 2)
        ui.waitForIdle()
        assertEquals(2, reads)
        ui.onNodeWithText(song.title).assertDoesNotExist()
        ui.onNodeWithText("1 selected").assertDoesNotExist()
        refresh.complete(QueryResult.Search(SearchHits(emptyList(), emptyList(), emptyList(), emptyList(), emptyList())))
        ui.onNodeWithText("No matches").assertIsDisplayed()
        ui.onNodeWithText("Clear").performClick()
        ui.onNode(hasSetTextAction()).assertIsFocused().assertTextContains("")
        assertTrue(core.intents.isEmpty())
    }

    @Test fun search_back_dismisses_selection_before_leaving_and_preserves_the_query() {
        var exits = 0
        show(RouteKind.Search.route(text = "Window")) { exits++ }
        ui.onNodeWithText(song.title).performTouchInput { longClick() }
        val back = ui.onNodeWithContentDescription("Back")
        back.assertHasClickAction().performClick()
        ui.onNodeWithText("1 selected").assertDoesNotExist()
        ui.onNode(hasSetTextAction()).assertTextContains("Window")
        assertEquals(0, exits)
        back.performClick()
        ui.waitForIdle()
        assertEquals(1, exits)
        assertTrue(core.intents.isEmpty())
    }

    @Test fun editing_a_prefilled_or_recent_search_appends_at_the_end() {
        val recent = buildJsonObject { put("recent", JsonArray(listOf(JsonPrimitive("Salt")))) }
        core.settings.value = SettingsSlice(mapOf(SettingKey.Ui("search") to recent), emptyList())
        show(RouteKind.Search.route(text = "Window"))
        val field = ui.onNode(hasSetTextAction())
        field.performTextInput("s")
        field.assertTextContains("Windows")
        ui.onNodeWithContentDescription("Clear search").performClick()
        tap("Salt")
        field.performTextInput(" on")
        field.assertTextContains("Salt on")
    }

    @Test
    @Config(qualifiers = "w320dp-h280dp")
    fun typing_keeps_search_and_first_song_actions_visible() {
        show(RouteKind.Search.route())
        val field = ui.onNode(hasSetTextAction())
        val bounds = field.assertIsFocused().getUnclippedBoundsInRoot()
        val hint = ui.onNodeWithText(ui.activity.getString(R.string.lib_search_hint), useUnmergedTree = true)
            .getUnclippedBoundsInRoot()
        field.performTextInput("Window")
        ui.mainClock.advanceTimeBy(250)
        assertEquals(bounds, field.assertTextContains("Window").getUnclippedBoundsInRoot())
        val clear = ui.onNodeWithContentDescription("Clear search")
        assertTrue(hint.right <= clear.getUnclippedBoundsInRoot().left)
        ui.onNodeWithContentDescription("More actions for ${song.title} by ${song.artists.first().name}")
            .assertIsDisplayed().assertHasClickAction()
        clear.performClick()
        field.assertIsFocused().assertTextContains("")
        ui.onNodeWithContentDescription("Clear search").assertDoesNotExist()
    }

    @Test fun versions() {
        show(RouteKind.Tracks.route(song.id, "versions"))
        tap("Use this version")
        assertEquals(Intent.Playback(PlaybackIntent.SelectVersion(song.id, song.versions.first().id)), core.intents.single())
    }

    @Test fun downloads() {
        val item = DownloadItem(song.id, 1, song.title, DownloadState.Running, 1, 9, null)
        core.downloads.value = core.downloads.value.copy(items = listOf(item))
        show(RouteKind.Downloads.route())
        ui.onNodeWithText(song.title).assertIsDisplayed()
        tap("Pause all")
        assertEquals(Intent.Download(DownloadIntent.PauseAll), core.intents.single())
    }

    @Test fun multi_select_by_long_press() {
        show(RouteKind.Tracks.route())
        ui.onNodeWithText(song.title).performTouchInput { longClick() }
        tap(core.tracks[1].title)
        ui.onNodeWithContentDescription("Add to queue").performClick()
        assertEquals(Intent.Queue(QueueIntent.Append(PlayTarget.Tracks(listOf(1L, 2L)))), core.intents.single())
    }

    @Test fun song_header_back_cancels_selection_before_leaving() {
        var exits = 0
        show(RouteKind.Tracks.route()) { exits++ }
        val row = ui.onNodeWithText(song.title)
        assertEquals("Select song", row.fetchSemanticsNode().config[SemanticsActions.OnLongClick].label)
        row.performSemanticsAction(SemanticsActions.OnLongClick)
        row.assertIsSelected()
        assertEquals("Deselect song", row.fetchSemanticsNode().config[SemanticsActions.OnClick].label)
        val back = ui.onNodeWithContentDescription("Back")
        back.performClick()
        row.assertIsNotSelected()
        assertEquals(0, exits)
        back.performClick()
        ui.waitForIdle()
        assertEquals(1, exits)
    }

    @Test fun playlist_reorder_by_handle() {
        playlists()
        show(RouteKind.Playlist.route(8))
        ui.onAllNodesWithContentDescription("Drag to reorder", useUnmergedTree = true)[0].performTouchInput {
            swipe(center, center.copy(y = center.y + 90.dp.toPx()))
        }
        ui.waitForIdle()
        assertEquals(Intent.Playlist(PlaylistIntent.Move(8, Spot(0, song.id), 1)), core.intents.single())
    }

    @Test fun disabled_swipes_do_not_dispatch() {
        val off = kotlinx.serialization.json.JsonPrimitive(false)
        core.settings.value = SettingsSlice(mapOf(SettingKey.Ui("swipeLike") to off, SettingKey.Ui("swipeQueue") to off), emptyList())
        show(RouteKind.Tracks.route())
        ui.onNodeWithText(song.title).performTouchInput { swipeRight(); swipeLeft() }
        assertTrue(core.intents.isEmpty())
    }

    @Test
    @Config(qualifiers = "w1000dp-h800dp-land")
    fun tablet_keeps_album_browser_next_to_detail() {
        show(RouteKind.Album.route(1))
        ui.onNodeWithText("Albums").assertIsDisplayed()
        ui.onNodeWithText(song.title).assertIsDisplayed()
        tap(song.title)
        expectPlay(PlayTarget.Album(1), Start.Song(song.id))
    }

    @Test fun swipes_dispatch() {
        show(RouteKind.Tracks.route())
        ui.onNodeWithText(song.title).performTouchInput { swipeRight() }
        ui.onNodeWithText(core.tracks[1].title).performTouchInput { swipeLeft() }
        assertEquals(Intent.Queue(QueueIntent.Append(song.target())), core.intents.first())
        assertEquals(Intent.Library(LibraryIntent.SetLiked(core.tracks[1].target(), true)), core.intents.last())
    }
}
