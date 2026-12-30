package dev.aurestia.feature.library

import androidx.activity.ComponentActivity
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import dev.aurestia.bridge.*
import dev.aurestia.design.*
import dev.aurestia.testing.FakeCore
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [36], qualifiers = "w360dp-h780dp")
class CollectionScreensTest {
    @get:Rule val ui = createAndroidComposeRule<ComponentActivity>()
    private val core = FakeCore()
    private val visits = mutableListOf<Route>()

    private fun show(route: Route) {
        val registry = ScreenRegistry().also { registerLibrary(it) }
        ui.setContent { AurestiaTheme(core.theme.value) { registry.Show(core, route, { visits.add(it) }, {}) } }
    }

    @Test fun artist_menu_requires_confirmation_for_bulk_likes() {
        show(RouteKind.Artist.route(1))
        val artist = core.tracks.first().artists.single()
        ui.onNodeWithContentDescription("More actions for ${artist.name}").performClick()
        ui.onNodeWithText("Like all tracks").performClick()
        ui.onNodeWithText("Cancel").performClick()
        assertTrue(core.intents.isEmpty())
        ui.onNodeWithContentDescription("More actions for ${artist.name}").performClick()
        ui.onNodeWithText("Like all tracks").performClick()
        ui.onNodeWithText("Like").performClick()
        ui.waitForIdle()
        assertEquals(Intent.Library(LibraryIntent.SetLiked(PlayTarget.Artist(1), true)), core.intents.single())
    }

    @Test fun artist_preview_and_row_playback_use_the_same_credits() {
        val answer = core.answer
        val credited = core.tracks.last()
        core.answer = { query ->
            if (query is Query.Tracks) {
                assertEquals(TrackFilter.Artist(1), query.filter)
                QueryResult.Tracks(TrackPage(listOf(credited), 1, 0))
            } else answer(query)
        }
        show(RouteKind.Artist.route(1))
        ui.onNodeWithText(core.tracks.first().title).assertDoesNotExist()
        ui.onNodeWithText(credited.title).performClick()
        assertEquals(Intent.Queue(QueueIntent.Play(artistTracks(1), Start.Song(credited.id), null)), core.intents.single())
    }

    @Test fun merged_track_uses_the_version_on_the_open_album() {
        val track = core.tracks.first()
        val preferred = track.versions.single()
        val alternate = preferred.copy(id = 22, album = AlbumRef(2, "Second release"), availability = Availability.Missing)
        val merged = track.copy(versions = listOf(preferred, alternate))
        assertEquals(alternate, merged.displayVersion(2))
        assertEquals(preferred, merged.displayVersion(null))
    }

    @Test fun favorites_opens_the_liked_tracks_route() {
        show(RouteKind.Playlists.route())
        ui.onNodeWithText("Favorites").performClick()
        ui.waitForIdle()
        assertEquals(RouteKind.Playlist.route(), visits.single())
    }

    @Test fun saved_download_removal_is_confirmed_by_version() {
        val track = core.tracks.first()
        val item = DownloadItem(track.id, 42, track.title, DownloadState.Done, 100, 100, null)
        core.downloads.value = core.downloads.value.copy(items = listOf(item))
        show(RouteKind.Downloads.route())
        ui.onNodeWithText("Manage").performClick()
        ui.onNodeWithContentDescription("Remove").performClick()
        assertTrue(core.intents.isEmpty())
        ui.onNodeWithText("Remove").performClick()
        ui.waitForIdle()
        assertEquals(Intent.Download(DownloadIntent.Cancel(item.version)), core.intents.single())
    }

    @Test fun library_starts_with_recent_albums_and_can_reverse_the_sort() {
        val answer = core.answer
        val sorts = mutableListOf<AlbumSort>()
        core.answer = { query ->
            if (query is Query.Albums) sorts += query.sort
            answer(query)
        }
        show(RouteKind.Tracks.route(text = "library"))
        ui.onNodeWithText("Albums").assertIsSelected()
        ui.onNodeWithContentDescription("Reverse order").performClick()
        ui.waitForIdle()
        assertEquals(listOf(AlbumSort(AlbumSortKey.Added, true), AlbumSort(AlbumSortKey.Added, false)), sorts)
    }

    @Test fun album_shuffle_queues_the_whole_release() {
        show(RouteKind.Album.route(1))
        ui.onNodeWithText("Shuffle").performClick()
        ui.waitForIdle()
        assertEquals(Intent.Queue(QueueIntent.Play(PlayTarget.Album(1), Start.First, ShuffleMode.Tracks)), core.intents.single())
    }

    @Test fun expanding_track_matches_keeps_the_complete_search_queue() {
        val extra = core.tracks.last().copy(id = 4, title = "Far Shore")
        val tracks = core.tracks + extra
        core.answer = { QueryResult.Search(SearchHits(tracks, emptyList(), emptyList(), emptyList(), emptyList())) }
        show(RouteKind.Search.route(text = "Shore"))
        ui.onNodeWithText(extra.title).assertDoesNotExist()
        ui.onNodeWithText("View all").performClick()
        ui.onNodeWithText(extra.title).performClick()
        ui.waitForIdle()
        val target = PlayTarget.Tracks(tracks.map { it.id })
        assertEquals(Intent.Queue(QueueIntent.Play(target, Start.Song(extra.id), null)), core.intents.last())
    }
}
