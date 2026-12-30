package dev.aurestia.feature.lyrics

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.aurestia.bridge.Track
import dev.aurestia.design.Field

@Composable
internal fun CustomLyricsEditor(
    track: Track,
    hasCustom: Boolean,
    modifier: Modifier,
    dismiss: () -> Unit,
    save: (String) -> Unit,
) {
    var text by remember(track.id) { mutableStateOf("") }
    var removing by remember(track.id) { mutableStateOf(false) }
    fun back() {
        if (removing) removing = false else dismiss()
    }
    BackHandler { back() }
    Column(
        modifier.fillMaxSize().imePadding().verticalScroll(rememberScrollState()).padding(20.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        if (removing) {
            Text(stringResource(R.string.lyrics_remove_prompt, track.title), style = MaterialTheme.typography.titleLarge)
            TextButton({ save("") }) {
                Text(stringResource(R.string.lyrics_paste_clear), color = MaterialTheme.colorScheme.error)
            }
            TextButton(::back) { Text(stringResource(R.string.lyrics_cancel)) }
            return@Column
        }
        Text(stringResource(R.string.lyrics_paste_title), style = MaterialTheme.typography.titleLarge)
        Text(track.title, maxLines = 2, overflow = TextOverflow.Ellipsis)
        Field(text, { text = it }, Modifier.fillMaxWidth().heightIn(min = 144.dp, max = 264.dp),
            label = { Text(stringResource(R.string.lyrics_title)) },
            placeholder = { Text(stringResource(R.string.lyrics_paste_placeholder)) })
        if (hasCustom) Text(stringResource(R.string.lyrics_replace_hint))
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.End)) {
            TextButton(::back) { Text(stringResource(R.string.lyrics_cancel)) }
            Button({ save(text) }, enabled = text.isNotBlank()) {
                Text(stringResource(R.string.lyrics_paste_save))
            }
        }
        if (hasCustom) {
            TextButton({ removing = true }) { Text(stringResource(R.string.lyrics_paste_clear)) }
        }
    }
}
