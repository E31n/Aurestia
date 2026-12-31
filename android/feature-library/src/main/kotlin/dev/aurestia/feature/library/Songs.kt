package dev.aurestia.feature.library

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.detectVerticalDragGestures
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.*
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.zIndex
import dev.aurestia.bridge.*
import dev.aurestia.design.*
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch

@Composable
internal fun Songs(model: LibraryModel, back: () -> Unit, newest: Boolean = false) {
    val labels = listOf(R.string.lib_sort_title, R.string.lib_sort_artist, R.string.lib_sort_album, R.string.lib_recent,
        R.string.lib_sort_last, R.string.lib_sort_plays, R.string.lib_sort_duration, R.string.lib_sort_rating)
    var sort by rememberSaveable { mutableIntStateOf(if (newest) TrackSortKey.Added.ordinal else 0) }
    var descending by rememberSaveable { mutableStateOf(newest) }
    val target = PlayTarget.List(TrackFilter.All, TrackSort(TrackSortKey.entries[sort], descending))
    PagedSongs(model, stringResource(R.string.lib_songs), target, back, tools = {
        Dropdown(labels.map { stringResource(it) }, sort) { sort = it; descending = it >= 3 }
        IconButton({ descending = !descending }) {
            AppIcon(if (descending) "arrow-down" else "arrow-up", stringResource(R.string.lib_reverse))
        }
    })
}

internal typealias SongIntro = @Composable (back: () -> Unit, add: (PlayTarget) -> Unit) -> Unit

@Composable
internal fun PagedSongs(model: LibraryModel, title: String, target: PlayTarget, back: () -> Unit,
                        editable: Long? = null, tools: @Composable RowScope.() -> Unit = {},
                        header: @Composable ColumnScope.() -> Unit = {}, intro: SongIntro? = null) {
    val slice by model.core.library.collectAsState()
    key(target) {
        val state = rememberLazyListState()
        var retry by remember { mutableIntStateOf(0) }
        val pages = rememberPages(Triple(target, slice.revision, retry), state, 1) { model.batch(target, it) }
        when {
            pages.failed -> Retry { retry++ }
            pages.total == null -> LinearProgressIndicator()
            else -> SongList(model, title, back, target, pages.total ?: 0, { pages[it] }, state, editable, tools, header, intro = intro)
        }
    }
}

@Composable
internal fun SongList(
    model: LibraryModel, title: String, back: () -> Unit, target: PlayTarget,
    count: Int, song: (Int) -> Track?, state: LazyListState = rememberLazyListState(),
    editable: Long? = null, tools: @Composable RowScope.() -> Unit = {},
    header: @Composable ColumnScope.() -> Unit = {}, discLabels: Boolean = false, showEmpty: Boolean = true,
    versionLabels: Boolean = false, intro: SongIntro? = null, footer: @Composable () -> Unit = {},
) {
    val revision by model.core.library.collectAsState()
    val selection = remember(target, revision.revision) { Selection<Long>() }
    val settings by model.core.settings.collectAsState()
    val sources by model.core.sources.collectAsState()
    val swipes = settings.swipes()
    var add by remember { mutableStateOf<PlayTarget?>(null) }
    val letters = target is PlayTarget.List && target.sort == TrackSort(TrackSortKey.Title, false) && count > 0
    val leave = { if (selection.empty) back() else selection.clear() }
    BackHandler(!selection.empty) { selection.clear() }
    val toolbar: @Composable () -> Unit = {
        if (intro == null) {
            val playback: @Composable RowScope.() -> Unit = {
                if (count > 0) {
                    IconButton({ model.play(target, shuffle = true) }) { AppIcon("shuffle", stringResource(R.string.lib_shuffle)) }
                    IconButton({ model.play(target, shuffle = false) }) { AppIcon("play", stringResource(R.string.lib_play)) }
                }
            }
            if (target is PlayTarget.List && target.filter == TrackFilter.All) {
                LibraryHeader(model, RouteKind.Tracks, leave, playback)
            } else PageHeader(title, leave, playback)
            Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(horizontal = 16.dp),
                verticalAlignment = Alignment.CenterVertically) {
                if (count > 0) Text(trackCount(count), Modifier.padding(8.dp), color = Tokens.colors.inkMuted)
                tools()
                if (count > 0) {
                    IconButton({ model.download(target) }) { AppIcon("download", stringResource(R.string.lib_download)) }
                    IconButton({ add = target }) { AppIcon("list-plus", stringResource(R.string.lib_add_playlist)) }
                }
            }
        }
    }
    // On short displays let the controls scroll out with the existing list header.
    // Keep its single item so paging and the alphabet rail still share the same offset.
    val scrollToolbar = LocalConfiguration.current.run { screenHeightDp < 480 || fontScale > 1.5f }
    Column(Modifier.fillMaxSize()) {
        if (!scrollToolbar) toolbar()
        Row(Modifier.weight(1f)) {
            LazyColumn(Modifier.weight(1f), state) {
                item {
                    Column(Modifier.fillMaxWidth(), horizontalAlignment = Alignment.CenterHorizontally) {
                        if (scrollToolbar) toolbar()
                        intro?.invoke(leave) { add = it }
                        header()
                    }
                }
                if (count == 0 && showEmpty) item {
                    when (target) {
                        is PlayTarget.Playlist -> model.Empty(R.string.lib_none, R.string.lib_empty_playlist, RouteKind.Search)
                        is PlayTarget.Folder -> Link(stringResource(R.string.lib_empty_folder), "folder") { back() }
                        PlayTarget.Liked -> model.Empty(R.string.lib_no_likes, R.string.lib_pick, RouteKind.Search)
                        else -> model.Empty()
                    }
                }
                items(count) { index ->
                    val track = song(index)
                    if (track == null) Spacer(Modifier.height(if (editable != null) 64.dp else 58.dp)) else key(track.id) {
                        if (discLabels && (index == 0 || song(index - 1)?.discNo != track.discNo)) {
                            Text(stringResource(R.string.lib_disc, track.discNo ?: 1), Modifier.padding(20.dp))
                        }
                        val start = if (target is PlayTarget.Playlist) Start.Place(index) else Start.Song(track.id)
                        val version = track.displayVersion((target as? PlayTarget.Album)?.value)
                        val missing = version == null || version.availability == Availability.Missing
                        var rowHeight by remember { mutableIntStateOf(1) }
                        var movement by remember { mutableFloatStateOf(0f) }
                        SongRow(model, track, swipes, selection, index, { add = it },
                            Modifier.zIndex(if (movement == 0f) 0f else 1f).onSizeChanged { rowHeight = it.height }
                                .heightIn(min = if (editable != null) 64.dp else 58.dp)
                                .graphicsLayer { translationY = movement },
                            { model.play(target, start) }, numbered = target is PlayTarget.Album) {
                            if (editable != null && selection.empty) {
                                Reorder(index, count, rowHeight, movement, { movement = it }) { to ->
                                    model.playlist(PlaylistIntent.Move(editable, Spot(index, track.id), to))
                                }
                            }
                        }
                        if (missing) Text(stringResource(R.string.lib_missing), Modifier.padding(start = 80.dp), color = Tokens.colors.warning)
                        else if (versionLabels && version != null) {
                            val source = sources.sources.firstOrNull { it.config.id == version.source }?.config?.name
                            Text(listOfNotNull(source, version.format.codec.name.uppercase()).joinToString(" · "),
                                Modifier.padding(start = 58.dp), color = Tokens.colors.inkMuted, style = Tokens.type.bodySmall)
                        }
                    }
                }
                item { footer() }
            }
            if (letters) LetterRail(model, target, count, state)
        }
        if (!selection.empty) SelectionBar(model, selection, editable) { add = it }
    }
    add?.let { AddToPlaylist(model, it) { add = null } }
}

@Composable
internal fun SongRow(model: LibraryModel, track: Track, swipes: Swipes, selection: Selection<Long>, index: Int,
                     add: (PlayTarget) -> Unit, modifier: Modifier = Modifier, play: () -> Unit,
                     numbered: Boolean = false, extra: @Composable () -> Unit = {}) {
    var offset by remember { mutableFloatStateOf(0f) }
    val selected = index in selection
    val selecting = !selection.empty
    val toggleLabel = stringResource(if (selected) R.string.lib_deselect_song else R.string.lib_select_song)
    val single = track.target()
    val toggle = { selection.toggle(index, track.id) }
    Box(modifier.fillMaxWidth(), propagateMinConstraints = true) {
        if (offset != 0f) Box(Modifier.matchParentSize().background(Tokens.colors.accentSoft).padding(16.dp),
            contentAlignment = if (offset > 0) Alignment.CenterStart else Alignment.CenterEnd) {
            AppIcon(if (offset > 0) "list-plus" else "heart", tint = Tokens.colors.accentSoftInk)
        }
        // Also with both swipes off: a sideways movement must never count as a tap on the song.
        val gesture = if (selection.empty) Modifier.pointerInput(track, swipes) {
            detectHorizontalDragGestures(onDragCancel = { offset = 0f }, onDragEnd = {
                swipes.action(offset / density)?.let { model.swipe(it, track) }
                offset = 0f
            }) { change, dx ->
                change.consume()
                offset = (offset + dx).coerceIn(if (swipes.like) -96f * density else 0f, if (swipes.queue) 96f * density else 0f)
            }
        } else Modifier
        val playback = model.core.playback.collectAsState()
        val current by remember(playback, track.id) { derivedStateOf { playback.value.track?.id == track.id } }
        val colors = Tokens.colors
        val artists = track.artists.joinToString { it.name }
        val duration = if (track.durationMs > 0) trackTime(track.durationMs) else null
        val stackTime = LocalDensity.current.fontScale > 1.3f
        Row(gesture.graphicsLayer { translationX = offset }.fillMaxWidth().padding(horizontal = 10.dp, vertical = 1.dp)
            .clip(Tokens.shapes.medium)
            .background(when {
                selected -> colors.selection
                current -> colors.accentSoft
                else -> colors.background
            }).heightIn(min = 56.dp).semantics {
                this.selected = selected
                onLongClick(label = toggleLabel, action = null)
                if (selecting) onClick(label = toggleLabel, action = null)
            }.combinedClickable(role = Role.Button, onClick = if (selecting) toggle else play, onLongClick = toggle)
            .padding(start = 10.dp, end = 4.dp), verticalAlignment = Alignment.CenterVertically) {
            if (numbered) {
                Box(Modifier.width(26.dp), contentAlignment = Alignment.Center) {
                    if (current) PlayingMark()
                    else Text((track.trackNo ?: (index + 1)).toString(), color = colors.inkMuted, style = Tokens.type.bodyMedium)
                }
            } else Cover(model.core, track.cover, Modifier.size(44.dp))
            Column(Modifier.weight(1f).padding(horizontal = 12.dp, vertical = 6.dp)) {
                Text(track.title, style = Tokens.type.titleMedium, fontWeight = FontWeight.SemiBold,
                    color = if (current) colors.accent else colors.ink, maxLines = 1, overflow = TextOverflow.Ellipsis)
                Text(artists.ifBlank { stringResource(dev.aurestia.design.R.string.kit_unknown_artist) },
                    style = Tokens.type.bodySmall, color = colors.inkMuted, maxLines = 1, overflow = TextOverflow.Ellipsis)
                if (duration != null && stackTime) Text(duration, style = Tokens.type.labelMedium, color = colors.inkMuted)
            }
            if (current && !numbered) PlayingMark()
            if (duration != null && !stackTime) Text(duration, style = Tokens.type.labelMedium, color = colors.inkMuted)
            if (selected) AppIcon("check-circle", tint = Tokens.colors.accent)
            else if (selection.empty) {
                extra()
                SongActions(track.title, artists, listOf(
                    stringResource(R.string.lib_next) to { model.core.dispatch(Intent.Queue(QueueIntent.PlayNext(single))) },
                    stringResource(R.string.lib_add_queue) to { model.append(single) },
                    stringResource(if (track.state.liked) R.string.lib_unlike else R.string.lib_like) to {
                        model.like(single, !track.state.liked)
                    },
                    stringResource(R.string.lib_add_playlist) to { add(single) },
                    stringResource(R.string.lib_download) to { model.download(single) },
                    stringResource(R.string.lib_versions) to { model.go(RouteKind.Tracks, track.id, "versions") },
                ))
            }
        }
    }
}

@Composable
private fun PlayingMark() {
    AppIcon("soundwave", stringResource(R.string.lib_current), Modifier.size(20.dp), Tokens.colors.accent)
}

@Composable
internal fun SongActions(title: String, artists: String, actions: List<Pair<String, () -> Unit>>) {
    var expanded by remember { mutableStateOf(false) }
    val description = if (artists.isBlank()) stringResource(R.string.lib_more, title)
        else stringResource(R.string.lib_more_by_artist, title, artists)
    Box {
        IconButton(onClick = { expanded = true }, modifier = Modifier.size(48.dp)) {
            AppIcon("menu-dots", description, tint = Tokens.colors.inkMuted)
        }
        TrackMenu(expanded, { expanded = false }, actions)
    }
}

@Composable
internal fun SelectionBar(model: LibraryModel, selected: Selection<Long>, editable: Long?, add: (PlayTarget) -> Unit) {
    val entries = selected.ordered()
    val target = PlayTarget.Tracks(entries.values.toList())
    Row(Modifier.fillMaxWidth().background(Tokens.colors.surfaceRaised).horizontalScroll(rememberScrollState()),
        verticalAlignment = Alignment.CenterVertically) {
        IconButton({ selected.clear() }) { AppIcon("close", stringResource(R.string.lib_cancel)) }
        Text(stringResource(R.string.lib_selected, selected.count), Modifier.semantics { liveRegion = LiveRegionMode.Polite })
        IconButton({ model.append(target); selected.clear() }) { AppIcon("list-plus", stringResource(R.string.lib_add_queue)) }
        IconButton({ model.like(target); selected.clear() }) { AppIcon("heart", stringResource(R.string.lib_like)) }
        IconButton({ add(target); selected.clear() }) { AppIcon("playlist", stringResource(R.string.lib_add_playlist)) }
        IconButton({ model.download(target); selected.clear() }) { AppIcon("download", stringResource(R.string.lib_download)) }
        if (editable != null) IconButton({
            model.playlist(PlaylistIntent.Remove(editable, entries.map { Spot(it.key, it.value) }))
            selected.clear()
        }) { AppIcon("trash-bin-trash", stringResource(R.string.lib_remove)) }
    }
}

@Composable
private fun Reorder(index: Int, count: Int, height: Int, distance: Float, drag: (Float) -> Unit, move: (Int) -> Unit) {
    val up = stringResource(R.string.lib_up)
    val down = stringResource(R.string.lib_down)
    val currentMove by rememberUpdatedState(move)
    Box(Modifier.size(48.dp).semantics {
        customActions = buildList {
            if (index > 0) add(CustomAccessibilityAction(up) { move(index - 1); true })
            if (index + 1 < count) add(CustomAccessibilityAction(down) { move(index + 1); true })
        }
    }.pointerInput(index, count, height) {
        var delta = 0f
        detectVerticalDragGestures(onDragStart = { delta = 0f }, onDragCancel = { drag(0f) }, onDragEnd = {
            val to = dropIndex(index, delta, height, count)
            drag(0f)
            if (to != index) currentMove(to)
        }) { change, dy ->
            change.consume()
            delta += dy
            drag(delta)
        }
    }, contentAlignment = Alignment.Center) {
        if (distance == 0f) AppIcon("hamburger-menu", stringResource(R.string.lib_reorder))
        else Text((dropIndex(index, distance, height, count) + 1).toString())
    }
}

@Composable
private fun LetterRail(model: LibraryModel, target: PlayTarget, count: Int, state: LazyListState) {
    val scope = rememberCoroutineScope()
    var job by remember { mutableStateOf<Job?>(null) }
    var failed by remember { mutableStateOf(false) }
    val alphabet = "#ABCDEFGHIJKLMNOPQRSTUVWXYZ"
    var active by remember { mutableIntStateOf(-1) }
    val jump: (Int) -> Unit = { at ->
        if (active != at) {
            active = at
            job?.cancel()
            job = scope.launch {
                val found = attempt { firstLetter(count, alphabet[at]) { model.batch(target, it, 1).items.first().title } }
                failed = found.isFailure
                found.getOrNull()?.let { state.scrollToItem(it + 1) }
            }
        }
    }
    val label = stringResource(R.string.lib_jump)
    BoxWithConstraints(Modifier.width(48.dp).fillMaxHeight().semantics {
        contentDescription = label
        customActions = alphabet.mapIndexed { index, char -> CustomAccessibilityAction(char.toString()) { jump(index); true } }
    }.pointerInput(count, target) {
        fun index(y: Float) = (y / size.height * alphabet.length).toInt().coerceIn(alphabet.indices)
        detectVerticalDragGestures(onDragStart = { jump(index(it.y)) }, onDragEnd = { active = -1 },
            onDragCancel = { active = -1 }) { change, _ -> change.consume(); jump(index(change.position.y)) }
    }.pointerInput(count, target) {
        detectTapGestures(onTap = {
            jump((it.y / size.height * alphabet.length).toInt().coerceIn(alphabet.indices))
            active = -1
        })
    }) {
        val step = if (maxHeight < 410.dp) 2 else 1
        Column(Modifier.fillMaxSize(), verticalArrangement = Arrangement.SpaceEvenly,
            horizontalAlignment = Alignment.CenterHorizontally) {
            for (i in alphabet.indices step step) {
                Text(alphabet[i].toString(), fontSize = 11.sp, lineHeight = 12.sp, color = Tokens.colors.accent)
            }
        }
        if (active >= 0) Text(alphabet[active].toString(), Modifier.align(Alignment.Center).background(Tokens.colors.surfaceRaised),
            style = Tokens.type.headlineLarge)
        if (failed) IconButton({ failed = false; jump(0) }) { AppIcon("refresh", stringResource(R.string.lib_retry)) }
    }
}
