package dev.aurestia.home.stage

import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.grid.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.*
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.*
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.zIndex
import dev.aurestia.bridge.*
import dev.aurestia.design.AppIcon
import dev.aurestia.design.FrostedSurface
import dev.aurestia.design.Tokens
import kotlin.math.round

typealias BlockDrawer = @Composable (TileContext, WidgetFrame) -> Unit

@Composable
private fun stageTilt(doc: HomeDoc, motion: Boolean) =
    tilt(motion && doc.motion.gyro > 0 && (doc.scene.parallax > 0 || (doc.hero?.parallax ?: 0f) > 0))

/** The phone draws its own controls over the same scene, without mounting any document widgets. */
@Composable
fun LobbyArtwork(core: CoreClient, home: HomeSlice, active: Boolean, modifier: Modifier = Modifier) {
    val motion = motionAllowed(active)
    val shift = stageTilt(home.doc, motion)
    Box(modifier.clipToBounds()) {
        Backdrop()
        ArtLayer(core, home, false, motion, shift)
        ArtLayer(core, home, true, motion, shift)
    }
}

@Composable
fun LobbyStage(
    core: CoreClient,
    home: HomeSlice,
    portrait: Boolean,
    spacious: Boolean,
    hidden: Boolean,
    active: Boolean,
    modifier: Modifier = Modifier,
    blocks: BlockDrawer,
) {
    val doc = home.doc
    val layout = if (portrait) doc.layouts.portrait else doc.layouts.landscape
    val tiles = remember(layout) { layout.visibleTiles() }
    val motion = motionAllowed(active)
    val shift = stageTilt(doc, motion)
    val widgets by core.widgets.collectAsState()
    val installed = remember(widgets.installed) { widgets.installed.associateBy { it.id } }
    val density = LocalDensity.current
    val heroIndex = layout.heroIndex.coerceIn(0, layout.tiles.size)
    BoxWithConstraints(modifier.clipToBounds().semantics { isTraversalGroup = true }) {
        val width = maxWidth.value
        val height = maxHeight.value
        val unit = projectionUnit(portrait, width, height)
        if (unit <= 0f) return@BoxWithConstraints
        val reflow = if (spacious && !hidden && active) {
            spaciousLayout(portrait, width, height, doc.hero?.anchor?.x ?: doc.scene.focal.x, density.fontScale)
        } else null
        val frosted = tiles.any { (_, tile) ->
            val look = home.skin.looks[tile.style.variant] ?: home.skin.looks[Variant.Tile]
            tile.style.frosted ?: look?.frosted ?: false
        }
        FrostedSurface(frosted && !hidden && active) { source, glass ->
            Box(Modifier.fillMaxSize().then(source)) {
                Backdrop()
                ArtLayer(core, home, false, motion, shift)
                if (reflow != null) {
                    Box(Modifier.frame(reflow.artwork)) {
                        ArtLayer(core, home, true, motion, shift, framed = true)
                    }
                } else if (heroIndex == 0 || hidden || !active) {
                    ArtLayer(core, home, true, motion, shift)
                }
            }
            if (hidden || !active) return@FrostedSurface
            if (reflow != null) {
                key(doc.id, portrait) {
                    val scroll = rememberLazyGridState()
                    val ordered = remember(tiles) { spaciousOrder(tiles) }
                    LazyVerticalGrid(
                        state = scroll,
                        columns = GridCells.Fixed(reflow.columns), modifier = Modifier.frame(reflow.grid).clipToBounds(),
                        contentPadding = PaddingValues(reflow.inset.dp),
                        horizontalArrangement = Arrangement.spacedBy(reflow.gap.dp),
                        verticalArrangement = Arrangement.spacedBy(reflow.gap.dp),
                    ) {
                        itemsIndexed(ordered, key = { _, tile -> tile.id }) { index, tile ->
                            val info = installed[tile.widget]
                            val card = spaciousCard(tile, info?.default?.h, reflow.cellWidth, density.fontScale)
                            // A moving sheet would resample the source on every scroll frame.
                            val sheet = if (scroll.isScrollInProgress) Modifier.background(Tokens.colors.sheetStrong) else glass
                            StageTile(core, home, tile, info, index, card.unit, sheet, motion,
                                Modifier.fillMaxWidth().height(card.height.dp), blocks)
                        }
                    }
                }
            } else {
                if (heroIndex > 0) Box(Modifier.fillMaxSize().zIndex(heroIndex - .5f)) {
                    ArtLayer(core, home, true, motion, shift)
                }
                val placed = remember(layout, portrait, width, height) { project(layout, portrait, width, height) }
                for ((tile, index, r) in placed) key(tile.id) {
                    StageTile(core, home, tile, installed[tile.widget], index, unit, glass, motion,
                        Modifier.zIndex(index.toFloat()).frame(r), blocks)
                }
            }
        }
    }
}

private fun Modifier.frame(r: Rect) = absoluteOffset(r.x.dp, r.y.dp).size(r.w.dp, r.h.dp)

@Composable
private fun StageTile(
    core: CoreClient, home: HomeSlice, tile: Tile, info: WidgetInfo?, index: Int, unit: Float,
    glass: Modifier, motion: Boolean, modifier: Modifier, blocks: BlockDrawer,
) {
    val palette = Tokens.colors
    val picture = home.pictures[tile.id]
    val context = remember(core, tile, info, home.skin, unit, motion, palette, home.doc.skin.accent, picture) {
        TileContext(core, tile, info, home.skin, unit, motion, palette, home.doc.skin.accent, picture)
    }
    val style = tile.style
    val look = context.look
    val border = style.border ?: look.border
    val pad = ((style.pad ?: 0f) * unit).coerceAtLeast(0f).dp
    val shadow = ((style.shadow ?: look.shadow) * unit).coerceIn(0f, 48f).dp
    val decorations = home.skin.ornaments[style.variant].orEmpty()
    BoxWithConstraints(modifier.semantics { isTraversalGroup = true; traversalIndex = index.toFloat() }) {
        val w = maxWidth
        val h = maxHeight
        val density = LocalDensity.current
        val background = remember(context, w, h, density) {
            with(density) { context.brush(w.toPx(), h.toPx()) }
        }
        val events = tile.actions
        fun act(action: Action?) {
            if (action != null) core.dispatch(Intent.Home(HomeIntent.Act(action)))
        }
        val actions = if (events.tap != null || events.hold != null || events.double != null) {
            val more = stringResource(R.string.stage_more)
            Modifier.combinedClickable(
                role = Role.Button, onClickLabel = info?.name,
                onClick = { act(events.tap) },
                onLongClick = events.hold?.let { { act(it) } },
                onLongClickLabel = if (events.hold != null) more else null,
                onDoubleClick = events.double?.let { { act(it) } },
            ).semantics {
                events.double?.let { customActions = listOf(CustomAccessibilityAction(more) { act(it); true }) }
            }
        } else Modifier
        val glow = look.glow
        Box(Modifier.fillMaxSize().graphicsLayer { alpha = (style.opacity ?: 1f).coerceIn(0f, 1f) }
            .shadow(shadow, context.shape).clip(context.shape)
            .then(if (context.frosted) glass else Modifier)
            .then(if (context.frosted && context.fill == Paint.Solid("sheet")) Modifier else Modifier.background(background))
            .then(if (glow != null && glow.width > 0) Modifier.border((glow.width * unit).dp,
                context.color(glow.color).copy(alpha = .16f), context.shape) else Modifier)
            .then(if (border != null && border.width > 0) Modifier.border((border.width * unit).dp,
                context.color(border.color), context.shape) else Modifier).then(actions)) {
            if (context.emblemPicture == null) Picture(picture, Fit.Cover, Modifier.fillMaxSize(), motion)
            for (ornament in decorations) if (!ornament.outside) OrnamentView(context, ornament)
            val inset = minOf(pad, w / 4, h / 4)
            Box(Modifier.fillMaxSize().padding(inset)) {
                val width = round((w - inset * 2).value / unit * 10) / 10
                val height = round((h - inset * 2).value / unit * 10) / 10
                if (width > 0 && height > 0) {
                    val direction = LocalLayoutDirection.current
                    val mirror = style.mirror ?: look.mirror
                    val reading = if (!mirror) direction else if (direction == LayoutDirection.Ltr) LayoutDirection.Rtl else LayoutDirection.Ltr
                    CompositionLocalProvider(LocalLayoutDirection provides reading) {
                        MountedWidget(context, width, height, blocks)
                    }
                }
            }
        }
        for (ornament in decorations) if (ornament.outside) OrnamentView(context, ornament)
    }
}

@Composable
private fun BoxScope.OrnamentView(context: TileContext, ornament: Ornament) {
    val u = context.unit
    val mirror = context.tile.style.mirror ?: context.look.mirror
    val x = when (ornament.at.x) { PinX.Right -> 1f; PinX.Center -> 0f; else -> -1f }
    val y = when (ornament.at.y) { PinY.Bottom -> 1f; PinY.Middle -> 0f; else -> -1f }
    val alignment = when {
        y < 0 -> if (x < 0) Alignment.TopStart else if (x > 0) Alignment.TopEnd else Alignment.TopCenter
        y > 0 -> if (x < 0) Alignment.BottomStart else if (x > 0) Alignment.BottomEnd else Alignment.BottomCenter
        else -> if (x < 0) Alignment.CenterStart else if (x > 0) Alignment.CenterEnd else Alignment.Center
    }
    ArtworkLayers(context, ornament.layers, Modifier.align(alignment)
        .absoluteOffset((ornament.offset.x * u).dp, (ornament.offset.y * u).dp)
        .size((ornament.size.w * u).dp, (ornament.size.h * u).dp)
        .graphicsLayer { scaleX = if (mirror) -1f else 1f })
}

@Composable
private fun MountedWidget(context: TileContext, width: Float, height: Float, blocks: BlockDrawer) {
    val core = context.core
    val tile = context.tile
    val info = context.info
    val available = if (info == null) core.widgets.value.installed.isEmpty() else info.state == WidgetState.Ready
    var mounted by remember(core, tile.id, tile.widget, available) { mutableStateOf(false) }
    if (available) {
        // Resizing reuses the instance. Only leaving composition or replacing the
        // widget unmounts it, so scroll, script and carousel state survive relayout.
        DisposableEffect(core, tile.id, tile.widget) {
            onDispose { core.dispatch(Intent.Widget(WidgetIntent.Unmount(tile.id))) }
        }
        LaunchedEffect(core, tile.id, tile.widget, tile.config, width, height, info) {
            core.dispatch(Intent.Widget(WidgetIntent.Mount(tile.id, tile.widget, width, height, context.config)))
            mounted = true
        }
    }
    val flow = if (mounted && available) remember(core, tile.id, tile.widget) { core.frame(tile.id) } else null
    val frame = flow?.collectAsState()?.value
    if (frame != null && (frame.revision != 0L || frame.root.block != Block.Space)) {
        CompositionLocalProvider(LocalContentColor provides context.ink) { blocks(context, frame) }
    } else {
        val loading = available && (!mounted || info != null)
        val label = stringResource(if (loading) R.string.stage_loading else R.string.stage_unavailable,
            info?.name ?: tile.widget)
        Row(Modifier.fillMaxSize().padding(horizontal = 8.dp), verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.CenterHorizontally)) {
            AppIcon(if (loading) "widget-5" else "danger-circle", null, Modifier.size(20.dp), context.muted)
            Text(label, color = context.ink, style = Tokens.type.labelMedium, maxLines = 2, overflow = TextOverflow.Ellipsis)
        }
    }
}
