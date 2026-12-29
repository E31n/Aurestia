package dev.aurestia.feature.lyrics

import android.content.Context
import android.os.Build
import android.os.PowerManager
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.collectIsDraggedAsState
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.blur
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.aurestia.bridge.*
import dev.aurestia.design.*
import dev.aurestia.live.*
import kotlinx.coroutines.delay

@Composable
fun LyricsScreen(core: CoreClient, modifier: Modifier = Modifier) {
    val slice by core.lyrics.collectAsStateWithLifecycle()
    val playback by core.playback.collectAsStateWithLifecycle()
    val track = playback.track
    val doc = slice.doc?.takeIf { slice.track == track?.id }
    var search by remember(track?.id) { mutableStateOf(false) }
    var requested by remember(track?.id) { mutableStateOf(false) }
    if (search && track != null) {
        LyricsSearch(track, modifier, { search = false }) { artist, title ->
            requested = true
            search = false
            core.dispatch(Intent.Lyrics(LyricsIntent.Search(artist, title)))
        }
        return
    }
    val hits = remember(slice.choices) { slice.choices.filter { it.foundAs != null } }
    if (track != null && slice.track == track.id && (requested || doc == null) &&
        slice.state != LyricsState.Loading && hits.isNotEmpty()) {
        LazyColumn(modifier.fillMaxSize(), contentPadding = PaddingValues(16.dp)) {
            item {
                Text(stringResource(R.string.lyrics_matches), style = Tokens.type.titleMedium)
                Row {
                    TextButton({ search = true }) { Text(stringResource(R.string.lyrics_search)) }
                    if (doc != null) TextButton({ requested = false }) { Text(stringResource(R.string.lyrics_cancel)) }
                }
            }
            items(hits, key = { it.key }) { hit ->
                ListItem(
                    headlineContent = { Text(hit.foundAs.orEmpty()) },
                    supportingContent = {
                        Text(stringResource(when (hit.sync) {
                            SyncLevel.Word -> R.string.lyrics_sync_word
                            SyncLevel.Line -> R.string.lyrics_sync_line
                            else -> R.string.lyrics_sync_none
                        }))
                    },
                    modifier = Modifier.clickable(role = Role.Button) {
                        requested = false
                        core.dispatch(Intent.Lyrics(LyricsIntent.Select(hit.key)))
                    },
                )
            }
        }
        return
    }
    if (doc == null || doc.lines.isEmpty()) {
        when (slice.state) {
            LyricsState.Loading -> EmptyState(stringResource(R.string.lyrics_loading), modifier = modifier)
            LyricsState.Instrumental -> EmptyState(stringResource(R.string.lyrics_instrumental_title),
                stringResource(R.string.lyrics_instrumental_help), modifier) {
                TextButton({ search = true }, enabled = track != null) { Text(stringResource(R.string.lyrics_search)) }
            }
            else -> EmptyState(stringResource(R.string.lyrics_not_found_title), modifier = modifier) {
                TextButton({ search = true }, enabled = track != null) { Text(stringResource(R.string.lyrics_search)) }
                TextButton({ core.dispatch(Intent.Lyrics(LyricsIntent.Refetch)) }) { Text(stringResource(R.string.lyrics_refetch)) }
            }
        }
        return
    }
    val view = LocalView.current
    LifecycleResumeEffect(view) {
        val before = view.keepScreenOn
        view.keepScreenOn = true
        onPauseOrDispose { view.keepScreenOn = before }
    }
    val settings by core.settings.collectAsStateWithLifecycle()
    val style = remember(settings) { settings.lyricStyle() }
    var editingStyle by remember { mutableStateOf(false) }
    if (editingStyle) {
        LyricStyleDialog(style, core) { editingStyle = false }
    }
    val clock = rememberPlayhead(core, playback)
    val active by remember(doc, slice.offsetMs, clock) {
        derivedStateOf { doc.lineAt(clock.value + slice.offsetMs) }
    }
    val reduced = Tokens.reduceMotion
    val power = LocalContext.current.getSystemService(Context.POWER_SERVICE) as PowerManager
    val blur = Build.VERSION.SDK_INT >= 31 && !reduced && !power.isPowerSaveMode
    val list = rememberLazyListState()
    var manual by remember(doc) { mutableStateOf(false) }
    val dragging by list.interactionSource.collectIsDraggedAsState()
    val scrolling = list.isScrollInProgress
    LaunchedEffect(dragging, scrolling, manual) {
        if (dragging) manual = true
        else if (manual && !scrolling) {
            delay(4000)
            manual = false
        }
    }
    BoxWithConstraints(modifier.fillMaxSize()) {
        LaunchedEffect(active, manual, doc, maxHeight, style) {
            if (active >= 0 && !manual) {
                if (reduced || !list.layoutInfo.visibleItemsInfo.any { it.index == active }) list.scrollToItem(active)
                else list.animateScrollToItem(active)
            }
        }
        LazyColumn(Modifier.fillMaxSize().padding(top = 44.dp), state = list,
            contentPadding = PaddingValues(start = 24.dp, end = 24.dp,
                top = if (doc.sync == SyncLevel.None) 12.dp else (maxHeight * .4f - 44.dp).coerceAtLeast(0.dp), bottom = maxHeight * .6f)) {
            itemsIndexed(doc.lines) { index, line ->
                val bright = active == index || doc.sync == SyncLevel.None
                val fade = when {
                    bright || manual -> Modifier
                    blur -> Modifier.blur(.65.dp)
                    else -> Modifier.graphicsLayer { alpha = .74f }
                }
                SungLine(line, bright, slice.layers, { clock.value + slice.offsetMs },
                    Modifier.clickable(enabled = doc.sync != SyncLevel.None, role = Role.Button) {
                        manual = false
                        core.seek(playback, line.startMs - slice.offsetMs)
                    }.heightIn(min = 48.dp).padding(vertical = if (style.roomy) 20.dp else 12.dp).then(fade),
                    typography = style)
            }
        }
        if (manual && doc.sync != SyncLevel.None) {
            FilledTonalButton({ manual = false }, Modifier.align(Alignment.BottomCenter)) {
                Text(stringResource(R.string.lyrics_back_to_now))
            }
        }
        LayerMenu(core, slice, Modifier.align(Alignment.TopEnd), { editingStyle = true }) { search = true }
        if (doc.sync != SyncLevel.None) TimingMenu(core, slice, Modifier.align(Alignment.TopStart))
    }
}

@Composable
private fun TimingMenu(core: CoreClient, slice: LyricsSlice, modifier: Modifier) {
    val track = slice.track ?: return
    val key = slice.timingKey ?: return
    var open by remember(track, key) { mutableStateOf(false) }
    var pending by remember(track, key) { mutableStateOf<LyricsIntent.SetTiming?>(null) }
    LaunchedEffect(pending, slice.offsetMs, slice.driftPercent) {
        val request = pending ?: return@LaunchedEffect
        if (request.offsetMs != slice.offsetMs || request.driftPercent != slice.driftPercent) delay(3000)
        pending = null
    }
    val offset = pending?.offsetMs ?: slice.offsetMs
    val drift = pending?.driftPercent ?: slice.driftPercent
    fun adjust(ms: Int, percent: Int) {
        val request = LyricsIntent.SetTiming(track, key, ms, percent)
        pending = request
        core.dispatch(Intent.Lyrics(request))
    }
    Box(modifier) {
        TextButton({ open = true }) { Text(stringResource(R.string.lyrics_offset_section)) }
        DropdownMenu(open, { open = false }) {
            Column(Modifier.padding(horizontal = 12.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                Text(stringResource(R.string.lyrics_offset_current, stringResource(R.string.lyrics_offset_ms, offset)))
                Row {
                    TextButton({ adjust(offset + 100, drift) }, enabled = offset <= Int.MAX_VALUE - 100) {
                        Text(stringResource(R.string.lyrics_offset_earlier))
                    }
                    TextButton({ adjust(offset - 100, drift) }, enabled = offset >= Int.MIN_VALUE + 100) {
                        Text(stringResource(R.string.lyrics_offset_later))
                    }
                }
                Text(stringResource(R.string.lyrics_speed_current, (100 + drift) / 100.0))
                Row {
                    TextButton({ adjust(offset, drift - 1) }, enabled = drift > -50) {
                        Text(stringResource(R.string.lyrics_speed_slower))
                    }
                    TextButton({ adjust(offset, drift + 1) }, enabled = drift < 50) {
                        Text(stringResource(R.string.lyrics_speed_faster))
                    }
                }
                TextButton({ adjust(0, 0) }) { Text(stringResource(R.string.lyrics_offset_reset)) }
            }
        }
    }
}

@Composable
private fun LyricsSearch(track: Track, modifier: Modifier, dismiss: () -> Unit, submit: (String, String) -> Unit) {
    var artist by remember { mutableStateOf(track.artists.joinToString { it.name }) }
    var title by remember { mutableStateOf(track.title) }
    Column(modifier.fillMaxSize().imePadding().verticalScroll(rememberScrollState()).padding(20.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp)) {
        Text(stringResource(R.string.lyrics_search_title), style = Tokens.type.titleMedium)
        Field(title, { title = it }, Modifier.fillMaxWidth(), singleLine = true,
            label = { Text(stringResource(R.string.lyrics_search_song_label)) })
        Field(artist, { artist = it }, Modifier.fillMaxWidth(), singleLine = true,
            label = { Text(stringResource(R.string.lyrics_search_artist_label)) })
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.End)) {
            TextButton(dismiss) { Text(stringResource(R.string.lyrics_cancel)) }
            Button({ submit(artist.trim(), title.trim()) }, enabled = title.isNotBlank()) {
                Text(stringResource(R.string.lyrics_search_action))
            }
        }
    }
}

@Composable
private fun LayerMenu(core: CoreClient, slice: LyricsSlice, modifier: Modifier, style: () -> Unit, search: () -> Unit) {
    var open by remember { mutableStateOf(false) }
    Box(modifier) {
        IconButton({ open = true }) { AppIcon("tuning-3", stringResource(R.string.lyrics_menu)) }
        DropdownMenu(open, { open = false }) {
            DropdownMenuItem(text = { Text(stringResource(R.string.lyrics_search)) }, onClick = {
                open = false
                search()
            })
            DropdownMenuItem(text = { Text(stringResource(R.string.lyrics_style)) }, onClick = {
                open = false
                style()
            })
            val layers = slice.layers
            val options = listOf(
                Triple(R.string.lyrics_layer_reading, layers.reading, layers.copy(reading = !layers.reading)),
                Triple(R.string.lyrics_layer_romanized, layers.romanized, layers.copy(romanized = !layers.romanized)),
                Triple(R.string.lyrics_layer_translation, layers.translation, layers.copy(translation = !layers.translation)),
            )
            for ((label, checked, changed) in options) {
                DropdownMenuItem(text = { Text(stringResource(label)) }, trailingIcon = { Switch(checked, null) },
                    onClick = {
                        core.dispatch(Intent.Lyrics(LyricsIntent.SetLayers(changed)))
                        if (!layers.translation && changed.translation && slice.doc?.lines?.none { it.translation != null } == true)
                            core.dispatch(Intent.Lyrics(LyricsIntent.Translate))
                    })
            }
        }
    }
}
