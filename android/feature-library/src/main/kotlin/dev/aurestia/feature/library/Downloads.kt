package dev.aurestia.feature.library

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.aurestia.bridge.*
import dev.aurestia.design.*
import android.text.format.Formatter
import androidx.compose.ui.platform.LocalContext

@Composable
private fun bytes(size: Long) = Formatter.formatShortFileSize(LocalContext.current, size)

@Composable
internal fun Downloads(model: LibraryModel, back: () -> Unit) {
    val slice by model.core.downloads.collectAsState()
    var remove by remember { mutableStateOf<DownloadItem?>(null) }
    fun send(intent: DownloadIntent) = model.core.dispatch(Intent.Download(intent))
    Column {
        PageHeader(stringResource(R.string.lib_downloads), back) {
            IconButton({ model.go(RouteKind.Settings, text = "storage") }) {
                AppIcon("settings", stringResource(R.string.lib_storage_settings))
            }
        }
        LazyColumn {
            item {
                Column(Modifier.padding(horizontal = 24.dp, vertical = 8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text(stringResource(R.string.lib_size, bytes(slice.usedBytes)), style = Tokens.type.titleLarge)
                    Text(stringResource(R.string.lib_cache, bytes(slice.cacheBytes), bytes(slice.cacheLimit)))
                    slice.freeBytes?.let { Text(stringResource(R.string.lib_space, bytes(it)), color = Tokens.colors.inkMuted) }
                    if (slice.items.isNotEmpty()) TextButton({
                        send(if (slice.paused) DownloadIntent.ResumeAll else DownloadIntent.PauseAll)
                    }) { Text(stringResource(if (slice.paused) R.string.lib_resume else R.string.lib_pause)) }
                }
            }
            if (slice.items.isEmpty()) item { model.Empty(R.string.lib_no_files, R.string.lib_pick, RouteKind.Search) }
            items(slice.items, key = { it.version }) { item ->
                val title = when (item.state) {
                    DownloadState.Done -> R.string.lib_done
                    DownloadState.Paused -> R.string.lib_paused
                    DownloadState.Running -> R.string.lib_running
                    DownloadState.Failed -> R.string.lib_failed
                    DownloadState.Queued -> R.string.lib_wait
                }
                val target = PlayTarget.Tracks(listOf(item.track))
                Row(Modifier.fillMaxWidth().padding(horizontal = 20.dp, vertical = 6.dp),
                    verticalAlignment = Alignment.CenterVertically) {
                    Column(Modifier.weight(1f).heightIn(min = 52.dp).clickable { model.play(target) }) {
                        Text(item.title, style = Tokens.type.titleMedium)
                        Text(stringResource(title) + " · " + bytes(item.bytesDone), color = Tokens.colors.inkMuted)
                        if (item.state == DownloadState.Running) {
                            val total = item.bytesTotal ?: 0
                            if (total > 0) LinearProgressIndicator({ (item.bytesDone.toFloat() / total).coerceIn(0f, 1f) })
                            else LinearProgressIndicator()
                        }
                    }
                    if (item.state == DownloadState.Failed) IconButton({ model.download(target) }) {
                        AppIcon("refresh", stringResource(R.string.lib_retry))
                    }
                    IconButton({
                        if (item.state == DownloadState.Done) remove = item else send(DownloadIntent.Cancel(item.version))
                    }) { AppIcon("close", stringResource(R.string.lib_remove)) }
                }
            }
        }
    }
    remove?.let { item ->
        Confirm(stringResource(R.string.lib_remove_download, item.title), R.string.lib_remove, { remove = null }) {
            send(DownloadIntent.Cancel(item.version))
        }
    }
}

@Composable
internal fun Versions(model: LibraryModel, id: Long?, back: () -> Unit) {
    val sources by model.core.sources.collectAsState()
    val playback by model.core.playback.collectAsState()
    var split by remember { mutableStateOf<TrackVersion?>(null) }
    Column {
        PageHeader(stringResource(R.string.lib_versions), back)
        model.Read(Query.TracksByIds(listOfNotNull(id))) { result ->
            val track = (result as QueryResult.Tracks).value.items.firstOrNull()
            if (track == null || track.versions.isEmpty()) model.Empty(R.string.lib_no_version)
            else LazyColumn(contentPadding = PaddingValues(horizontal = 24.dp)) {
                item { Text(track.title, style = Tokens.type.titleLarge) }
                items(track.versions) { version ->
                    val format = version.format
                    val source = sources.sources.find { it.config.id == version.source }?.config?.name
                    Column(Modifier.padding(vertical = 12.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                        Text(source ?: stringResource(R.string.lib_playing_from, version.source), style = Tokens.type.titleMedium)
                        Text(listOfNotNull(format.codec.name.uppercase(),
                            format.sampleRateHz?.let { stringResource(R.string.lib_hz, it) },
                            format.bitrateKbps?.let { stringResource(R.string.lib_bitrate, it) },
                            version.sizeBytes?.let { bytes(it) }).joinToString(" · "), color = Tokens.colors.inkMuted)
                        if (playback.version == version.id) Text(stringResource(R.string.lib_current), color = Tokens.colors.accent)
                        if (version.availability == Availability.Missing) Text(stringResource(R.string.lib_missing))
                        else TextButton({
                            model.core.dispatch(Intent.Playback(PlaybackIntent.SelectVersion(track.id, version.id)))
                        }) { Text(stringResource(R.string.lib_choose)) }
                        if (track.versions.size > 1) TextButton({ split = version }) { Text(stringResource(R.string.lib_split)) }
                    }
                }
            }
        }
    }
    split?.let { version ->
        Confirm(stringResource(R.string.lib_split_ask), R.string.lib_split, { split = null }) {
            model.core.dispatch(Intent.Library(LibraryIntent.SplitVersion(version.id)))
        }
    }
}
