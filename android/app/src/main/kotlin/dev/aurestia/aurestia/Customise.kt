package dev.aurestia.aurestia

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.aurestia.bridge.*
import dev.aurestia.design.PageHeader
import dev.aurestia.design.route
import java.util.UUID

@Composable
internal fun LobbyOptions(core: CoreClient, widgetsOnly: Boolean, open: (Route) -> Unit, back: () -> Unit) {
    val home by core.home.collectAsStateWithLifecycle()
    val widgets by core.widgets.collectAsStateWithLifecycle()
    val config = LocalConfiguration.current
    var portrait by rememberSaveable { mutableStateOf(config.screenHeightDp > config.screenWidthDp) }
    val layout = if (portrait) LayoutKind.Portrait else LayoutKind.Landscape
    val tiles = if (portrait) home.doc.layouts.portrait.tiles else home.doc.layouts.landscape.tiles
    fun send(intent: HomeIntent) = core.dispatch(Intent.Home(intent))
    fun edit(op: EditOp) = send(HomeIntent.Edit(op))
    Column(Modifier.fillMaxSize().padding(horizontal = 16.dp)) {
        PageHeader(stringResource(if (widgetsOnly) R.string.lobby_manage_tiles else R.string.lobby_customise), back)
        Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            TextButton({ send(HomeIntent.Undo) }, enabled = home.canUndo) { Text(stringResource(R.string.lobby_undo)) }
            TextButton({ send(HomeIntent.Redo) }, enabled = home.canRedo) { Text(stringResource(R.string.lobby_redo)) }
        }
        LazyColumn(verticalArrangement = Arrangement.spacedBy(8.dp), contentPadding = PaddingValues(bottom = 32.dp)) {
            if (home.copyOnEdit) item { Text(stringResource(R.string.lobby_edit_copy)) }
            if (!widgetsOnly) {
                item {
                    Button({ open(RouteKind.WidgetBuilder.route()) }, Modifier.fillMaxWidth()) {
                        Text(stringResource(R.string.lobby_manage_tiles))
                    }
                }
                item { Text(stringResource(R.string.lobby_layouts), style = MaterialTheme.typography.titleMedium) }
                items(home.presets) { preset ->
                    FilterChip(preset.active, { if (!preset.active) send(HomeIntent.Apply(preset.id)) },
                        { Text(preset.name) }, Modifier.fillMaxWidth())
                }
                item { Text(stringResource(R.string.lobby_style), style = MaterialTheme.typography.titleMedium) }
                items(home.skins) { skin ->
                    FilterChip(home.doc.skin.id == skin.id, {
                        edit(EditOp.SetSkin(home.doc.skin.copy(id = skin.id)))
                    }, { Text(skin.name) }, Modifier.fillMaxWidth())
                }
            } else {
                item {
                    Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                        FilterChip(portrait, { portrait = true }, { Text(stringResource(R.string.lobby_portrait)) })
                        FilterChip(!portrait, { portrait = false }, { Text(stringResource(R.string.lobby_landscape)) })
                    }
                }
                item { Text(stringResource(R.string.lobby_on_screen), style = MaterialTheme.typography.titleMedium) }
                itemsIndexed(tiles, key = { _, tile -> tile.id }) { index, tile ->
                    val label = widgets.installed.find { it.id == tile.widget }?.name ?: tile.widget
                    Card(Modifier.fillMaxWidth()) {
                        ListItem(headlineContent = { Text(label) }, trailingContent = {
                            if (tile.locked) Text(stringResource(R.string.lobby_locked))
                            else Switch(!tile.hidden, { edit(EditOp.SetTile(layout, tile.copy(hidden = !it))) })
                        })
                        if (!tile.locked && tiles.size > 1) Row {
                            TextButton({ edit(EditOp.Reorder(layout, tile.id, index - 1)) }, enabled = index > 0) {
                                Text(stringResource(R.string.lobby_move_up))
                            }
                            TextButton({ edit(EditOp.Reorder(layout, tile.id, index + 1)) }, enabled = index < tiles.lastIndex) {
                                Text(stringResource(R.string.lobby_move_down))
                            }
                        }
                    }
                }
                item { Text(stringResource(R.string.lobby_add), style = MaterialTheme.typography.titleMedium) }
                items(widgets.installed.filter { info -> tiles.none { it.widget == info.id } }) { widget ->
                    OutlinedButton({
                        val size = widget.default
                        val rect = widgetSpace(tiles, size, portrait)
                        edit(EditOp.AddTile(layout, Tile(UUID.randomUUID().toString(), widget.id, rect)))
                    }, Modifier.fillMaxWidth()) { Text(widget.name) }
                }
            }
        }
    }
}

internal fun widgetSpace(tiles: List<Tile>, size: Size, portrait: Boolean): Rect {
    val w = if (portrait) 90 else 160
    val h = if (portrait) 160 else 90
    val width = size.w.coerceIn(1f, w.toFloat())
    val height = size.h.coerceIn(1f, h.toFloat())
    for (y in 0..(h - height).toInt()) for (x in 0..(w - width).toInt()) {
        if (tiles.none { t ->
            val r = t.rect
            !t.hidden && x < r.x + r.w && y < r.y + r.h && x + width > r.x && y + height > r.y
        }) return Rect(x.toFloat(), y.toFloat(), width, height)
    }
    return Rect((w - width) / 2, (h - height) / 2, width, height)
}
