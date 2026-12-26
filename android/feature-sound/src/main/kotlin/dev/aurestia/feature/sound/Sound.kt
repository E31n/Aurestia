package dev.aurestia.feature.sound

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.aurestia.bridge.*
import dev.aurestia.design.*
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.rememberScrollState
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay
import kotlin.math.roundToInt

internal val flat = EqCurve(0f, listOf(31.5f, 63f, 125f, 250f, 500f, 1000f, 2000f, 4000f, 8000f, 16000f)
    .map { EqBand(EqShape.Peak, it, 0f, 1.41f, true) })

private fun CoreClient.send(intent: PlaybackIntent) = dispatch(Intent.Playback(intent))

@Composable
private fun Level(name: String, amount: Float, limits: ClosedFloatingPointRange<Float>,
                  units: Int, scale: Float = 1f, change: (Float) -> Unit) {
    var pending by remember { mutableStateOf<Float?>(null) }
    val value = pending ?: amount
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        Text(name, Modifier.weight(1f))
        Text(stringResource(units, value * scale), color = MaterialTheme.colorScheme.primary)
    }
    Slider(value.coerceIn(limits), { pending = it; change(it) },
        Modifier.semantics { contentDescription = name }.heightIn(min = 48.dp),
        valueRange = limits, onValueChangeFinished = { pending = null })
}

@Composable
private fun Toggle(label: Int, on: Boolean, change: (Boolean) -> Unit) {
    Row(Modifier.fillMaxWidth().heightIn(min = 52.dp).clickable { change(!on) },
        verticalAlignment = Alignment.CenterVertically) {
        Text(stringResource(label), Modifier.weight(1f))
        Switch(on, change)
    }
}

@Composable
private fun Presets(core: CoreClient, sound: SoundSlice, curve: EqCurve) {
    var editing by remember { mutableStateOf(false) }
    var importing by remember { mutableStateOf(false) }
    var remove by remember { mutableStateOf<EqProfile?>(null) }
    Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        TextButton({ core.send(PlaybackIntent.SetEq(flat)) }) { Text(stringResource(R.string.snd_flat)) }
        for (profile in sound.eqProfiles) {
            FilterChip(profile.curve == curve, { core.send(PlaybackIntent.SetEq(profile.curve)) }, { Text(profile.name) })
        }
    }
    if (sound.eqProfiles.isEmpty()) Text(stringResource(R.string.snd_none))
    Row(Modifier.horizontalScroll(rememberScrollState())) {
        TextButton({ editing = true; importing = false }) { Text(stringResource(R.string.snd_save)) }
        TextButton({ editing = true; importing = true }) { Text(stringResource(R.string.snd_import)) }
        val active = sound.eqProfiles.firstOrNull { it.curve == curve && it.origin in listOf(EqOrigin.User, EqOrigin.Imported) }
        if (active != null) TextButton({ remove = active }) { Text(stringResource(R.string.snd_delete, active.name)) }
    }
    remove?.let { profile ->
        AlertDialog({ remove = null }, confirmButton = {
            TextButton({ core.dispatch(Intent.Sound(SoundIntent.DeleteEq(profile.id))); remove = null }) {
                Text(stringResource(R.string.snd_delete, profile.name))
            }
        }, title = { Text(stringResource(R.string.snd_delete_question)) }, dismissButton = {
            TextButton({ remove = null }) { Text(stringResource(R.string.snd_cancel)) }
        })
    }
    if (editing) {
        var name by remember { mutableStateOf("") }
        var text by remember { mutableStateOf("") }
        AlertDialog({ editing = false }, confirmButton = {
            Button({
                val intent = if (importing) SoundIntent.ImportEq(name.trim(), text)
                    else SoundIntent.SaveEq(null, name.trim(), curve)
                core.dispatch(Intent.Sound(intent))
                editing = false
            }, enabled = name.isNotBlank() && (!importing || text.isNotBlank())) {
                Text(stringResource(if (importing) R.string.snd_save_import else R.string.snd_save))
            }
        }, text = {
            Column {
                OutlinedTextField(name, { name = it }, singleLine = true, label = { Text(stringResource(R.string.snd_name)) })
                if (importing) OutlinedTextField(text, { text = it }, maxLines = 5,
                    label = { Text(stringResource(R.string.snd_text)) })
            }
        })
    }
}

@Composable
private fun Headphones(core: CoreClient) {
    var query by rememberSaveable { mutableStateOf("") }
    var retry by remember { mutableIntStateOf(0) }
    OutlinedTextField(query, { query = it }, Modifier.fillMaxWidth(), singleLine = true,
        label = { Text(stringResource(R.string.snd_search)) })
    if (query.isBlank()) return
    var hits by remember(query, retry) { mutableStateOf<List<HeadphoneHit>?>(null) }
    var failed by remember(query, retry) { mutableStateOf(false) }
    LaunchedEffect(query, retry) {
        delay(250)
        try {
            hits = (core.query(Query.Headphones(query.trim(), 12)) as QueryResult.Headphones).value
        } catch (cancelled: CancellationException) { throw cancelled }
        catch (_: Exception) { failed = true }
    }
    when {
        failed -> {
            Text(stringResource(R.string.snd_error))
            TextButton({ retry++ }) { Text(stringResource(R.string.snd_retry)) }
        }
        hits == null -> LinearProgressIndicator()
        hits.isNullOrEmpty() -> Text(stringResource(R.string.snd_empty))
        else -> hits.orEmpty().forEach { hit ->
            TextButton({ core.dispatch(Intent.Sound(SoundIntent.UseHeadphones(hit.key))); query = "" }) {
                Text(listOf(hit.name, hit.measuredBy).joinToString(" · "))
            }
        }
    }
}

@Composable
internal fun SoundScreen(core: CoreClient, back: () -> Unit, ambient: () -> Unit) {
    val playback by core.playback.collectAsState()
    val sound by core.sound.collectAsState()
    val dsp = playback.dsp
    val curve = dsp.eq ?: flat
    LazyColumn(contentPadding = PaddingValues(horizontal = 22.dp, vertical = 12.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp)) {
        item { PageHeader(stringResource(R.string.snd_title), back) }
        item {
            Toggle(R.string.snd_eq, dsp.eq != null) { core.send(PlaybackIntent.SetEq(if (it) curve else null)) }
            Presets(core, sound, curve)
        }
        if (dsp.eq != null) {
            item {
                Level(stringResource(R.string.snd_preamp), curve.preampDb, -15f..15f, R.string.snd_db) {
                    core.send(PlaybackIntent.SetEq(curve.copy(preampDb = it)))
                }
            }
            itemsIndexed(curve.bands) { index, band ->
                Level(stringResource(R.string.snd_frequency, band.freqHz), band.gainDb, -15f..15f, R.string.snd_db) {
                    val bands = curve.bands.toMutableList()
                    bands[index] = band.copy(gainDb = it, on = true)
                    core.send(PlaybackIntent.SetEq(curve.copy(bands = bands)))
                }
            }
        } else item { Text(stringResource(R.string.snd_enable)) }
        item { Headphones(core) }
        item {
            Level(stringResource(R.string.snd_fade), dsp.crossfadeMs / 1000f, 0f..12f, R.string.snd_seconds) {
                core.send(PlaybackIntent.SetCrossfade((it * 1000).roundToInt()))
            }
            Toggle(R.string.snd_next, dsp.crossfadeOnSkip) { core.send(PlaybackIntent.SetCrossfadeOnSkip(it)) }
            Toggle(R.string.snd_pause, dsp.fadeOnPause) { core.send(PlaybackIntent.SetFadeOnPause(it)) }
            Level(stringResource(R.string.snd_speed), dsp.speed, 0.5f..2f, R.string.snd_rate) {
                core.send(PlaybackIntent.SetSpeed(it))
            }
            Level(stringResource(R.string.snd_pitch), dsp.pitchSemitones, -12f..12f, R.string.snd_semitones) {
                core.send(PlaybackIntent.SetPitch(it))
            }
            Level(stringResource(R.string.snd_balance), dsp.balance, -1f..1f, R.string.snd_percent, 100f) {
                core.send(PlaybackIntent.SetBalance(it))
            }
            Toggle(R.string.snd_mono, dsp.mono) { core.send(PlaybackIntent.SetMono(it)) }
            Toggle(R.string.snd_skip, dsp.skipSilence) { core.send(PlaybackIntent.SetSkipSilence(it)) }
            Text(stringResource(R.string.snd_gain))
            Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                val modes = listOf(GainMode.Off to R.string.snd_off, GainMode.Track to R.string.snd_track,
                    GainMode.Album to R.string.snd_album, GainMode.Auto to R.string.snd_auto)
                for ((mode, name) in modes) FilterChip(mode == dsp.gainMode,
                    { core.send(PlaybackIntent.SetGainMode(mode)) }, { Text(stringResource(name)) })
            }
            Text(stringResource(R.string.snd_sleep))
            Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                val modes = listOf(SleepMode.Off, SleepMode.After(15), SleepMode.After(30), SleepMode.After(60),
                    SleepMode.EndOfTrack, SleepMode.EndOfQueue)
                for (mode in modes) {
                    val title = when (mode) {
                        is SleepMode.After -> stringResource(R.string.snd_mins, mode.minutes)
                        SleepMode.EndOfTrack -> stringResource(R.string.snd_end)
                        SleepMode.EndOfQueue -> stringResource(R.string.snd_queue)
                        SleepMode.Off -> stringResource(R.string.snd_off)
                    }
                    FilterChip((playback.sleep?.mode ?: SleepMode.Off) == mode,
                        { core.send(PlaybackIntent.Sleep(mode)) }, { Text(title) })
                }
            }
            TextButton(ambient) { Text(stringResource(R.string.snd_ambient)) }
            playback.output?.let { device ->
                TextButton({ core.dispatch(Intent.Sound(SoundIntent.SaveDevice(device.key))) }) {
                    Text(stringResource(R.string.snd_output, device.name))
                }
                if (sound.devices.any { it.device == device.key }) {
                    TextButton({ core.dispatch(Intent.Sound(SoundIntent.ForgetDevice(device.key))) }) {
                        Text(stringResource(R.string.snd_forget))
                    }
                }
            }
            TextButton({ core.dispatch(Intent.Settings(SettingsIntent.Reset(SettingKey.PlaybackDsp))) }) {
                Text(stringResource(R.string.snd_reset))
            }
        }
    }
}

@Composable
internal fun AmbientScreen(core: CoreClient, back: () -> Unit) {
    val player by core.playback.collectAsState()
    val sounds = listOf("rain" to R.string.snd_rain, "brown-noise" to R.string.snd_brown,
        "vinyl" to R.string.snd_vinyl, "cafe" to R.string.snd_cafe, "fire" to R.string.snd_fire,
        "wind" to R.string.snd_wind, "train" to R.string.snd_train, "waves" to R.string.snd_waves)
    LazyColumn(contentPadding = PaddingValues(22.dp)) {
        item { PageHeader(stringResource(R.string.snd_ambient), back) }
        items(sounds) { (key, label) ->
            val current = player.ambient.firstOrNull { it.sound == key }
            fun set(volume: Float) {
                val layers = core.playback.value.ambient.filterNot { it.sound == key }
                core.send(PlaybackIntent.SetAmbient(if (volume == 0f) layers else layers + AmbientLayer(key, volume)))
            }
            Toggle(label, current != null) { set(if (it) 0.25f else 0f) }
            if (current != null) Level(stringResource(label), current.volume, 0f..1f, R.string.snd_percent, 100f, ::set)
        }
        item { TextButton({ core.send(PlaybackIntent.SetAmbient(emptyList())) }) { Text(stringResource(R.string.snd_stop)) } }
    }
}
