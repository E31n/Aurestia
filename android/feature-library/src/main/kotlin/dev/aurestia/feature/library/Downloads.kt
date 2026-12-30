package dev.aurestia.feature.library

import android.text.format.Formatter
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.aurestia.bridge.*
import dev.aurestia.design.*

@Composable
private fun bytes(size: Long) = Formatter.formatShortFileSize(LocalContext.current, size)

@Composable
internal fun Downloads(model: LibraryModel, back: () -> Unit) {
    val slice by model.core.downloads.collectAsState()
    val library by model.core.library.collectAsState()
    var remove by remember { mutableStateOf<DownloadItem?>(null) }
    var manage by remember { mutableStateOf(false) }
    val (pending, saved) = slice.items.partition { it.state != DownloadState.Done }
    val state = rememberLazyListState()
    // Resolve covers in viewport-sized batches. Byte progress alone never changes this key.
    val ids = (pending + saved).map { it.track }
    val tracks = rememberPages(ids to library.revision, state, headerCount = 2) { offset ->
        val page = ids.drop(offset).take(PAGE)
        val result = if (page.isEmpty()) emptyList() else {
            (model.core.query(Query.TracksByIds(page)) as QueryResult.Tracks).value.items
        }
        val byId = result.associateBy { it.id }
        Batch(page.map { byId[it] }, ids.size)
    }
    fun send(intent: DownloadIntent) = model.core.dispatch(Intent.Download(intent))
    Column {
        PageHeader(stringResource(R.string.lib_downloads), back) {
            IconButton({ model.go(RouteKind.Settings, text = "storage") }) {
                AppIcon("settings", stringResource(R.string.lib_storage_settings))
            }
        }
        LazyColumn(state = state) {
            item {
                Column(Modifier.padding(horizontal = 20.dp, vertical = 8.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Text(stringResource(R.string.lib_size, bytes(slice.usedBytes)), Modifier.weight(1f),
                            style = Tokens.type.titleLarge, fontWeight = FontWeight.Bold)
                        if (saved.isNotEmpty()) TextButton({ manage = !manage }) {
                            Text(stringResource(if (manage) R.string.lib_finish else R.string.lib_manage))
                        }
                    }
                    Text(stringResource(R.string.lib_cache, bytes(slice.cacheBytes), bytes(slice.cacheLimit)),
                        style = Tokens.type.bodySmall, color = Tokens.colors.inkMuted)
                    if (slice.cacheLimit > 0) Progress(slice.cacheBytes.toFloat() / slice.cacheLimit)
                    slice.freeBytes?.let {
                        Text(stringResource(R.string.lib_space, bytes(it)), color = Tokens.colors.inkMuted, style = Tokens.type.bodySmall)
                    }
                }
            }
            if (slice.items.isEmpty()) item { model.Empty(R.string.lib_no_files, R.string.lib_pick, RouteKind.Search) }
            if (pending.isNotEmpty()) item {
                Section(stringResource(R.string.lib_progress)) {
                    TextButton({ send(if (slice.paused) DownloadIntent.ResumeAll else DownloadIntent.PauseAll) }) {
                        Text(stringResource(if (slice.paused) R.string.lib_resume else R.string.lib_pause))
                    }
                }
            }
            itemsIndexed(pending, key = { _, item -> item.version }) { index, item ->
                DownloadRow(model, item, tracks[index], manage) { send(DownloadIntent.Cancel(item.version)) }
            }
            if (saved.isNotEmpty()) item {
                Section(stringResource(R.string.lib_on_device)) {
                    AppIcon("archive", modifier = Modifier.padding(end = 12.dp).size(18.dp), tint = Tokens.colors.positive)
                }
            }
            itemsIndexed(saved, key = { _, item -> item.version }) { index, item ->
                DownloadRow(model, item, tracks[index + pending.size], manage) { remove = item }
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
private fun Progress(fraction: Float) {
    LinearProgressIndicator(progress = { fraction.coerceIn(0f, 1f) },
        modifier = Modifier.fillMaxWidth().height(6.dp).clip(CircleShape),
        color = Tokens.colors.positive, trackColor = Tokens.colors.surfaceRaised)
}

@Composable
private fun DownloadRow(model: LibraryModel, item: DownloadItem, track: Track?, manage: Boolean, remove: () -> Unit) {
    val target = PlayTarget.Tracks(listOf(item.track))
    val done = item.state == DownloadState.Done
    val total = item.bytesTotal ?: 0
    val status = when (item.state) {
        DownloadState.Done -> R.string.lib_done
        DownloadState.Paused -> R.string.lib_paused
        DownloadState.Running -> R.string.lib_running
        DownloadState.Failed -> R.string.lib_failed
        DownloadState.Queued -> R.string.lib_wait
    }
    Row(Modifier.fillMaxWidth().clickable { model.play(target) }.padding(start = 20.dp, end = 8.dp, top = 6.dp, bottom = 6.dp),
        verticalAlignment = Alignment.CenterVertically) {
        Cover(model.core, track?.cover, Modifier.size(if (done) 44.dp else 52.dp))
        Column(Modifier.weight(1f).padding(horizontal = 12.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Text(item.title, style = Tokens.type.titleMedium, fontWeight = FontWeight.SemiBold,
                maxLines = 1, overflow = TextOverflow.Ellipsis)
            val subtitle = when {
                done -> track?.artists?.joinToString { it.name }?.takeIf { it.isNotBlank() } ?: stringResource(status)
                item.state == DownloadState.Running && total > 0 -> {
                    val progress = (item.bytesDone.toFloat() / total).coerceIn(0f, 1f)
                    Progress(progress)
                    stringResource(R.string.lib_percent, (progress * 100).toInt(), bytes(total))
                }
                else -> {
                    if (item.state == DownloadState.Running) LinearProgressIndicator(Modifier.fillMaxWidth())
                    stringResource(status) + " · " + bytes(item.bytesDone)
                }
            }
            Text(subtitle, style = Tokens.type.bodySmall, color = Tokens.colors.inkMuted,
                maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
        if (done) Text(bytes(item.bytesDone), style = Tokens.type.bodySmall, color = Tokens.colors.inkMuted)
        when {
            done && !manage -> AppIcon("check-circle", stringResource(status), Modifier.padding(16.dp).size(16.dp),
                Tokens.colors.positive)
            done -> IconButton(remove) { AppIcon("trash-bin-trash", stringResource(R.string.lib_remove)) }
            else -> {
                val actions = mutableListOf<Pair<String, () -> Unit>>()
                if (item.state == DownloadState.Failed) actions += stringResource(R.string.lib_retry) to { model.download(target) }
                actions += stringResource(R.string.lib_remove) to remove
                SongActions(item.title, "", actions)
            }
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
