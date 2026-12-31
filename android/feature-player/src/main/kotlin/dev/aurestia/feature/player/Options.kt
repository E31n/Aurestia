package dev.aurestia.feature.player

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.*
import androidx.compose.ui.unit.dp
import dev.aurestia.bridge.*
import dev.aurestia.design.*
import dev.aurestia.live.*
import kotlin.math.roundToInt
import kotlinx.serialization.json.*

private val visualizerKey = SettingKey.Ui("visualizer")
// Other platforms can retain their own look fields when a phone edits the shared setup.
private val lookJson = Json(contractJson) {
    ignoreUnknownKeys = true
    encodeDefaults = true
}

internal val SpectrumStyle.label: Int
    get() = when (this) {
        SpectrumStyle.Bars -> R.string.visualizer_bars
        SpectrumStyle.Ring -> R.string.visualizer_ring
        SpectrumStyle.Wave -> R.string.visualizer_wave
        SpectrumStyle.Halo -> R.string.visualizer_halo
    }

private val SpectrumColorStyle.label: Int
    get() = when (this) {
        SpectrumColorStyle.Tonal -> R.string.visualizer_tonal
        SpectrumColorStyle.Vibrant -> R.string.visualizer_vibrant
        SpectrumColorStyle.Expressive -> R.string.visualizer_expressive
        SpectrumColorStyle.Faithful -> R.string.visualizer_faithful
        SpectrumColorStyle.Mono -> R.string.visualizer_mono
    }

private val rotatingStyles = listOf("ring", "spokes", "halo")

private fun JsonObject.rotates() = (get("rotate") as? JsonPrimitive)?.booleanOrNull == true

private fun JsonObject?.rotation(): Boolean {
    val active = (this?.get("style") as? JsonPrimitive)?.content?.lowercase()
    val setups = this?.get("setups") as? JsonObject ?: return false
    // Match desktop's tie breaker for older installations with separate rotation switches.
    if (active != null && active in rotatingStyles) {
        (setups[active] as? JsonObject)?.let { return it.rotates() }
    }
    return rotatingStyles.any { (setups[it] as? JsonObject)?.rotates() == true }
}

private fun JsonObject?.defaultBars() = when ((this?.get("density") as? JsonPrimitive)?.content) {
    "few" -> 32
    "many" -> 96
    else -> 64
}

private fun JsonObject?.defaultGain() = when ((this?.get("sensitivity") as? JsonPrimitive)?.content) {
    "calm" -> 70
    "strong" -> 145
    else -> 100
}

internal fun readSpectrum(value: JsonObject?, requested: SpectrumStyle? = null): SpectrumSettings {
    val active = SpectrumStyle.entries.firstOrNull {
        it.name.equals((value?.get("style") as? JsonPrimitive)?.content, true)
    } ?: SpectrumStyle.Ring
    val style = requested ?: active
    val setup = (value?.get("setups") as? JsonObject)?.get(style.name.lowercase()) as? JsonObject
    val look = setup?.get("look")?.let { runCatching { lookJson.decodeFromJsonElement<SpectrumLook>(it) }.getOrNull() }
    fun color(source: JsonObject?) = SpectrumColorStyle.entries.firstOrNull {
        it.name.equals((source?.get("colorStyle") as? JsonPrimitive)?.content, true)
    }
    // The active selection follows desktop, while switching back restores each Android setup.
    val selected = if (style == active) color(value) ?: color(setup) else color(setup) ?: color(value)
    return SpectrumSettings(
        style, (setup?.get("bars") as? JsonPrimitive)?.intOrNull ?: value.defaultBars(),
        ((setup?.get("gain") as? JsonPrimitive)?.intOrNull ?: value.defaultGain()) / 100f, look ?: SpectrumLook(),
        selected ?: SpectrumColorStyle.Tonal,
        (value?.get("blurredBackground") as? JsonPrimitive)?.booleanOrNull ?: true,
        style.circular && value.rotation(),
    )
}

private fun saveSetup(previous: JsonElement?, next: SpectrumSettings): JsonObject {
    val old = (previous as? JsonObject).orEmpty()
    val look = (old["look"] as? JsonObject).orEmpty() + lookJson.encodeToJsonElement(next.look).jsonObject
    return buildJsonObject {
        for ((key, value) in old) put(key, value)
        put("bars", next.bars)
        put("gain", (next.sensitivity * 100).roundToInt())
        put("look", JsonObject(look))
        put("colorStyle", next.colorStyle.name.lowercase())
        if (next.style.circular) put("rotate", next.rotate)
    }
}

internal fun saveSpectrum(prefs: JsonObject, next: SpectrumSettings): JsonObject {
    val name = next.style.name.lowercase()
    val setups = (prefs["setups"] as? JsonObject).orEmpty().toMutableMap()
    val active = (prefs["style"] as? JsonPrimitive)?.content?.lowercase()
    if ("colorStyle" in prefs && active != null && active != name && SpectrumStyle.entries.any { it.name.lowercase() == active }) {
        val existing = setups[active] as? JsonObject
        val current = readSpectrum(prefs)
        setups[active] = if (existing == null) saveSetup(null, current)
            else JsonObject(existing + ("colorStyle" to JsonPrimitive(current.colorStyle.name.lowercase())))
    }
    setups[name] = saveSetup(setups[name], next)
    val previousRotation = prefs.rotation()
    val rotate = if (next.style.circular) next.rotate else previousRotation
    for (style in rotatingStyles) {
        val existing = setups[style] as? JsonObject
        // Resolve legacy conflicts before another style becomes the active tie breaker.
        if (rotate == previousRotation && (existing == null || existing.rotates() == rotate)) continue
        setups[style] = buildJsonObject {
            // Desktop requires bars and gain even for a style Android cannot draw.
            put("bars", prefs.defaultBars())
            put("gain", prefs.defaultGain())
            for ((key, value) in existing.orEmpty()) put(key, value)
            put("rotate", rotate)
        }
    }
    return JsonObject(prefs + mapOf(
        "style" to JsonPrimitive(name),
        "setups" to JsonObject(setups),
        "colorStyle" to JsonPrimitive(next.colorStyle.name.lowercase()),
        "blurredBackground" to JsonPrimitive(next.blurredBackground),
    ))
}

@Composable
internal fun rememberSpectrumSettings(core: CoreClient) = remember(core) {
    mutableStateOf(readSpectrum(core.settings.value.values[visualizerKey] as? JsonObject))
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun PlayerOptions(core: CoreClient, playback: PlaybackSlice, layout: PlayerLayout, choose: (PlayerLayout) -> Unit,
                           outputOnly: Boolean, nerds: Boolean, showNerds: (Boolean) -> Unit,
                           stage: MutableState<SpectrumSettings>, close: () -> Unit) {
    ModalBottomSheet(onDismissRequest = close, containerColor = Tokens.colors.surface) {
        Column(Modifier.verticalScroll(rememberScrollState()).padding(horizontal = 24.dp, vertical = 12.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp)) {
            if (outputOnly) {
                Text(stringResource(R.string.player_audio_info), style = Tokens.type.titleLarge)
                val details = nerdLine(playback)
                if (details.isNotBlank()) Text(details, style = Tokens.type.bodyMedium, color = Tokens.colors.inkMuted)
            } else {
                Text(stringResource(R.string.player_layout), style = Tokens.type.titleLarge)
                Segmented(PlayerLayout.entries.map { stringResource(it.label) }, layout.ordinal) {
                    choose(PlayerLayout.entries[it])
                    close()
                }
                val speeds = (listOf(.5f, .75f, 1f, 1.25f, 1.5f, 1.75f, 2f) + playback.dsp.speed).distinct().sorted()
                Choice(R.string.player_speed, speeds.map { stringResource(R.string.player_speed_value, it) },
                    speeds.indexOf(playback.dsp.speed)) { core.control(PlaybackIntent.SetSpeed(speeds[it])) }
                val modes = listOf(SleepMode.Off, SleepMode.After(15), SleepMode.After(30), SleepMode.After(60),
                    SleepMode.EndOfTrack, SleepMode.EndOfQueue)
                Choice(R.string.player_timer, modes.map {
                    when (it) {
                        SleepMode.Off -> stringResource(R.string.player_off)
                        SleepMode.EndOfTrack -> stringResource(R.string.player_end_track)
                        SleepMode.EndOfQueue -> stringResource(R.string.player_end_queue)
                        is SleepMode.After -> stringResource(R.string.player_minutes, it.minutes)
                    }
                }, modes.indexOf(playback.sleep?.mode ?: SleepMode.Off)) { core.control(PlaybackIntent.Sleep(modes[it])) }
                Toggle(R.string.player_nerds, nerds, showNerds)
            }
            val devices = playback.outputs
            Choice(R.string.player_output, listOf(stringResource(R.string.player_default)) + devices.map { it.name },
                devices.indexOfFirst { it.key == playback.output?.key } + 1) {
                core.control(PlaybackIntent.SelectOutput(devices.getOrNull(it - 1)?.key))
                if (outputOnly) close()
            }
            if (layout == PlayerLayout.Stage && !outputOnly) StageOptions(core, stage)
            Spacer(Modifier.height(24.dp))
        }
    }
}

@Composable
private fun Choice(label: Int, items: List<String>, selected: Int, action: (Int) -> Unit) {
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        Text(stringResource(label), Modifier.weight(1f))
        Dropdown(items, selected.coerceAtLeast(0), Modifier.weight(1.6f, fill = false), action)
    }
}

@Composable
private fun Toggle(label: Int, value: Boolean, change: (Boolean) -> Unit) {
    val name = stringResource(label)
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        Text(name, Modifier.weight(1f))
        Switch(value, change, Modifier.semantics { contentDescription = name })
    }
}

@Composable
private fun Amount(label: Int, value: Int, min: Int, max: Int, step: Int = 5, change: (Int) -> Unit) {
    val name = stringResource(label)
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        Text(name, Modifier.weight(1f))
        Slider(value.toFloat(), { change(it.toInt()) }, Modifier.weight(1.4f).semantics { contentDescription = name },
            valueRange = min.toFloat()..max.toFloat(), steps = (max - min) / step - 1)
        Text(value.toString(), Modifier.padding(start = 12.dp), style = Tokens.type.bodySmall)
    }
}

@Composable
internal fun StageOptions(core: CoreClient, state: MutableState<SpectrumSettings>) {
    val s = state.value
    val look = s.look
    var prefs by remember { mutableStateOf(core.settings.value.values[visualizerKey] as? JsonObject ?: JsonObject(emptyMap())) }
    fun update(next: SpectrumSettings) {
        state.value = next
        prefs = saveSpectrum(prefs, next)
        core.dispatch(Intent.Settings(SettingsIntent.Set(visualizerKey, prefs)))
    }
    fun change(next: SpectrumLook) = update(s.copy(look = next))
    Text(stringResource(R.string.player_stage), style = Tokens.type.titleLarge)
    Segmented(SpectrumStyle.entries.map { stringResource(it.label) }, s.style.ordinal) {
        update(readSpectrum(prefs, SpectrumStyle.entries[it]))
    }
    Choice(R.string.visualizer_color_style, SpectrumColorStyle.entries.map { stringResource(it.label) }, s.colorStyle.ordinal) {
        update(s.copy(colorStyle = SpectrumColorStyle.entries[it]))
    }
    Toggle(R.string.visualizer_blur, s.blurredBackground) { update(s.copy(blurredBackground = it)) }
    if (s.style.circular) Toggle(R.string.visualizer_rotate, s.rotate) { update(s.copy(rotate = it)) }
    if (s.style != SpectrumStyle.Wave) Amount(R.string.visualizer_bars_count, s.bars, 8, 128, 1) { update(s.copy(bars = it)) }
    Amount(R.string.visualizer_sensitivity, (s.sensitivity * 100).roundToInt(), 30, 250) { update(s.copy(sensitivity = it / 100f)) }
    if (s.style != SpectrumStyle.Halo) {
        Amount(R.string.visualizer_thickness, look.thickness, 10, 200) { change(look.copy(thickness = it)) }
    }
    Amount(R.string.visualizer_length, look.length, 20, 150) { change(look.copy(length = it)) }
    if (s.style.circular) Amount(R.string.visualizer_hole, look.hole, 40, 160) { change(look.copy(hole = it)) }
    if (s.style == SpectrumStyle.Bars) {
        Amount(R.string.visualizer_rounding, look.rounding, 0, 100) { change(look.copy(rounding = it)) }
        Toggle(R.string.visualizer_centred, look.centred) { change(look.copy(centred = it)) }
        Toggle(R.string.visualizer_segments, look.segments) { change(look.copy(segments = it)) }
    } else if (s.style != SpectrumStyle.Halo) {
        Toggle(R.string.visualizer_echo, look.echo) { change(look.copy(echo = it)) }
    }
    if (s.style == SpectrumStyle.Bars || s.style == SpectrumStyle.Ring) {
        Toggle(R.string.visualizer_fade, look.fade) { change(look.copy(fade = it)) }
        Toggle(R.string.visualizer_tips, look.tips) { change(look.copy(tips = it)) }
        if (look.tips) Amount(R.string.visualizer_tip_size, look.tipSize, 50, 400, 10) { change(look.copy(tipSize = it)) }
    }
    Toggle(R.string.visualizer_flip, look.flip) { change(look.copy(flip = it)) }
    TextButton({ update(SpectrumSettings(style = s.style, blurredBackground = s.blurredBackground)) }) {
        Text(stringResource(R.string.visualizer_reset))
    }
}
