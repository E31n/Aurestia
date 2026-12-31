package dev.aurestia.feature.lyrics

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.aurestia.bridge.*
import dev.aurestia.design.*
import dev.aurestia.live.*
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.collectLatest
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull

@Composable
fun LyricsScreen(core: CoreClient, modifier: Modifier = Modifier) {
    val slice by core.lyrics.collectAsStateWithLifecycle()
    val playback by core.playback.collectAsStateWithLifecycle()
    val track = playback.track
    if (track == null) {
        EmptyState(stringResource(R.string.lyrics_no_track), modifier = modifier)
        return
    }
    val settings by core.settings.collectAsStateWithLifecycle()
    val online = (settings.values[SettingKey.LyricsOnline] as? JsonPrimitive)?.booleanOrNull != false &&
        (settings.values[SettingKey.PrivacyOfflineOnly] as? JsonPrimitive)?.booleanOrNull != true
    var practice by remember(track.id, playback.play) { mutableStateOf(false) }
    val style = remember(settings) { settings.lyricStyle() }
    if (practice) Practice(core, playback, slice, style) { practice = false }
    val doc = slice.doc?.takeIf { slice.track == track.id }
    var search by remember(track.id) { mutableStateOf(false) }
    var requested by remember(track.id) { mutableStateOf(false) }
    var pasting by remember(track.id) { mutableStateOf(false) }
    var query by remember(track.id) { mutableStateOf<LyricsIntent.Search?>(null) }
    // The bridge dispatches asynchronously. Keep previous results out of the new search
    // until the engine publishes Loading or the answer. Very fast identical answers
    // can be conflated by StateFlow, so don't depend on seeing a separate Loading event.
    var previous by remember(track.id) { mutableStateOf<LyricsSlice?>(null) }
    LaunchedEffect(previous, slice) {
        if (previous != null) {
            if (previous == slice) delay(400)
            previous = null
        }
    }
    if (search && online) {
        BackHandler { search = false }
        LyricsSearch(track, query, modifier, { search = false }) { artist, title ->
            if (core.playback.value.track?.id == track.id) {
                val request = LyricsIntent.Search(artist, title)
                query = request
                previous = slice
                requested = true
                core.dispatch(Intent.Lyrics(request))
            }
            search = false
        }
        return
    }
    if (pasting) {
        val custom = doc?.origin == LyricsOrigin.User ||
            (slice.track == track.id && slice.choices.any { it.origin == LyricsOrigin.User })
        CustomLyricsEditor(track, custom, modifier, { pasting = false }) { text ->
            if (core.playback.value.track?.id == track.id) {
                core.dispatch(Intent.Lyrics(LyricsIntent.SetTrackText(track.id, text)))
                requested = false
            }
            pasting = false
        }
        return
    }
    if (slice.track != track.id || slice.state == LyricsState.Loading || previous == slice) {
        EmptyState(stringResource(if (requested) R.string.lyrics_searching else R.string.lyrics_loading),
            modifier = modifier) {
            CircularProgressIndicator()
            PracticeButton { practice = true }
        }
        return
    }
    val hits = remember(slice.choices) { slice.choices.filter { it.foundAs != null } }
    if (requested && doc != null) BackHandler { requested = false }
    if ((requested || doc == null) && hits.isNotEmpty()) {
        LazyColumn(modifier.fillMaxSize(), contentPadding = PaddingValues(16.dp)) {
            item {
                PracticeButton { practice = true }
                Text(stringResource(R.string.lyrics_matches), style = Tokens.type.titleMedium)
                Row {
                    if (online) TextButton({ search = true }) { Text(stringResource(R.string.lyrics_search)) }
                    if (doc != null) TextButton({ requested = false }) { Text(stringResource(R.string.lyrics_cancel)) }
                    else TextButton({ pasting = true }) { Text(stringResource(R.string.lyrics_paste)) }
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
                        if (core.playback.value.track?.id == track.id) {
                            core.dispatch(Intent.Lyrics(LyricsIntent.Select(hit.key)))
                        }
                    },
                )
            }
        }
        return
    }
    if (doc == null || doc.lines.isEmpty() || requested) {
        val title = when {
            requested -> R.string.lyrics_search_empty
            slice.state == LyricsState.Instrumental -> R.string.lyrics_instrumental_title
            else -> R.string.lyrics_not_found_title
        }
        EmptyState(stringResource(title),
            message = if (online) "" else stringResource(R.string.lyrics_search_disabled),
            modifier = modifier.verticalScroll(rememberScrollState())) {
            if (online) Button({ search = true }) { Text(stringResource(R.string.lyrics_search)) }
            TextButton({ pasting = true }) { Text(stringResource(R.string.lyrics_paste)) }
            if (doc != null && requested) {
                TextButton({ requested = false }) { Text(stringResource(R.string.lyrics_keep)) }
            } else {
                TextButton({ requested = false; core.dispatch(Intent.Lyrics(LyricsIntent.Refetch)) }) {
                    Text(stringResource(R.string.lyrics_refetch))
                }
            }
            PracticeButton { practice = true }
        }
        return
    }
    val view = LocalView.current
    LifecycleResumeEffect(view) {
        val before = view.keepScreenOn
        view.keepScreenOn = true
        onPauseOrDispose { view.keepScreenOn = before }
    }
    var editingStyle by remember(track.id) { mutableStateOf(false) }
    if (editingStyle) {
        LyricStyleDialog(style, core) { editingStyle = false }
    }
    val clock = rememberPlayhead(core, playback)
    val active by remember(doc, slice.offsetMs, clock) {
        derivedStateOf { doc.lineAt(clock.value + slice.offsetMs) }
    }
    val reduced = Tokens.reduceMotion
    val list = rememberLazyListState()
    var manual by remember(doc) { mutableStateOf(false) }
    val synced = doc.sync != SyncLevel.None
    // Accessibility actions can jump directly to a row without a drag or a frame in motion.
    // Ignore our own animation and its settled position, including instant reduced-motion jumps.
    var followed by remember(doc) { mutableStateOf<Pair<Int, Int>?>(list.position()) }
    LaunchedEffect(doc, list) {
        if (!synced) return@LaunchedEffect
        snapshotFlow {
            if (followed == null) null else list.position() to list.isScrollInProgress
        }.collectLatest { change ->
            if (change == null) return@collectLatest
            val (position, scrolling) = change
            if (!manual && !scrolling && position == followed) return@collectLatest
            manual = true
            if (!scrolling) {
                delay(4000)
                manual = false
            }
        }
    }
    Column(modifier.fillMaxSize()) {
        Row(Modifier.fillMaxWidth().padding(horizontal = 12.dp), verticalAlignment = Alignment.CenterVertically) {
            Row(Modifier.weight(1f).horizontalScroll(rememberScrollState()), verticalAlignment = Alignment.CenterVertically) {
                PracticeButton { practice = true }
                if (doc.sync != SyncLevel.None) TimingMenu(core, slice, Modifier)
                if (slice.translating) Text(stringResource(R.string.lyrics_translating),
                    style = Tokens.type.bodySmall, color = Tokens.colors.inkMuted)
            }
            LayerMenu(core, slice, Modifier, online,
                style = { editingStyle = true }, paste = { pasting = true }, search = { search = true })
        }
        BoxWithConstraints(Modifier.weight(1f).fillMaxWidth()) {
            LaunchedEffect(active, manual, doc, maxHeight, style, reduced) {
                if (synced && active >= 0 && !manual) {
                    followed = null
                    try {
                        if (reduced || list.layoutInfo.visibleItemsInfo.none { it.index == active }) list.scrollToItem(active)
                        else list.animateScrollToItem(active)
                    } finally {
                        followed = list.position()
                    }
                }
            }
            LazyColumn(Modifier.fillMaxSize(), state = list,
                contentPadding = PaddingValues(start = 22.dp, end = 22.dp,
                    top = if (synced) maxHeight * .38f else 12.dp, bottom = if (synced) maxHeight * .62f else 12.dp)) {
                itemsIndexed(doc.lines) { index, line ->
                    val bright = active == index || !synced
                    // Preserve theme contrast for the whole row, including ruby and supporting text.
                    GalleryLine(line, bright, slice.layers, { clock.value + slice.offsetMs }, style,
                        Modifier.clickable(enabled = synced, role = Role.Button) {
                            manual = false
                            core.seek(playback, line.startMs - slice.offsetMs)
                        }.heightIn(min = 48.dp).padding(vertical = if (style.roomy) 20.dp else 11.dp))
                }
            }
            if (manual && synced) {
                FilledTonalButton({ manual = false }, Modifier.align(Alignment.BottomCenter)) {
                    Text(stringResource(R.string.lyrics_back_to_now))
                }
            }
        }
    }
}

private fun LazyListState.position() = firstVisibleItemIndex to firstVisibleItemScrollOffset

@Composable
private fun PracticeButton(open: () -> Unit) {
    TextButton(open) {
        AppIcon("repeat", modifier = Modifier.size(18.dp))
        Spacer(Modifier.width(6.dp))
        Text(stringResource(R.string.lyrics_practice))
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
private fun LyricsSearch(track: Track, last: LyricsIntent.Search?, modifier: Modifier, dismiss: () -> Unit,
                         submit: (String, String) -> Unit) {
    var artist by remember(track.id) { mutableStateOf(last?.artist ?: track.artists.joinToString { it.name }) }
    var title by remember(track.id) { mutableStateOf(last?.title ?: track.title) }
    fun search() {
        if (title.isNotBlank()) submit(artist.trim(), title.trim())
    }
    Column(modifier.fillMaxSize().imePadding().verticalScroll(rememberScrollState()).padding(20.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp)) {
        Text(stringResource(R.string.lyrics_search_title), style = Tokens.type.titleMedium)
        Field(title, { title = it }, Modifier.fillMaxWidth(), singleLine = true,
            label = { Text(stringResource(R.string.lyrics_search_song_label)) },
            keyboardOptions = KeyboardOptions(imeAction = ImeAction.Next))
        Field(artist, { artist = it }, Modifier.fillMaxWidth(), singleLine = true,
            label = { Text(stringResource(R.string.lyrics_search_artist_label)) },
            keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
            keyboardActions = KeyboardActions(onSearch = { search() }))
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.End)) {
            TextButton(dismiss) { Text(stringResource(R.string.lyrics_cancel)) }
            Button({ search() }, enabled = title.isNotBlank()) {
                Text(stringResource(R.string.lyrics_search_action))
            }
        }
    }
}

@Composable
private fun LayerMenu(core: CoreClient, slice: LyricsSlice, modifier: Modifier, online: Boolean,
                      style: () -> Unit, paste: () -> Unit, search: () -> Unit) {
    var open by remember { mutableStateOf(false) }
    Box(modifier) {
        IconButton({ open = true }) { AppIcon("tuning-3", stringResource(R.string.lyrics_menu)) }
        DropdownMenu(open, { open = false }) {
            DropdownMenuItem(text = {
                Text(stringResource(if (online) R.string.lyrics_search else R.string.lyrics_search_disabled))
            }, enabled = online, onClick = {
                open = false
                search()
            })
            DropdownMenuItem(text = { Text(stringResource(R.string.lyrics_paste)) }, onClick = {
                open = false
                paste()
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
