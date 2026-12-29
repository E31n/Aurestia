package dev.aurestia.feature.lyrics

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import dev.aurestia.bridge.*
import dev.aurestia.design.Tokens
import dev.aurestia.live.LyricStyle
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.intOrNull
import kotlin.math.roundToInt

internal fun SettingsSlice.lyricStyle(): LyricStyle {
    fun read(key: String) = values[SettingKey.Ui(key)] as? JsonPrimitive
    return LyricStyle(
        percent = read("lyrics.scale")?.intOrNull?.takeIf { it in 50..300 } ?: 200,
        bold = read("lyrics.bold")?.booleanOrNull,
        italic = read("lyrics.italic")?.booleanOrNull ?: false,
        roomy = read("lyrics.roomy")?.booleanOrNull ?: false,
    )
}

private fun CoreClient.saveStyle(before: LyricStyle, after: LyricStyle) {
    fun save(name: String, value: JsonPrimitive?) {
        val key = SettingKey.Ui(name)
        dispatch(Intent.Settings(if (value == null) SettingsIntent.Reset(key) else SettingsIntent.Set(key, value)))
    }
    if (before.percent != after.percent) save("lyrics.scale", JsonPrimitive(after.percent))
    if (before.bold != after.bold) save("lyrics.bold", after.bold?.let { JsonPrimitive(it) })
    if (before.italic != after.italic) save("lyrics.italic", JsonPrimitive(after.italic))
    if (before.roomy != after.roomy) save("lyrics.roomy", JsonPrimitive(after.roomy))
}

@Composable
internal fun LyricStyleDialog(initial: LyricStyle, core: CoreClient, dismiss: () -> Unit) {
    var style by remember { mutableStateOf(initial) }
    val sizeLabel = stringResource(R.string.lyrics_size)
    AlertDialog(
        onDismissRequest = dismiss,
        title = { Text(stringResource(R.string.lyrics_style)) },
        text = {
            Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState())) {
                Box(Modifier.fillMaxWidth().heightIn(min = 76.dp), contentAlignment = Alignment.Center) {
                    Text(stringResource(R.string.lyrics_title), style = style.applyTo(Tokens.type.headlineLarge))
                }
                Text(stringResource(R.string.lyrics_scale, style.percent / 100f))
                Slider(
                    value = style.percent.toFloat(),
                    onValueChange = { style = style.copy(percent = it.roundToInt()) },
                    modifier = Modifier.semantics { contentDescription = sizeLabel },
                    valueRange = 50f..300f,
                    steps = 49,
                )
                StyleSwitch(R.string.lyrics_bold, style.bold ?: true) { style = style.copy(bold = it) }
                StyleSwitch(R.string.lyrics_italic, style.italic) { style = style.copy(italic = it) }
                StyleSwitch(R.string.lyrics_roomy, style.roomy) { style = style.copy(roomy = it) }
            }
        },
        confirmButton = {
            TextButton(onClick = {
                core.saveStyle(initial, style)
                dismiss()
            }) { Text(stringResource(R.string.lyrics_style_done)) }
        },
        dismissButton = {
            TextButton(onClick = { style = LyricStyle() }) { Text(stringResource(R.string.lyrics_reset_style)) }
        },
    )
}

@Composable
private fun StyleSwitch(label: Int, checked: Boolean, change: (Boolean) -> Unit) {
    Row(
        Modifier.fillMaxWidth().heightIn(min = 48.dp).toggleable(checked, role = Role.Switch, onValueChange = change),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(stringResource(label), Modifier.weight(1f))
        Switch(checked, onCheckedChange = null)
    }
}
