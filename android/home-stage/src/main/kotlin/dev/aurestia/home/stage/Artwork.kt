package dev.aurestia.home.stage

import android.content.BroadcastReceiver
import android.content.Context
import android.content.IntentFilter
import android.graphics.BitmapFactory
import android.graphics.ImageDecoder
import android.graphics.drawable.Animatable as MovingPicture
import android.graphics.drawable.BitmapDrawable
import android.graphics.drawable.Drawable
import android.hardware.Sensor
import android.hardware.SensorEvent
import android.hardware.SensorEventListener
import android.hardware.SensorManager
import android.os.Build
import android.os.PowerManager
import android.widget.ImageView
import androidx.compose.animation.core.*
import androidx.compose.foundation.*
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.AbsoluteAlignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.*
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.layout.ContentScale
import coil3.compose.AsyncImage
import androidx.compose.foundation.shape.CircleShape
import dev.aurestia.design.AppIcon
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.unit.dp
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.*
import androidx.compose.ui.viewinterop.AndroidView
import dev.aurestia.bridge.*
import dev.aurestia.design.Cover
import dev.aurestia.design.rememberCoverModel
import dev.aurestia.design.Tokens
import java.io.File
import kotlin.math.*
import kotlinx.coroutines.*

@Composable
internal fun motionAllowed(active: Boolean): Boolean {
    val context = LocalContext.current
    val power = remember(context) { context.getSystemService(PowerManager::class.java) }
    var saving by remember { mutableStateOf(power?.isPowerSaveMode == true) }
    DisposableEffect(context, active) {
        val receiver = object : BroadcastReceiver() {
            override fun onReceive(context: Context, intent: android.content.Intent) {
                saving = power?.isPowerSaveMode == true
            }
        }
        if (active) {
            saving = power?.isPowerSaveMode == true
            context.registerReceiver(receiver, IntentFilter(PowerManager.ACTION_POWER_SAVE_MODE_CHANGED))
        }
        onDispose { if (active) context.unregisterReceiver(receiver) }
    }
    return active && !saving && !Tokens.reduceMotion && LocalWindowInfo.current.isWindowFocused
}

@Composable
internal fun tilt(enabled: Boolean): State<Offset> {
    val context = LocalContext.current
    val shift = remember { mutableStateOf(Offset.Zero) }
    DisposableEffect(context, enabled) {
        val sensors = context.getSystemService(SensorManager::class.java)
        val sensor = if (enabled) sensors?.getDefaultSensor(Sensor.TYPE_GAME_ROTATION_VECTOR) else null
        val listener = object : SensorEventListener {
            val matrix = FloatArray(9)
            var rest: Offset? = null
            override fun onAccuracyChanged(sensor: Sensor?, accuracy: Int) = Unit
            override fun onSensorChanged(event: SensorEvent) {
                SensorManager.getRotationMatrixFromVector(matrix, event.values)
                val point = Offset(matrix[6], -matrix[7])
                val delta = (point - (rest ?: point)) * 3f
                if (rest == null) rest = point
                val target = Offset(delta.x.coerceIn(-1f, 1f), delta.y.coerceIn(-1f, 1f))
                shift.value += (target - shift.value) * .13f
            }
        }
        if (sensor != null) sensors?.registerListener(listener, sensor, SensorManager.SENSOR_DELAY_GAME)
        onDispose {
            if (sensor != null) sensors?.unregisterListener(listener)
            shift.value = Offset.Zero
        }
    }
    return shift
}

// Only open the path the engine resolved. A link in a document is never a decode source.
private fun decode(context: Context, path: String, limit: Int): Drawable? {
    if (Build.VERSION.SDK_INT >= 28) {
        return ImageDecoder.decodeDrawable(ImageDecoder.createSource(File(path))) { decoder, info, _ ->
            val edge = maxOf(info.size.width, info.size.height)
            if (edge > limit) decoder.setTargetSampleSize(ceil(edge.toDouble() / limit).toInt())
            decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
        }
    }
    val opts = BitmapFactory.Options().apply { inJustDecodeBounds = true }
    BitmapFactory.decodeFile(path, opts)
    opts.inJustDecodeBounds = false
    opts.inSampleSize = 1
    while (maxOf(opts.outWidth, opts.outHeight) / opts.inSampleSize > limit) opts.inSampleSize *= 2
    return BitmapFactory.decodeFile(path, opts)?.let { BitmapDrawable(context.resources, it) }
}

@Composable
fun Picture(art: ArtState?, fit: Fit, modifier: Modifier, moving: Boolean, limit: Int = 768,
            fallback: @Composable () -> Unit = {}) {
    if (art !is ArtState.Ready) return fallback()
    val context = LocalContext.current
    val picture by produceState<Drawable?>(null, art.path, limit) {
        value = null
        value = withContext(Dispatchers.IO) {
            try { decode(context, art.path, limit) }
            catch (e: CancellationException) { throw e }
            catch (_: Exception) { null }
        }
    }
    val drawable = picture ?: return fallback()
    AndroidView(factory = { ImageView(it) }, modifier = modifier, update = {
        it.scaleType = if (fit == Fit.Cover) ImageView.ScaleType.CENTER_CROP else ImageView.ScaleType.FIT_CENTER
        it.setImageDrawable(drawable)
    })
    DisposableEffect(drawable, moving) {
        val animation = drawable as? MovingPicture
        if (moving) animation?.start()
        onDispose { animation?.stop() }
    }
}

@Composable
private fun SceneFallback(core: CoreClient, cover: CoverId?) {
    val model = rememberCoverModel(core, cover, 1024)
    var failed by remember(model) { mutableStateOf(false) }
    AsyncImage(
        model = if (failed || model == null) R.drawable.lobby_default else model,
        contentDescription = null,
        modifier = Modifier.fillMaxSize(),
        contentScale = ContentScale.Crop,
        onError = { failed = true },
    )
}

@Composable
internal fun Backdrop() {
    val c = Tokens.colors
    Canvas(Modifier.fillMaxSize()) {
        drawRect(Brush.linearGradient(listOf(c.accentSoft, c.background, c.surface)))
        drawCircle(Brush.radialGradient(listOf(c.accent.copy(alpha = .34f), Color.Transparent),
            Offset(size.width * .3f, size.height * .28f), size.minDimension * .86f),
            size.maxDimension, center)
        drawCircle(c.viz2.copy(alpha = .11f), size.minDimension * .36f, Offset(size.width * .86f, size.height * .65f))
    }
}

@Composable
internal fun Weather(home: HomeSlice, motion: Boolean) {
    val c = Tokens.colors
    val effects = home.doc.scene.effects
    val time = if (motion && effects.isNotEmpty()) rememberInfiniteTransition(label = "weather").animateFloat(
        0f, 1f, infiniteRepeatable(tween(14000, easing = LinearEasing)), label = "drift") else null
    if (effects.isNotEmpty()) Canvas(Modifier.fillMaxSize()) {
        for (effect in effects) {
            val t = time?.value ?: 0f
            val color = when (effect.effect) {
                EffectKind.Embers, EffectKind.Sparks -> c.warning
                EffectKind.Petals -> c.viz2
                else -> Color.White
            }.copy(alpha = (.29f * effect.amount).coerceIn(0f, .75f))
            if (effect.effect == EffectKind.Strings) {
                repeat(5) { band ->
                    val y = size.height * (.4f + band * .025f)
                    drawLine(color, Offset(0f, y), Offset(size.width * .8f, y + 15.dp.toPx() * sin(t * 6.283f + band)))
                }
            } else repeat(if (effect.effect == EffectKind.Grain) 350 else 64) { i ->
                val x = ((i * .618034f + .02f * cos(t * 6.283f + i) + 1f) % 1f) * size.width
                val y = (i * .343f + t * (1 + i % 3)) % 1f * size.height
                when (effect.effect) {
                    EffectKind.Scanlines -> drawLine(color, Offset(0f, i * size.height / 64), Offset(size.width, i * size.height / 64))
                    EffectKind.Rain, EffectKind.Shards -> drawLine(color, Offset(x, y), Offset(x - 3.dp.toPx(), y + 12.dp.toPx()))
                    EffectKind.Embers, EffectKind.Sparks -> drawCircle(color, 1.4.dp.toPx(), Offset(x, size.height - y))
                    else -> drawCircle(color, if (effect.effect == EffectKind.Grain) 1f else (1 + i % 3).dp.toPx(), Offset(x, y))
                }
            }
        }
    }
}

@Composable
internal fun ArtLayer(
    core: CoreClient, home: HomeSlice, foreground: Boolean, motion: Boolean, shift: State<Offset>,
    framed: Boolean = false,
) {
    val hero = if (foreground) home.doc.hero ?: return else null
    val scene = home.doc.scene
    val base = if (foreground) home.hero else home.scene
    val ref = hero?.art ?: scene.art
    val reactions = hero?.reactions ?: scene.reactions
    val playback by core.playback.collectAsState()
    val playing = playback.status == PlayStatus.Playing
    val state = if (playing) Trigger.Playing else Trigger.Paused
    var response by remember(reactions) { mutableStateOf<Reaction?>(null) }
    val scope = rememberCoroutineScope()
    var dismissal by remember { mutableStateOf<Job?>(null) }
    fun respond(reaction: Reaction, deliberate: Boolean) {
        if (deliberate) reaction.action?.let { core.dispatch(Intent.Home(HomeIntent.Act(it))) }
        reaction.sound?.let { core.dispatch(Intent.Home(HomeIntent.Sound(it))) }
        dismissal?.cancel()
        response = reaction
        dismissal = scope.launch { delay(2400); response = null }
    }
    var previous by remember { mutableStateOf(playback.track?.id) }
    var liked by remember { mutableStateOf(playback.track?.state?.liked == true) }
    LaunchedEffect(reactions) { reactions.find { it.`when` == Trigger.Open }?.let { respond(it, false) } }
    LaunchedEffect(playback.track?.id, playback.track?.state?.liked) {
        val next = playback.track
        val trigger = when {
            previous != next?.id -> Trigger.Song
            !liked && next?.state?.liked == true -> Trigger.Like
            else -> null
        }
        previous = next?.id
        liked = next?.state?.liked == true
        reactions.find { it.`when` == trigger }?.let { respond(it, false) }
    }
    val answer = response ?: reactions.find { it.`when` == state }
    val prefix = if (foreground) "hero" else "scene"
    val clip = answer?.clip?.let { home.pictures["$prefix/${reactions.indexOf(answer)}"] as? ArtState.Ready }
    val art = clip ?: base
    val cover = if (ref == ArtRef.Cover) playback.track?.cover else null
    val ratio = (art as? ArtState.Ready)?.let { it.width.toFloat() / it.height.coerceAtLeast(1) }
        ?: if (hero == null && cover == null) 16f / 9f else 1f
    val parallax = (hero?.parallax ?: scene.parallax) * home.doc.motion.gyro
    val idle = if (motion && hero != null && hero.idle != Idle.Still) {
        rememberInfiniteTransition(label = "idle").animateFloat(-1f, 1f,
            infiniteRepeatable(tween(2700), androidx.compose.animation.core.RepeatMode.Reverse), label = "breathe")
    } else null
    val reactionMotion = remember { Animatable(0f) }
    LaunchedEffect(response, motion) {
        reactionMotion.snapTo(0f)
        if (motion && response?.gesture != null) reactionMotion.animateTo(1f, tween(520))
    }
    BoxWithConstraints(Modifier.fillMaxSize().clipToBounds()) {
        val fill = scene.fit == Fit.Cover
        val record = hero != null && art !is ArtState.Ready && cover == null
        val portrait = maxHeight > maxWidth
        val h = (if (record) {
            if (framed) minOf(maxWidth, maxHeight) * .78f else minOf(maxWidth * .56f, maxHeight * .32f)
        } else if (hero != null) maxHeight * hero.height else {
            val byWidth = maxWidth / ratio.coerceAtLeast(.01f)
            (if (fill) maxOf(byWidth, maxHeight) else minOf(byWidth, maxHeight)) * scene.scale
        }).coerceIn(1.dp, 4096.dp)
        val w = (h * ratio.coerceIn(.05f, 20f)).coerceIn(1.dp, 4096.dp)
        val x = when {
            hero == null -> (maxWidth - w) * scene.focal.x
            framed -> (maxWidth - w) / 2
            record && portrait -> maxWidth * .61f - w / 2
            else -> maxWidth * hero.anchor.x - w / 2
        }
        val y = when {
            hero == null -> (maxHeight - h) * scene.focal.y
            record && framed -> (maxHeight - h) / 2
            record -> maxHeight * (if (portrait) .29f else .42f) - h / 2
            else -> maxHeight * hero.anchor.y - h
        }
        val gestures = reactions.filter { it.`when` in listOf(Trigger.Tap, Trigger.Double, Trigger.Hold) }
        val touch = if (gestures.isNotEmpty()) {
            val label = stringResource(if (foreground) R.string.stage_character else R.string.stage_background)
            val tap = stringResource(R.string.stage_tap)
            val double = stringResource(R.string.stage_double)
            val hold = stringResource(R.string.stage_hold)
            Modifier.semantics {
                contentDescription = label
                customActions = gestures.mapIndexed { index, reaction ->
                    val gesture = when (reaction.`when`) {
                        Trigger.Double -> double
                        Trigger.Hold -> hold
                        else -> tap
                    }
                    CustomAccessibilityAction("$gesture ${index + 1}") { respond(reaction, true); true }
                }
            }.pointerInput(reactions, core) {
                fun hit(trigger: Trigger, at: Offset) {
                    val px = at.x / size.width
                    val py = at.y / size.height
                    reactions.filter { r ->
                        val s = r.spot
                        r.`when` == trigger && (s == null || (px in s.x..(s.x + s.w) && py in s.y..(s.y + s.h)))
                    }.minByOrNull { it.spot?.let { s -> s.w * s.h } ?: 2f }?.let { respond(it, true) }
                }
                detectTapGestures(
                    onTap = { hit(Trigger.Tap, it) },
                    onDoubleTap = if (reactions.any { it.`when` == Trigger.Double }) ({ p -> hit(Trigger.Double, p) }) else null,
                    onLongPress = if (reactions.any { it.`when` == Trigger.Hold }) ({ p -> hit(Trigger.Hold, p) }) else null,
                )
            }
        } else Modifier
        Box(Modifier.absoluteOffset(x, y).wrapContentSize(AbsoluteAlignment.TopLeft, unbounded = true)
            .size(w, h).graphicsLayer {
                val drift = shift.value * (size.minDimension * parallax)
                val breath = (idle?.value ?: 0f) * home.doc.motion.idle
                val wave = sin(reactionMotion.value * PI.toFloat())
                translationX = drift.x + if (response?.gesture == Gesture.Shake) 9.dp.toPx() * sin(reactionMotion.value * 12.566f) else 0f
                translationY = drift.y - if (response?.gesture == Gesture.Hop) 16.dp.toPx() * wave else 0f
                rotationZ = if (hero?.idle == Idle.Sway) breath * 1.6f else 0f
                scaleX = if (hero?.flip == true && !record) -1f else 1f
                scaleY = 1f + breath * .009f - if (response?.gesture == Gesture.Nod) wave * .05f else 0f
            }.then(touch).then(if (hero == null && scene.blur > 0f) Modifier.blur(scene.blur.coerceAtMost(64f).dp) else Modifier)) {
            Picture(art, Fit.Cover, Modifier.fillMaxSize(), motion, 2048) {
                if (hero == null) SceneFallback(core, cover)
                else if (cover != null) Cover(core, cover, Modifier.fillMaxSize(), px = 1024)
                else if (record) Record(core, playback.track?.cover)
            }
        }
        if (hero == null) {
            Box(Modifier.fillMaxSize().background(Color.Black.copy(alpha = scene.dim.coerceIn(0f, 1f))))
            Weather(home, motion)
        }
        answer?.say?.let {
            Surface(Modifier.align(Alignment.Center).padding(24.dp), shape = Tokens.shapes.large) {
                Text(it, Modifier.padding(16.dp), maxLines = 4)
            }
        }
    }
}

@Composable
private fun Record(core: CoreClient, cover: CoverId?) {
    val colors = Tokens.colors
    Box(Modifier.fillMaxSize().shadow(16.dp, CircleShape).clip(CircleShape), contentAlignment = Alignment.Center) {
        Canvas(Modifier.fillMaxSize()) {
            drawCircle(Color(0xFF171721))
            for (i in 19..48) drawCircle(Color.White.copy(alpha = .10f), size.width * i / 100, style = Stroke(1f))
            val glint = Color.White.copy(alpha = .22f)
            drawCircle(Brush.sweepGradient(listOf(Color.Transparent, glint, Color.Transparent, glint, Color.Transparent)))
            drawCircle(colors.accent, size.width * .19f)
        }
        if (cover != null) Cover(core, cover, Modifier.fillMaxSize(.38f).clip(CircleShape))
        else AppIcon("aurestia-star", modifier = Modifier.fillMaxSize(.2f), tint = colors.accentInk)
    }
}
