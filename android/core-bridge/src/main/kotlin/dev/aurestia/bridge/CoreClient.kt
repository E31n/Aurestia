package dev.aurestia.bridge

import kotlinx.coroutines.flow.StateFlow

data class Waiting<T>(val id: Long, val value: T)

interface CoreClient {
    val bookmarkPlayback: BookmarkPlayback
    val playback: StateFlow<PlaybackSlice>
    val queue: StateFlow<QueueSlice>
    val library: StateFlow<LibrarySlice>
    val sources: StateFlow<SourcesSlice>
    val lyrics: StateFlow<LyricsSlice>
    val theme: StateFlow<ThemeSlice>
    val home: StateFlow<HomeSlice>
    val widgets: StateFlow<WidgetsSlice>
    val downloads: StateFlow<DownloadsSlice>
    val settings: StateFlow<SettingsSlice>
    val connect: StateFlow<ConnectSlice>
    val sound: StateFlow<SoundSlice>
    val system: StateFlow<SystemSlice>
    fun frame(instance: String): StateFlow<WidgetFrame>
    val notices: StateFlow<List<Waiting<Notice>>>
    val requests: StateFlow<List<Waiting<UiRequest>>>
    fun done(what: Waiting<*>)
    fun dispatch(intent: Intent)
    suspend fun query(q: Query): QueryResult
    fun monoMs(): Long
}
