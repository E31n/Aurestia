package dev.aurestia.home.blocks

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.tween
import androidx.compose.foundation.*
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsFocusedAsState
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.text.TextAutoSize
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.semantics.*
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp
import dev.aurestia.bridge.*
import dev.aurestia.design.AppIcon
import dev.aurestia.design.Cover
import dev.aurestia.design.Tokens
import dev.aurestia.home.stage.ArtworkLayers
import dev.aurestia.home.stage.Picture
import dev.aurestia.home.stage.TileContext
import kotlinx.coroutines.delay

@Composable
fun Blocks(context: TileContext, frame: WidgetFrame) {
    context.DrawNode(frame.root, Modifier.fillMaxSize())
}

private fun TileContext.press(id: String?) {
    if (id != null) core.dispatch(Intent.Widget(WidgetIntent.Press(tile.id, id)))
}

@Composable
private fun TileContext.DrawNode(node: Node, modifier: Modifier = Modifier) {
    val common = node.common
    val b = node.block
    val interactive = common.press != null || common.hold != null
    var m = modifier
    if (interactive || b is Block.Toggle || b is Block.Button || b is Block.Slider) {
        m = m.sizeIn(minWidth = 48.dp, minHeight = 48.dp)
    } else if (b is Block.Row && b.children.any { it.block is Block.Button || it.block is Block.Toggle }) {
        m = m.heightIn(min = 48.dp)
    }
    common.w?.let { m = m.width((it * unit).dp) }
    common.h?.let { m = m.height((it * unit).dp) }
    val input = if (interactive) remember { MutableInteractionSource() } else null
    val pressed = input?.collectIsPressedAsState()
    val focused = input?.collectIsFocusedAsState()
    val arrival = if (motion && common.enter != Enter.None) {
        val progress = remember { Animatable(0f) }
        LaunchedEffect(common.enter) { progress.animateTo(1f, tween(240)) }
        progress
    } else null
    val pulse = if (motion && common.pulse > 0f) meter(Live.Beat) else null
    if (interactive || common.opacity < 1 || common.dx != 0f || common.dy != 0f || common.turn != 0f ||
        arrival != null || pulse != null) {
        m = m.graphicsLayer {
            val fraction = arrival?.value ?: 1f
            val lift = if (motion && focused?.value == true) common.lift else 0f
            alpha = (common.opacity * fraction).coerceIn(0f, 1f)
            rotationZ = common.turn
            translationX = (unit * common.dx).dp.toPx()
            translationY = (unit * (common.dy - lift)).dp.toPx()
            val scale = if (motion && pressed?.value == true) .96f else 1f + (pulse?.value ?: 0f) * common.pulse * .06f
            scaleX = scale * (.96f + .04f * fraction)
            scaleY = scaleX
        }
    }
    if (common.round > 0) m = m.clip(RoundedCornerShape((common.round * unit).dp))
    else if (b is Block.Button) m = m.clip(Tokens.shapes.medium)
    common.fill?.let { m = m.background(color(it)) }
    common.label?.let { label -> m = m.semantics { contentDescription = label } }
    if (input != null) {
        m = m.combinedClickable(
            interactionSource = input, indication = LocalIndication.current, role = Role.Button,
            onLongClick = common.hold?.let { { press(it) } }, onClick = { press(common.press) },
        )
    }
    if (common.pad > 0) m = m.padding((common.pad * unit).dp)
    when (b) {
        is Block.Row -> {
            val gap = (b.gap * unit).dp
            val align = when (b.align) {
                Align.Center -> Alignment.CenterVertically
                Align.End -> Alignment.Bottom
                else -> Alignment.Top
            }
            val arrangement = when (b.justify) {
                Justify.Between -> Arrangement.SpaceBetween
                Justify.Center -> Arrangement.spacedBy(gap, Alignment.CenterHorizontally)
                Justify.End -> Arrangement.spacedBy(gap, Alignment.End)
                Justify.Start -> Arrangement.spacedBy(gap)
            }
            if (b.equalButtons()) {
                // Keep every action reachable even in a manually selected narrow classic tile.
                BoxWithConstraints(m) {
                    val count = b.children.size
                    val target = maxOf(48.dp, (maxWidth - gap * (count - 1)) / count)
                    Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(gap)) {
                        for (child in b.children) DrawNode(child, Modifier.width(target).fillMaxHeight())
                    }
                }
            } else Row(m, horizontalArrangement = arrangement, verticalAlignment = align) {
                for (child in b.children) {
                    var cm: Modifier = Modifier
                    if (child.common.grow > 0) cm = cm.weight(child.common.grow)
                    if (b.align == Align.Stretch && child.common.h == null) cm = cm.fillMaxHeight()
                    DrawNode(child, cm)
                }
            }
        }
        is Block.Column -> {
            val gap = (b.gap * unit).dp
            val align = when (b.align) {
                Align.Center -> Alignment.CenterHorizontally
                Align.End -> Alignment.End
                else -> Alignment.Start
            }
            val arrangement = when (b.justify) {
                Justify.Between -> Arrangement.SpaceBetween
                Justify.Center -> Arrangement.spacedBy(gap, Alignment.CenterVertically)
                Justify.End -> Arrangement.spacedBy(gap, Alignment.Bottom)
                Justify.Start -> Arrangement.spacedBy(gap)
            }
            Column(m, verticalArrangement = arrangement, horizontalAlignment = align) {
                for (child in b.children) {
                    var cm: Modifier = Modifier
                    if (child.common.grow > 0) cm = cm.weight(child.common.grow)
                    if (b.align == Align.Stretch && child.common.w == null) cm = cm.fillMaxWidth()
                    DrawNode(child, cm)
                }
            }
        }
        is Block.Stack -> Box(m, contentAlignment = Alignment.Center) {
            for (child in b.children) {
                val sized = child.block.hasIntrinsicSize()
                DrawNode(child, Modifier
                    .then(if (!sized && child.common.w == null) Modifier.fillMaxWidth() else Modifier)
                    .then(if (!sized && child.common.h == null) Modifier.fillMaxHeight() else Modifier))
            }
        }
        is Block.Grid -> {
            val count = b.columns.coerceIn(1, 64)
            val gap = (b.gap * unit).dp
            Column(m, verticalArrangement = Arrangement.spacedBy(gap)) {
                for (row in b.children.chunked(count)) {
                    Row(Modifier.fillMaxWidth().weight(1f), horizontalArrangement = Arrangement.spacedBy(gap)) {
                        for (child in row) DrawNode(child, Modifier.weight(1f).fillMaxHeight())
                        if (row.size < count) Spacer(Modifier.weight((count - row.size).toFloat()))
                    }
                }
            }
        }
        is Block.Scroll -> Column(m.heightIn(max = 2400.dp).verticalScroll(rememberScrollState())) {
            for (child in b.children) DrawNode(child, Modifier.fillMaxWidth())
        }
        is Block.Carousel -> Carousel(b, m)
        is Block.Text -> BlockText(b, m)
        is Block.Cover -> {
            val side = (b.size * unit).dp
            val limit = if (b.size > 0) Modifier.sizeIn(maxWidth = side, maxHeight = side) else Modifier
            Cover(core, b.of, m.wrapContentSize().then(limit), px = if (side > 100.dp || b.size <= 0) 512 else 192)
        }
        is Block.Picture -> Box(m.fillMaxSize()) {
            if (b.art is ArtState.Ready) Picture(b.art, b.fit, Modifier.fillMaxSize(), motion)
            else AppIcon("music-note", modifier = Modifier.align(Alignment.Center), tint = muted)
        }
        is Block.Icon -> {
            val size = m.wrapContentSize().size((b.size * unit).dp)
            if (b.name in batteryIcons) BatteryIcon(b.name, size, color(b.color))
            else AppIcon(iconName(b.name), modifier = size, tint = color(b.color))
        }
        is Block.Emblem -> {
            val sign = emblem
            val size = m.wrapContentSize().size((b.size * unit).dp)
            if (emblemPicture != null) Picture(emblemPicture, Fit.Contain, size, motion)
            else if (sign != null) ArtworkLayers(this, sign.layers, size)
            else AppIcon("aurestia-star", modifier = size, tint = accent)
        }
        is Block.Button -> BlockButton(b, m)
        is Block.Toggle -> BoundToggle(b, m)
        is Block.Slider -> BoundSlider(b, m)
        is Block.Stars -> Rating(b, m)
        is Block.Bar -> Bar(b, m)
        is Block.Ring -> Ring(b, m) { b.children.forEach { DrawNode(it) } }
        is Block.Chart -> Chart(b, m)
        is Block.Spectrum -> Visualizer(b, m)
        is Block.Lyric -> Lyric(b, m)
        Block.Space -> Spacer(m)
    }
}

@Composable
private fun TileContext.Carousel(block: Block.Carousel, modifier: Modifier) {
    val pages = block.children.size
    if (pages == 0) return
    val pager = rememberPagerState { pages }
    val pressed by pager.interactionSource.collectIsPressedAsState()
    LaunchedEffect(motion, block.everyS, pages, pressed) {
        if (motion && pages > 1 && !pressed && block.everyS > 0) {
            while (true) {
                delay((block.everyS * 1000).toLong().coerceAtLeast(1200))
                if (!pager.isScrollInProgress) pager.animateScrollToPage((pager.currentPage + 1) % pages)
            }
        }
    }
    Column(modifier.heightIn(max = 1600.dp)) {
        HorizontalPager(pager, Modifier.fillMaxWidth().weight(1f)) {
            DrawNode(block.children[it], Modifier.fillMaxSize())
        }
        if (pages > 1) Row(Modifier.align(Alignment.CenterHorizontally).padding(vertical = 4.dp),
            horizontalArrangement = Arrangement.spacedBy(4.dp)) {
            repeat(pages) { Spacer(Modifier.size(4.dp).background(if (it == pager.currentPage) ink else muted, CircleShape)) }
        }
    }
}

@Composable
private fun TileContext.BlockText(block: Block.Text, modifier: Modifier) {
    val value = when (val v = block.value) {
        is TextValue.Fixed -> v.value
        is TextValue.Live -> liveText(v.value)
    }
    val fonts = skin.fonts
    val role = block.role
    val font = tile.style.font ?: when (role) {
        TextRole.Display, TextRole.Title -> fonts.display
        TextRole.Numeral -> fonts.numeral
        TextRole.Label -> fonts.label ?: fonts.body
        else -> fonts.body
    }
    val base = when (role) {
        TextRole.Display -> 4f
        TextRole.Numeral -> 4.4f
        TextRole.Title -> 2.65f
        TextRole.Body -> 1.65f
        TextRole.Label -> 1.5f * fonts.labelScale
        TextRole.Mono -> 1.5f
    }
    val size = fontSizeFor(role, base * unit * block.scale * (tile.style.textScale ?: 1f))
    val style = when (role) {
        TextRole.Display, TextRole.Numeral -> Tokens.type.displaySmall
        TextRole.Title -> Tokens.type.titleMedium
        TextRole.Body -> Tokens.type.bodyMedium
        else -> Tokens.type.labelMedium
    }
    val family = when {
        role == TextRole.Mono || "mono" in font.family.lowercase() -> FontFamily.Monospace
        font.family.equals("serif", true) -> FontFamily.Serif
        else -> style.fontFamily
    }
    BasicText(
        value, modifier.wrapContentHeight(),
        style = style.copy(
            color = color(block.color), fontSize = size.sp, lineHeight = 1.18.em,
            fontFamily = family, fontWeight = FontWeight(font.weight.coerceIn(1, 1000)),
            letterSpacing = (fonts.tracking * unit).sp,
            textAlign = when (block.align) {
                TextAlign.Center -> androidx.compose.ui.text.style.TextAlign.Center
                TextAlign.End -> androidx.compose.ui.text.style.TextAlign.End
                TextAlign.Start -> androidx.compose.ui.text.style.TextAlign.Start
            },
        ),
        maxLines = block.lines.coerceAtLeast(1), overflow = TextOverflow.Ellipsis,
        // A truncated time or percentage can change its meaning.
        autoSize = if ((role == TextRole.Display || role == TextRole.Numeral) && size > 12f) {
            TextAutoSize.StepBased(minFontSize = 12.sp, maxFontSize = size.sp, stepSize = 1.sp)
        } else null,
    )
}

@Composable
private fun TileContext.BlockButton(b: Block.Button, modifier: Modifier) {
    val background = when (b.look) {
        ButtonLook.Filled -> accent
        ButtonLook.Soft -> accent.copy(alpha = .17f)
        ButtonLook.Plain -> Color.Transparent
    }
    val tint = if (b.look == ButtonLook.Filled) color("accentInk") else ink
    Row(modifier.defaultMinSize(48.dp, 48.dp).background(background, Tokens.shapes.medium)
        .padding(horizontal = 4.dp), verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(5.dp, Alignment.CenterHorizontally)) {
        b.icon?.let { AppIcon(iconName(it), modifier = Modifier.size(24.dp), tint = tint) }
        b.text?.let { Text(it, maxLines = 1, overflow = TextOverflow.Ellipsis, style = Tokens.type.labelLarge, color = tint) }
    }
}

internal fun iconName(name: String) = when (name) {
    "next" -> "skip-next"
    "previous", "prev" -> "skip-previous"
    "tuning", "tuning-2", "sliders" -> "tuning-3"
    "library", "albums" -> "music-library-2"
    "queue", "playlists" -> "playlist"
    "layers", "widgets" -> "widget-5"
    "volume", "volume-high" -> "volume-loud"
    "mute" -> "volume-cross"
    "clock", "recent" -> "history"
    "mixes", "sparkles" -> "stars-minimalistic"
    "like" -> "heart"
    "lyrics" -> "chat-square-quote"
    "downloads" -> "cloud-download"
    "radio", "spectrum" -> "soundwave"
    "more" -> "menu-dots"
    else -> name
}
