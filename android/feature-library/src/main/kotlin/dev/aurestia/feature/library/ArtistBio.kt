package dev.aurestia.feature.library

import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import dev.aurestia.bridge.Artist
import dev.aurestia.bridge.CoreClient
import dev.aurestia.bridge.Query
import dev.aurestia.bridge.QueryResult

@Composable
internal fun ArtistBio(core: CoreClient, artist: Artist) {
    var open by remember(artist.id) { mutableStateOf(false) }
    TextButton({ open = true }) { Text(stringResource(R.string.lib_bio)) }
    if (!open) return

    // Only an explicit request may contact the server, including after a library refresh.
    var retry by remember { mutableIntStateOf(0) }
    var result by remember(retry) { mutableStateOf<Result<String?>?>(null) }
    LaunchedEffect(artist.id, retry) {
        result = attempt { (core.query(Query.ArtistBio(artist.id)) as QueryResult.ArtistBio).value }
    }
    val loaded = result
    AlertDialog(
        onDismissRequest = { open = false },
        title = { Text(stringResource(R.string.lib_bio_title, artist.name)) },
        text = {
            when {
                loaded == null -> LinearProgressIndicator(Modifier.fillMaxWidth())
                loaded.isFailure -> Text(stringResource(R.string.lib_bio_error))
                else -> {
                    val bio = loaded.getOrNull()
                    Text(
                        if (bio.isNullOrBlank()) stringResource(R.string.lib_bio_empty) else bio,
                        Modifier.verticalScroll(rememberScrollState()),
                    )
                }
            }
        },
        confirmButton = {
            if (loaded?.isFailure == true) {
                TextButton({ retry++ }) { Text(stringResource(R.string.lib_retry)) }
            }
        },
        dismissButton = { TextButton({ open = false }) { Text(stringResource(R.string.lib_bio_close)) } },
    )
}
