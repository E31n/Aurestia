package dev.aurestia.feature.settings

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.foundation.selection.toggleable
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import dev.aurestia.bridge.*
import dev.aurestia.design.*
import java.util.Locale
import kotlinx.serialization.json.*

@Composable
internal fun Action(label: Int, enabled: Boolean = true, onClick: () -> Unit) {
    TextButton(onClick, Modifier.heightIn(min = 48.dp), enabled = enabled) { Text(stringResource(label)) }
}

@Composable
internal fun Choice(selected: String, options: List<String>, choose: (Int) -> Unit) {
    val index = options.indexOf(selected)
    if (index >= 0 || selected.isBlank()) Dropdown(options, index, onSelect = choose)
    else Dropdown(listOf(selected) + options, 0) { if (it > 0) choose(it - 1) }
}

private fun json(value: Any?): JsonElement = when (value) {
    is String -> JsonPrimitive(value)
    is Number -> JsonPrimitive(value)
    is Boolean -> JsonPrimitive(value)
    else -> JsonNull
}

@Composable
private fun choices(key: String): Map<JsonElement, String> {
    val options = linkedMapOf<JsonElement, String>()
    when (key) {
        "playback.quality.wifi", "playback.quality.metered", "downloads.quality" -> {
            options[json("original")] = stringResource(R.string.pref_original)
            for (kbps in listOf(320, 256, 192, 128, 96)) {
                options[json("kbps$kbps")] = stringResource(R.string.pref_quality_rate, kbps)
            }
        }
        "cache.limit_bytes" -> for (mb in listOf(0, 128, 256, 512, 1024, 2048, 4096, 8192)) {
            options[json(mb * 1048576L)] = stringResource(R.string.pref_mib, mb)
        }
        "playback.seek_step", "skipUnderS" -> {
            val steps = if (key == "skipUnderS") listOf(0, 5, 10, 15, 30, 60, 90) else listOf(5, 10, 30)
            for (s in steps) options[json(s)] = stringResource(R.string.pref_seconds, s)
        }
        "artistGap", "albumGap", "skipRatingAtMost" ->
            for (i in 0..(if (key == "skipRatingAtMost") 5 else 20)) options[json(i)] = i.toString()
        "recencyWeight", "theme.contrast" -> for (i in 0..100 step 10) {
            val value = if (key == "recencyWeight") json(i / 100.0) else json(i)
            options[value] = stringResource(R.string.pref_percent, i)
        }
        "theme.mode" -> {
            options[json("system")] = stringResource(R.string.pref_system)
            options[json("light")] = stringResource(R.string.pref_light)
            options[json("dark")] = stringResource(R.string.pref_dark)
            options[json("amoled")] = stringResource(R.string.pref_amoled)
        }
        "ui.appearance.colorStyle" -> {
            options[json("tonal")] = stringResource(R.string.pref_tonal)
            options[json("vibrant")] = stringResource(R.string.pref_vibrant)
            options[json("expressive")] = stringResource(R.string.pref_expressive)
            options[json("faithful")] = stringResource(R.string.pref_faithful)
            options[json("mono")] = stringResource(R.string.pref_mono)
        }
        "theme.accent" -> {
            options[json("auto")] = stringResource(R.string.pref_auto)
            options[json("neutral")] = stringResource(R.string.pref_neutral)
        }
        "theme.reduce_motion" -> {
            options[JsonNull] = stringResource(R.string.pref_system)
            options[json(true)] = stringResource(R.string.pref_on)
            options[json(false)] = stringResource(R.string.pref_off)
        }
        "app.language", "lyrics.translate_to" -> {
            if (key == "app.language") options[json("")] = stringResource(R.string.pref_system)
            val languages = remember { Locale.getISOLanguages().map { Locale.forLanguageTag(it) }
                .sortedBy { it.displayLanguage } }
            for (locale in languages) options[json(locale.language)] = locale.displayLanguage
        }
    }
    return options
}

@Composable
internal fun SwitchRow(checked: Boolean, change: (Boolean) -> Unit, label: @Composable ColumnScope.() -> Unit) {
    Row(
        Modifier.fillMaxWidth().heightIn(min = 56.dp).focusOutline()
            .toggleable(checked, role = Role.Switch, onValueChange = change),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Column(Modifier.weight(1f), content = label)
        Switch(checked, onCheckedChange = null)
    }
}

@Composable
private fun ValueEditor(row: Preference, value: JsonElement, change: (JsonElement) -> Unit) {
    val options = choices(row.key)
    val initial = json(row.default)
    val label = stringResource(row.title)
    val default = when (row.default) {
        true -> stringResource(R.string.pref_on)
        false -> stringResource(R.string.pref_off)
        else -> options[initial] ?: (initial as? JsonPrimitive)?.contentOrNull?.takeIf { it.isNotBlank() }
            ?: stringResource(R.string.pref_blank)
    }
    val caption: @Composable ColumnScope.() -> Unit = {
        Text(label, style = MaterialTheme.typography.titleMedium)
        Text(stringResource(R.string.pref_default, default), style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
    if (row.default is Boolean) {
        val checked = (value as? JsonPrimitive)?.booleanOrNull ?: row.default
        SwitchRow(checked, { change(json(it)) }, caption)
        return
    }
    Row(Modifier.fillMaxWidth().heightIn(min = 56.dp), verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        Column(Modifier.weight(1f), content = caption)
        if (options.isNotEmpty()) {
            Box(Modifier.weight(1f, fill = false).widthIn(max = 164.dp)) {
                Choice(options[value] ?: (value as? JsonPrimitive)?.content.orEmpty(), options.values.toList()) {
                    change(options.keys.elementAt(it))
                }
            }
        }
    }
    if (options.isEmpty() && row.default is String) {
        InputSetting(label, (value as? JsonPrimitive)?.contentOrNull.orEmpty()) { change(json(it)) }
    }
}

@Composable
private fun InputSetting(label: String, value: String, save: (String) -> Unit) {
    var input by remember(value) { mutableStateOf(value) }
    Field(input, { input = it }, Modifier.fillMaxWidth(), singleLine = true, label = { Text(label) })
    if (input != value) Action(R.string.pref_save) { save(input.trim()) }
}

@Composable
internal fun PreferenceRow(row: Preference, settings: SettingsSlice, core: CoreClient) {
    val key = SettingKey(row.key)
    val saved = settings.values[key]
    val change: (JsonElement) -> Unit = { core.dispatch(Intent.Settings(SettingsIntent.Set(key, it))) }
    val parts = composites[row.key]
    Column(Modifier.fillMaxWidth().padding(vertical = 8.dp)) {
        if (parts != null) {
            Text(stringResource(row.title), style = MaterialTheme.typography.titleLarge)
            val raw = saved as? JsonObject ?: JsonObject(parts.associate { it.key to json(it.default) })
            for (part in parts) {
                ValueEditor(part, raw[part.key] ?: json(part.default)) {
                    change(JsonObject(raw + (part.key to it)))
                }
            }
        } else if (key == SettingKey.LyricsTranslateService) {
            val url = ((saved as? JsonObject)?.get("url") as? JsonPrimitive)?.contentOrNull.orEmpty()
            var libre by remember(url) { mutableStateOf(url.isNotEmpty()) }
            val names = listOf(stringResource(R.string.pref_memory), stringResource(R.string.pref_libre))
            Text(stringResource(row.title))
            Choice(names[if (libre) 1 else 0], names) {
                libre = it == 1
                if (!libre) change(buildJsonObject { put("kind", "myMemory") })
            }
            if (libre) InputSetting(stringResource(R.string.pref_edit_service), url) { address ->
                change(buildJsonObject { put("kind", "libreTranslate"); put("url", address) })
            }
        } else {
            val legacy = if (row.key == "ui.appearance.colorStyle")
                (settings.values[SettingKey.Ui("visualizer")] as? JsonObject)?.get("colorStyle") else null
            ValueEditor(row, saved ?: legacy ?: json(row.default), change)
        }
        row.help?.let { Text(stringResource(it), style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant) }
        if (saved != null) Action(R.string.pref_reset) { core.dispatch(Intent.Settings(SettingsIntent.Reset(key))) }
    }
}
