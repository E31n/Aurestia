package dev.aurestia.feature.settings

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.selection.toggleable
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import dev.aurestia.bridge.*
import dev.aurestia.design.Tokens
import kotlinx.coroutines.CancellationException
import kotlinx.serialization.json.*

private const val LIBRARY_IDS = "libraryIds"
private const val MAX_SELECTED = 256

internal fun SourceConfig.libraryIds(): Set<String>? =
    ((options as? JsonObject)?.get(LIBRARY_IDS) as? JsonArray)?.mapNotNull {
        (it as? JsonPrimitive)?.takeIf { id -> id.isString }?.content
    }?.toSet()

private fun SourceConfig.allLibraries(): SourceConfig {
    val current = options as? JsonObject ?: return this
    return copy(options = JsonObject(current - LIBRARY_IDS))
}

internal fun SourceConfig.selectLibraries(available: Set<String>, selected: Set<String>): SourceConfig? {
    val ids = available.intersect(selected)
    if (ids.isEmpty()) return null
    if (ids == available) return allLibraries()
    if (ids.size > MAX_SELECTED) return null
    val current = (options as? JsonObject).orEmpty()
    return copy(options = JsonObject(current + (LIBRARY_IDS to JsonArray(ids.map { JsonPrimitive(it) }))))
}

private suspend fun CoreClient.libraries(source: Long): Map<String, String> {
    val rows = (query(Query.SourceLibraries(source)) as QueryResult.SourceLibraries).value
    return buildMap {
        for (row in rows) {
            require(row.size == 2)
            val (id, name) = row
            require(id.isNotBlank() && id.trim() == id && id.encodeToByteArray().size <= 256 && id.none { it.isISOControl() })
            require(put(id, name.ifBlank { id }) == null)
        }
    }
}

@Composable
internal fun LibraryPicker(core: CoreClient, config: SourceConfig, save: (SourceConfig) -> Unit) {
    val saved = remember(config) { config.libraryIds() }
    var open by remember(config) { mutableStateOf(false) }
    Text(
        if (saved == null) stringResource(R.string.pref_libraries_all)
        else stringResource(R.string.pref_libraries_count, saved.size),
        color = Tokens.colors.inkMuted,
    )
    Action(R.string.pref_libraries_choose) { open = true }
    if (!open) return

    var retry by remember { mutableIntStateOf(0) }
    var rows by remember(retry) { mutableStateOf<Map<String, String>?>(null) }
    var selected by remember(retry) { mutableStateOf(emptySet<String>()) }
    var error by remember(retry) { mutableStateOf<Int?>(null) }
    LaunchedEffect(config, retry) {
        try {
            val loaded = core.libraries(config.id)
            selected = saved?.intersect(loaded.keys) ?: loaded.keys
            rows = loaded
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (failure: CoreException) {
            error = problem(failure.code)
        } catch (_: Exception) {
            error = R.string.pref_libraries_failed
        }
    }

    val available = rows
    val failure = error
    val next = available?.let { config.selectLibraries(it.keys, selected) }
    AlertDialog(
        onDismissRequest = { open = false },
        title = { Text(stringResource(R.string.pref_libraries_choose)) },
        text = {
            LazyColumn {
                when {
                    failure != null -> item {
                        Text(stringResource(failure), color = Tokens.colors.danger)
                        if (failure == R.string.pref_network) NetworkAccessAfterFailure(config.baseUrl)
                        Action(R.string.pref_retry) { retry++ }
                    }
                    available == null -> item { LinearProgressIndicator(Modifier.fillMaxWidth()) }
                    available.isEmpty() -> item { Text(stringResource(R.string.pref_libraries_empty)) }
                    else -> {
                        if (saved != null && !available.keys.containsAll(saved)) item {
                            Text(stringResource(R.string.pref_libraries_stale), color = Tokens.colors.warning)
                        }
                        item {
                            if (selected.size > MAX_SELECTED && selected.size != available.size) {
                                Text(stringResource(R.string.pref_libraries_limit, MAX_SELECTED), color = Tokens.colors.warning)
                            } else {
                                Text(stringResource(R.string.pref_libraries_hint))
                            }
                        }
                        items(available.keys.toList(), key = { it }) { id ->
                            val checked = id in selected
                            Row(
                                Modifier.fillMaxWidth().heightIn(min = 48.dp).toggleable(checked, role = Role.Checkbox) {
                                    selected = if (it) selected + id else selected - id
                                },
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                Checkbox(checked, onCheckedChange = null)
                                Text(available.getValue(id), Modifier.padding(start = 12.dp))
                            }
                        }
                    }
                }
                if (saved != null) item {
                    Action(R.string.pref_libraries_reset) { save(config.allLibraries()) }
                }
            }
        },
        confirmButton = {
            if (!available.isNullOrEmpty()) {
                Action(R.string.pref_libraries_apply, next != null) { next?.let(save) }
            }
        },
        dismissButton = { Action(R.string.pref_cancel) { open = false } },
    )
}
