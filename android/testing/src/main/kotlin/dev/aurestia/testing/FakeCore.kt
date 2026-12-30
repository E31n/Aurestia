package dev.aurestia.testing

import dev.aurestia.bridge.*
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.update

/** Preview data is fictional. Tests can replace each flow's value and the query handler. */
class FakeCore : CoreClient {
    override val bookmarkPlayback = BookmarkPlayback(this, CoroutineScope(Dispatchers.Unconfined))
    val intents = mutableListOf<Intent>()
    var now = 0L
    override fun monoMs() = now
    override fun dispatch(intent: Intent) { intents += intent }

    private val artist = Artist(1, "Mira Brackenfold", 1, 3, null)
    private val album = Album(1, "The Paper Estuary", ArtistRef(1, artist.name), 2025, null, 3, 642000, false, 0)
    private val format = AudioFormat(Codec.Flac, 44100, 16, 2, null)
    val tracks = listOf("A Window for Tides", "Salt on the Dial", "Copper Ferry Home").mapIndexed { i, title ->
        val id = i + 1L
        val ref = AlbumRef(album.id, album.title)
        val version = TrackVersion(id, 1, id.toString(), title, ref, format, null, Availability.Local,
            ReplayGain(null, null, null, null))
        Track(id, title, listOf(ArtistRef(1, artist.name)), ref, 1, i + 1, album.year, listOf("Folk"),
            200000 + 14000 * i, null, listOf(version), TrackState(i == 0, null, 7 - i, 0, null, 0),
            Trim(0, null), null, null)
    }
    private val items = tracks.mapIndexed { i, track ->
        QueueItem(i, track.id, track.title, artist.name, null, track.durationMs, ItemOrigin.Context)
    }
    private val dsp = DspSettings(.8f, false, GainMode.Auto, 0f, null, 0, 1f, 0f, 0f, false, false, false, true)
    override val playback = MutableStateFlow(PlaybackSlice(
        PlayStatus.Paused, 1, tracks.first(), 1, format, 42000, 0, 0, tracks.first().durationMs,
        emptyList(), dsp, null, null, null, emptyList(), emptyList(), false, false, null,
    ))
    override val queue = MutableStateFlow(QueueSlice(
        1, listOf(QueueSummary(1, album.title, "music", 3, tracks.first().title, 42000, 1f)),
        3, items.first(), 0, items.drop(1), 442000, ShuffleMode.Off, RepeatMode.Off, 1,
    ))
    override val library = MutableStateFlow(LibrarySlice(3, 1, 1, album.durationMs, 0, 1))
    override val sources = MutableStateFlow(SourcesSlice(emptyList(), emptyList(), null))
    override val lyrics = MutableStateFlow(LyricsSlice(1, LyricsState.None, null, emptyList(), 0,
        LyricLayers(true, false, false), false))
    override val theme = MutableStateFlow(ThemeSlice(ThemeMode.Dark, Accent.Auto, ThemeTokens(
        "#11151B", "#1B212A", "#293241", "#10141A99", "#00000088", "#313C48", "#4A5B70",
        "#F7F6F4", "#CBD4DD", "#99AABA", "#95DAD1", "#123436", "#24514D", "#BEF7EE",
        "#80D69F", "#FFC977", "#FF928E", "#95DAD1", "#305858", "#FFFFFF", "#9CABB9",
        "#95DAD1", "#D3B4ED", "#F7CE85", "#00000066", "#202834", "#323E4E", "#435066",
        "#FFFFFF0D", "#FFFFFF1A",
    ), 0, false, null))
    private val skin = Skin("plain", "Plain", looks = mapOf(
        Variant.Tile to TileLook(Paint.Solid("surface"), "ink", "inkMuted")
    ))
    private val layout = Layout(listOf(Tile("playing", "now-playing", Rect(6f, 12f, 78f, 42f))))
    private val art = ArtState.Loading("dawn-relay")
    override val home = MutableStateFlow(HomeSlice(
        HomeDoc(name = album.title, layouts = Layouts(layout, layout)), emptyList(), false,
        skin, listOf(skin), art, art, emptyMap(), emptyList(), false, false, null,
    ))
    override val widgets = MutableStateFlow(WidgetsSlice(emptyList(), emptyMap(), null))
    override val downloads = MutableStateFlow(DownloadsSlice(emptyList(), 0, 0, 1L shl 30, null, false))
    override val settings = MutableStateFlow(SettingsSlice(emptyMap(), emptyList()))
    override val connect = MutableStateFlow(ConnectSlice(LinkState.Off, emptyList(), null, null, null))
    override val sound = MutableStateFlow(SoundSlice(emptyList(), emptyList(), null))
    override val system = MutableStateFlow(SystemSlice(Network.Unmetered, Battery(84, false), "0.1", emptyList()))
    private val frames = mutableMapOf<String, MutableStateFlow<WidgetFrame>>()
    override fun frame(instance: String) = frames.getOrPut(instance) {
        val text = Block.Text(TextValue.Fixed(tracks.first().title), TextRole.Title, Color.Token("ink"),
            TextAlign.Start, 1, 1f)
        MutableStateFlow(WidgetFrame(Node(text, Common()), 1))
    }

    override val notices = MutableStateFlow(emptyList<Waiting<Notice>>())
    override val requests = MutableStateFlow(emptyList<Waiting<UiRequest>>())
    override fun done(what: Waiting<*>) {
        notices.update { it.filterNot { entry -> entry == what } }
        requests.update { it.filterNot { entry -> entry == what } }
    }

    var answer: suspend (Query) -> QueryResult = { q ->
        when (q) {
            is Query.Tracks -> QueryResult.Tracks(TrackPage(tracks.drop(q.offset).take(q.limit), 3, q.offset))
            is Query.TracksByIds -> QueryResult.Tracks(tracks.filter { it.id in q.ids }.let { TrackPage(it, it.size, 0) })
            is Query.Albums -> QueryResult.Albums(AlbumPage(listOf(album), 1, 0))
            is Query.Artists -> QueryResult.Artists(ArtistPage(listOf(artist), 1, 0))
            is Query.Album -> QueryResult.Album(AlbumDetail(album, listOf(tracks)))
            is Query.Artist -> QueryResult.Artist(ArtistDetail(artist, listOf(album), emptyList(), tracks))
            is Query.Queue -> QueryResult.Queue(QueuePage(items, 3, 0, 1))
            is Query.Search -> QueryResult.Search(SearchHits(tracks, listOf(album), listOf(artist), emptyList(), emptyList()))
            Query.Playlists -> QueryResult.Playlists(emptyList())
            Query.Mixes -> QueryResult.Mixes(emptyList())
            is Query.Bookmarks -> QueryResult.Bookmarks(emptyList())
            is Query.Recent -> QueryResult.Recent(tracks.map { RecentItem(now, null, it) })
            else -> error("Set FakeCore.answer for " + q::class.simpleName)
        }
    }
    override suspend fun query(q: Query) = answer(q)
}
