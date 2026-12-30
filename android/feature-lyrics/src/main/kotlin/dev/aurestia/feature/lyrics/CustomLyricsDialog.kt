package dev.aurestia.feature.lyrics

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.aurestia.bridge.Track
import dev.aurestia.design.Field

@Composable
internal fun CustomLyricsDialog(track: Track, hasCustom: Boolean, dismiss: () -> Unit, save: (String) -> Unit) {
    var text by remember(track.id) { mutableStateOf("") }
    var removing by remember(track.id) { mutableStateOf(false) }
    if (removing) {
        AlertDialog(
            onDismissRequest = { removing = false },
            title = { Text(stringResource(R.string.lyrics_paste_clear)) },
            text = { Text(stringResource(R.string.lyrics_remove_prompt, track.title)) },
            confirmButton = {
                TextButton({ save("") }) { Text(stringResource(R.string.lyrics_paste_clear)) }
            },
            dismissButton = {
                TextButton({ removing = false }) { Text(stringResource(R.string.lyrics_cancel)) }
            },
        )
        return
    }
    AlertDialog(
        onDismissRequest = dismiss,
        title = { Text(stringResource(R.string.lyrics_paste_title)) },
        text = {
            Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState()),
                verticalArrangement = Arrangement.spacedBy(12.dp)) {
                Text(track.title, maxLines = 2, overflow = TextOverflow.Ellipsis)
                Field(text, { text = it }, Modifier.fillMaxWidth().heightIn(min = 144.dp, max = 264.dp),
                    label = { Text(stringResource(R.string.lyrics_title)) },
                    placeholder = { Text(stringResource(R.string.lyrics_paste_placeholder)) })
                if (hasCustom) {
                    Text(stringResource(R.string.lyrics_replace_hint))
                    TextButton({ removing = true }) { Text(stringResource(R.string.lyrics_paste_clear)) }
                }
            }
        },
        confirmButton = {
            Button({ save(text) }, enabled = text.isNotBlank()) {
                Text(stringResource(R.string.lyrics_paste_save))
            }
        },
        dismissButton = {
            TextButton(dismiss) { Text(stringResource(R.string.lyrics_cancel)) }
        },
    )
}
