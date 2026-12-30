package dev.aurestia.aurestia

import android.text.format.DateFormat
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawWithCache
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.*
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.aurestia.bridge.*
import dev.aurestia.design.AppIcon
import dev.aurestia.design.Tokens
import dev.aurestia.design.route
import dev.aurestia.home.stage.ArtworkLayers
import dev.aurestia.home.stage.LobbyArtwork
import dev.aurestia.home.stage.Picture
import dev.aurestia.home.stage.TileContext
import java.text.SimpleDateFormat
import java.util.Date
import java.util.UUID
import kotlinx.coroutines.delay
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull

private val musicLobbyKey = SettingKey.Ui("android.lobby.music")

internal enum class Shortcut(val widget: String, val label: Int, val icon: String, val destination: RouteKind) {
    Queue("queues", R.string.shell_page_queue, "playlist", RouteKind.Queue),
    Library("library", R.string.shell_nav_library, "music-library-2", RouteKind.Tracks),
    Playlists("playlists", R.string.shell_nav_playlists, "playlist-2", RouteKind.Playlists),
    Sources("sources", R.string.shell_nav_sources, "server", RouteKind.Sources),
    Downloads("downloads", R.string.shell_nav_downloads, "cloud-download", RouteKind.Downloads),
    Bookmarks("bookmarks", R.string.shell_page_bookmarks, "bookmark", RouteKind.Bookmarks);

    val primary get() = this == Queue || this == Library

    fun defaultTile() = Tile(widget, widget, Rect(), style = TileStyle(if (primary) Variant.Tile else Variant.Quiet))

    // A shortcut omitted by the preset starts visible and needs a real tile only on first edit.
    fun visibility(portrait: Boolean, tiles: List<Tile>, size: Size?, show: Boolean): EditOp {
        val kind = if (portrait) LayoutKind.Portrait else LayoutKind.Landscape
        val tile = tiles.lastOrNull { it.widget == widget }
        if (tile != null) return EditOp.SetTile(kind, tile.copy(hidden = !show))
        val rect = widgetSpace(tiles, size ?: Size(20f, 14f), portrait)
        return EditOp.AddTile(kind, defaultTile().copy(id = UUID.randomUUID().toString(), rect = rect, hidden = !show))
    }
}

@Composable
internal fun PhoneLobby(
    core: CoreClient,
    home: HomeSlice,
    active: Boolean,
    hidden: Boolean,
    hide: (Boolean) -> Unit,
    open: (Route) -> Unit,
) {
    val config = LocalConfiguration.current
    val portrait = config.screenHeightDp > config.screenWidthDp
    val layout = if (portrait) home.doc.layouts.portrait else home.doc.layouts.landscape
    var music by rememberSaveable(home.doc.id) {
        val preference = core.settings.value.values[musicLobbyKey] as? JsonPrimitive
        mutableStateOf(preference?.booleanOrNull ?: (home.copyOnEdit || home.doc.id.isEmpty()))
    }
    fun showMusic(value: Boolean) {
        music = value
        core.dispatch(Intent.Settings(SettingsIntent.Set(musicLobbyKey, JsonPrimitive(value))))
    }
    var editing by rememberSaveable { mutableStateOf(false) }
    BackHandler(editing) { editing = false }
    LaunchedEffect(hidden) { if (hidden) editing = false }
    if (portrait && music && !hidden && !editing) {
        LobbyMusic(core, open, showShortcuts = { showMusic(false) })
        return
    }
    val scale = LocalDensity.current.fontScale
    BoxWithConstraints(Modifier.fillMaxSize()) {
        LobbyArtwork(core, home, active, Modifier.matchParentSize())
        val sideBySide = maxWidth >= 560.dp && maxWidth > maxHeight
        val width = if (sideBySide) minOf(maxWidth * .56f, maxWidth - 260.dp) else maxWidth
        val inset = if (sideBySide) 0.dp else 68.dp
        val compact = maxHeight < 390.dp || scale > 1.5f
        if (!hidden) {
            if (!sideBySide) {
                val shade = Color.Black.copy(alpha = .72f)
                Box(
                    Modifier.align(Alignment.BottomCenter).fillMaxWidth().fillMaxHeight(.65f)
                        .background(Brush.verticalGradient(listOf(Color.Transparent, shade, shade))),
                )
            }
            key(editing, portrait) {
                Column(
                    Modifier.align(Alignment.BottomEnd).width(width).padding(top = inset)
                        .verticalScroll(rememberScrollState()).padding(horizontal = 12.dp, vertical = 10.dp),
                    verticalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    if (editing) {
                        Surface(shape = Tokens.shapes.medium, color = Tokens.colors.surface, contentColor = Tokens.colors.ink) {
                            Column(Modifier.padding(12.dp)) {
                                Text(stringResource(R.string.phone_lobby_edit), style = Tokens.type.titleSmall)
                                if (home.copyOnEdit) Text(stringResource(R.string.lobby_edit_copy), style = Tokens.type.bodySmall)
                            }
                        }
                    } else if (!compact && !sideBySide && layout.tiles.lastOrNull { it.widget == "clock" }?.hidden != true) {
                        PosterClock(active)
                    }
                    val columns = when {
                        width < 272.dp * scale -> 1
                        width < 360.dp * scale -> 2
                        else -> 4
                    }
                    ShortcutRows(core, home, portrait, layout, columns, editing, open)
                }
            }
        }
        val controls = if (sideBySide) maxWidth - width else maxWidth
        Row(
            Modifier.widthIn(max = controls).padding(10.dp).clip(RoundedCornerShape(14.dp))
                .background(Tokens.colors.surface.copy(alpha = .92f))
                .border(1.dp, Tokens.colors.sheetEdge, RoundedCornerShape(14.dp))
                .horizontalScroll(rememberScrollState()),
        ) {
            if (hidden) {
                LobbyButton("eye", R.string.phone_lobby_show) { hide(false) }
            } else if (editing) {
                LobbyButton("check", R.string.phone_lobby_done) { editing = false }
                LobbyButton("widget-5", R.string.lobby_customise) { open(RouteKind.Customise.route()) }
                if (home.scene is ArtState.Fallback || home.hero is ArtState.Fallback ||
                    home.pictures.values.any { it is ArtState.Fallback }
                ) {
                    LobbyButton("refresh", R.string.lobby_retry) { core.dispatch(Intent.Home(HomeIntent.RetryArt)) }
                }
            } else {
                if (portrait) LobbyButton("music-notes", R.string.lobby_music_show) { showMusic(true) }
                LobbyButton("search", R.string.shell_nav_search) { open(RouteKind.Search.route()) }
                LobbyButton("tuning-3", R.string.shell_page_sound) { open(RouteKind.Sound.route()) }
                LobbyButton("pen", R.string.lobby_options) { editing = true }
                LobbyButton("eye-closed", R.string.phone_lobby_hide) { hide(true) }
                LobbyButton("settings", R.string.shell_page_settings) { open(RouteKind.Settings.route()) }
            }
        }
    }
}

@Composable
private fun LobbyButton(icon: String, label: Int, onClick: () -> Unit) {
    IconButton(onClick, Modifier.size(48.dp)) {
        AppIcon(icon, stringResource(label), Modifier.size(22.dp), tint = Tokens.colors.ink)
    }
}

@Composable
private fun PosterClock(active: Boolean) {
    val context = LocalContext.current
    val locale = LocalConfiguration.current.locales[0]
    val now by produceState(Date(), active) {
        while (active) {
            value = Date()
            delay(60_000L - value.time % 60_000L)
        }
    }
    val pattern = remember(locale) { DateFormat.getBestDateTimePattern(locale, "EEEEMMMMd") }
    Column(Modifier.padding(start = 4.dp, bottom = 4.dp).semantics(mergeDescendants = true) {}) {
        Text(
            DateFormat.getTimeFormat(context).format(now),
            color = Color.White,
            fontFamily = FontFamily.Serif,
            fontSize = 44.sp,
            lineHeight = 50.sp,
        )
        Text(SimpleDateFormat(pattern, locale).format(now), color = Color.White, style = Tokens.type.labelLarge)
    }
}

@Composable
private fun ShortcutRows(
    core: CoreClient,
    home: HomeSlice,
    portrait: Boolean,
    layout: Layout,
    columns: Int,
    editing: Boolean,
    open: (Route) -> Unit,
) {
    val widgets by core.widgets.collectAsStateWithLifecycle()
    val queue by core.queue.collectAsStateWithLifecycle()
    val library by core.library.collectAsStateWithLifecycle()
    val tiles = remember(layout) { layout.tiles.associateBy { it.widget } }
    val visible = Shortcut.entries.filter { editing || tiles[it.widget]?.hidden != true }
    val (main, small) = visible.partition { it.primary }
    for (group in main.chunked(minOf(columns, 2)) + small.chunked(columns)) {
        Row(Modifier.fillMaxWidth().height(IntrinsicSize.Min), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            for (shortcut in group) {
                val tile = tiles[shortcut.widget]
                val info = widgets.installed.find { it.id == shortcut.widget }
                val count = when (shortcut) {
                    Shortcut.Queue -> queue.count
                    Shortcut.Library -> library.tracks
                    else -> null
                }
                val action = if (editing) {
                    Modifier.toggleable(
                        value = tile?.hidden != true,
                        enabled = tile?.locked != true,
                        role = Role.Checkbox,
                    ) { show ->
                        val op = shortcut.visibility(portrait, layout.tiles, info?.default, show)
                        core.dispatch(Intent.Home(HomeIntent.Edit(op)))
                    }
                } else {
                    Modifier.clickable(role = Role.Button) {
                        open(if (shortcut == Shortcut.Library) RouteKind.Tracks.route(text = "library") else shortcut.destination.route())
                    }
                }
                ShortcutTile(
                    core, home, shortcut, tile, info, count, editing,
                    Modifier.weight(1f).fillMaxHeight(), action,
                )
            }
        }
    }
}

@Composable
private fun ShortcutTile(
    core: CoreClient,
    home: HomeSlice,
    shortcut: Shortcut,
    tile: Tile?,
    info: WidgetInfo?,
    count: Int?,
    editing: Boolean,
    modifier: Modifier,
    action: Modifier,
) {
    val palette = Tokens.colors
    val label = stringResource(shortcut.label)
    val accent = home.doc.skin.accent
    val picture = tile?.let { home.pictures[it.id] }
    val context = remember(core, tile, shortcut, info, home.skin, palette, accent, picture) {
        TileContext(core, tile ?: shortcut.defaultTile(), info, home.skin, 5f, false, palette, accent, picture)
    }
    val edge = tile?.style?.border ?: context.look.border
    val border = edge?.let { context.color(it.color) } ?: context.ink.copy(alpha = .24f)
    val sign: @Composable () -> Unit = {
        val size = Modifier.size(if (count == null) 24.dp else 38.dp)
        val emblem = context.emblem
        if (editing) {
            AppIcon(if (tile?.hidden == true) "eye-closed" else "eye", modifier = size, tint = context.ink)
        } else {
            Picture(context.emblemPicture, Fit.Contain, size, moving = false) {
                if (emblem != null && emblem.layers.isNotEmpty()) ArtworkLayers(context, emblem.layers, size)
                else AppIcon(shortcut.icon, modifier = size, tint = context.ink)
            }
        }
    }
    val title: @Composable () -> Unit = {
        Text(
            label,
            Modifier.clearAndSetSemantics {},
            style = if (count != null) Tokens.type.titleMedium else Tokens.type.labelSmall,
            fontWeight = FontWeight.Bold,
            color = context.ink,
            textAlign = TextAlign.Center,
        )
        if (editing && tile?.locked == true) Text(stringResource(R.string.lobby_locked), color = context.muted)
    }
    Box(
        modifier.clip(context.shape).drawWithCache {
            val fill = context.brush(size.width, size.height)
            onDrawBehind {
                drawRect(fill)
                if (count != null) {
                    val y = 2.dp.toPx()
                    drawLine(context.accent, Offset(12.dp.toPx(), y), Offset(40.dp.toPx(), y), y)
                }
            }
        }.border(1.dp, border, context.shape).then(action).semantics { contentDescription = label },
        contentAlignment = Alignment.Center,
    ) {
        if (count != null) {
            Row(
                Modifier.fillMaxWidth().heightIn(min = 86.dp).padding(12.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                sign()
                Column(Modifier.weight(1f), horizontalAlignment = Alignment.End) {
                    title()
                    Text(pluralStringResource(R.plurals.phone_lobby_songs, count, count), style = Tokens.type.bodySmall, color = context.muted)
                }
            }
        } else {
            Column(
                Modifier.heightIn(min = 66.dp).padding(4.dp),
                horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.spacedBy(4.dp, Alignment.CenterVertically),
            ) {
                sign()
                title()
            }
        }
    }
}
