package dev.aurestia.design

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import dev.aurestia.testing.FakeCore
import kotlinx.coroutines.launch

/** A debug-only gallery, outside the release manifest. */
class GalleryActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val core = FakeCore()
        setContent {
            AurestiaTheme(core.theme.value) {
                val messages = remember { SnackbarHostState() }
                val scope = rememberCoroutineScope()
                var selected by remember { mutableIntStateOf(0) }
                var menu by remember { mutableStateOf(false) }
                var position by remember { mutableIntStateOf(32000) }
                val labels = core.tracks.map { it.title }
                val song = core.tracks[selected]
                Surface(Modifier.fillMaxSize()) {
                    Box(Modifier.safeDrawingPadding()) {
                        LazyColumn(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                            item { PageHeader(stringResource(R.string.kit_track_list), { finish() }) }
                            item { Segmented(labels, selected) { selected = it } }
                            item { Dropdown(labels, selected) { selected = it } }
                            item {
                                CoverCard(core, song.cover, song.title, song.artists.first().name, Modifier.width(144.dp)) {
                                    scope.launch { messages.showSnackbar(song.title) }
                                }
                            }
                            item {
                                TrackRow(core, song, { menu = true }) {
                                    Box {
                                        IconButton({ menu = true }) { AppIcon("menu-dots", stringResource(R.string.kit_more)) }
                                        TrackMenu(menu, { menu = false }, listOf(stringResource(R.string.kit_menu_play) to { position = 0 }))
                                    }
                                }
                            }
                            item { Seekbar(position, song.durationMs, Modifier.padding(horizontal = 24.dp)) { position = it } }
                            item { Chip(stringResource(R.string.kit_liked), song.state.liked) { selected = (selected + 1) % labels.size } }
                            item { TrackList(core, 50000, { offset, limit -> List(limit) { core.tracks[(offset + it) % 3] } },
                                { _, index -> selected = index % 3 }, Modifier.height(272.dp)) }
                            item { EmptyState(stringResource(R.string.kit_no_tracks_title), stringResource(R.string.kit_no_tracks_help)) }
                        }
                        Notices(messages)
                    }
                }
            }
        }
    }
}
