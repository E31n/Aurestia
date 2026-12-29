package dev.aurestia.feature.settings

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import dev.aurestia.bridge.*
import dev.aurestia.design.*
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch

@Composable
internal fun SecretField(label: Int, value: String, change: (String) -> Unit) {
    Field(value, change, Modifier.fillMaxWidth(), singleLine = true,
        label = { Text(stringResource(label)) }, visualTransformation = PasswordVisualTransformation(),
        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password))
}

@Composable
private fun ServerForm(core: CoreClient, existing: SourceConfig?, done: () -> Unit) {
    val kinds = listOf(SourceKind.Subsonic, SourceKind.Jellyfin, SourceKind.HttpPlugin)
    val labels = listOf(stringResource(R.string.pref_navidrome), stringResource(R.string.pref_jellyfin),
        stringResource(R.string.pref_plugin))
    var kind by rememberSaveable { mutableStateOf(existing?.kind ?: SourceKind.Subsonic) }
    val scope = rememberCoroutineScope()
    var saving by remember { mutableStateOf(false) }
    var saveFailed by remember { mutableStateOf(false) }
    if (saving) {
        LinearProgressIndicator(Modifier.fillMaxWidth())
        Text(stringResource(R.string.pref_saving))
    }
    if (saveFailed) Text(stringResource(R.string.pref_save_failed), color = Tokens.colors.danger)
    if (!saving && existing == null) Dropdown(labels, kinds.indexOf(kind)) { kind = kinds[it] }
    key(kind) {
        var address by rememberSaveable { mutableStateOf(existing?.baseUrl.orEmpty()) }
        var username by rememberSaveable { mutableStateOf(existing?.username.orEmpty()) }
        var password by remember { mutableStateOf("") }
        var name by rememberSaveable { mutableStateOf(existing?.name.orEmpty()) }
        fun save(tested: SourceConfig, secret: Secret?) {
            if (saving) return
            saving = true
            saveFailed = false
            scope.launch {
                try {
                    if (core.saveSource(tested, secret, existing)) {
                        password = ""
                        done()
                    } else saveFailed = true
                } catch (cancelled: CancellationException) {
                    throw cancelled
                } catch (_: Exception) {
                    saveFailed = true
                } finally {
                    saving = false
                }
            }
        }

        if (!saving) {
            val config = server(kind, name, address, username, existing)
            val insecure = config != null && config.baseUrl?.startsWith("https://") != true
            val plugin = kind == SourceKind.HttpPlugin
            Field(address, { address = it; password = "" }, Modifier.fillMaxWidth(), singleLine = true,
                label = { Text(stringResource(R.string.pref_address)) }, keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri))
            if (address.isNotBlank() && config == null) Text(stringResource(R.string.pref_bad_address), color = Tokens.colors.danger)
            if (insecure) Text(stringResource(R.string.pref_insecure), color = Tokens.colors.danger)
            if (!plugin) Field(username, { username = it }, Modifier.fillMaxWidth(),
                singleLine = true, label = { Text(stringResource(R.string.pref_username)) })
            SecretField(if (plugin) R.string.pref_plugin_nick else R.string.pref_password, password) { password = it }
            val sameAccount = existing != null && existing.baseUrl == config?.baseUrl && existing.username == config?.username
            if (!plugin && sameAccount && password.isEmpty()) Text(stringResource(R.string.pref_keep_password))
            Field(name, { name = it }, Modifier.fillMaxWidth(), singleLine = true,
                label = { Text(stringResource(R.string.pref_name_optional)) })
            val complete = plugin || username.isNotBlank() && (password.isNotEmpty() || sameAccount)
            // Library discovery uses the saved account. Never mix it with pending form edits.
            val canChoose = existing != null && existing.enabled && !plugin && config == existing && password.isEmpty()
            if (config == null || insecure || (!complete && !canChoose)) {
                Button({}, Modifier.fillMaxWidth(), enabled = false) { Text(stringResource(R.string.pref_test_server)) }
            } else {
                val secret = password.takeIf { it.isNotEmpty() }?.let { Secret(it) }
                LocalNetworkAccess(config.baseUrl) {
                    key(config, secret) {
                        if (canChoose) LibraryPicker(core, config) { save(it, null) }
                        if (complete) CheckedServer(core, config, secret, labels[kinds.indexOf(kind)]) { save(it, secret) }
                    }
                }
            }
        }
    }
}

/** The caller keys this subtree by the exact credentials and configuration being tested. */
@Composable
private fun CheckedServer(core: CoreClient, config: SourceConfig, secret: Secret?, kindName: String, save: (SourceConfig) -> Unit) {
    val scope = rememberCoroutineScope()
    var testing by remember { mutableStateOf(false) }
    var health by remember { mutableStateOf<Health?>(null) }
    var error by remember { mutableStateOf<Int?>(null) }
    val tested = health
    val button = Modifier.fillMaxWidth().heightIn(min = 48.dp)
    error?.let {
        Text(stringResource(it), color = Tokens.colors.danger)
        if (it == R.string.pref_network) NetworkAccessAfterFailure(config.baseUrl)
    }
    when {
        testing -> LinearProgressIndicator(Modifier.fillMaxWidth())
        tested == null -> Button({
            if (!testing) {
                testing = true
                error = null
                scope.launch {
                    try {
                        health = (core.query(Query.TestSource(config, secret)) as QueryResult.SourceHealth).value
                    } catch (cancelled: CancellationException) {
                        throw cancelled
                    } catch (failure: CoreException) {
                        error = problem(failure.code)
                    } catch (_: Exception) {
                        error = R.string.pref_failed
                    } finally {
                        testing = false
                    }
                }
            }
        }, button) { Text(stringResource(if (error == null) R.string.pref_test_server else R.string.pref_retry)) }
        else -> {
            val fallback = tested.serverName.ifBlank { kindName }
            Text(stringResource(R.string.pref_ready_named, fallback), color = Tokens.colors.positive)
            tested.warning?.let { Text(it, color = Tokens.colors.warning) }
            Button({ save(config.copy(name = config.name.ifBlank { fallback })) }, button) {
                Text(stringResource(R.string.pref_save))
            }
        }
    }
}

@Composable
private fun SourceRow(core: CoreClient, status: SourceStatus, edit: () -> Unit) {
    val config = status.config
    val state = status.state
    val id = config.id
    var remove by remember { mutableStateOf(false) }
    fun send(intent: SourceIntent) = core.dispatch(Intent.Source(intent))
    Column(Modifier.fillMaxWidth().padding(horizontal = 24.dp, vertical = 8.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(config.name, Modifier.weight(1f), style = Tokens.type.titleMedium)
            Switch(config.enabled, { send(SourceIntent.SetEnabled(id, it)) })
        }
        val note = if (!config.enabled) stringResource(R.string.pref_disabled) else when (state) {
            is SourceState.Syncing -> stringResource(R.string.pref_sync, state.done)
            SourceState.Offline -> stringResource(R.string.pref_network)
            SourceState.NeedsLogin -> stringResource(R.string.pref_wrong_password)
            is SourceState.Failed -> stringResource(
                if (config.isAndroidMusic) R.string.pref_music_unavailable else problem(state.error.code)
            )
            SourceState.Idle -> stringResource(R.string.pref_ok)
        }
        Text(stringResource(R.string.pref_source_status, stringResource(R.string.pref_count, status.tracks), note),
            color = Tokens.colors.inkMuted)
        if (config.enabled && config.baseUrl != null && (state is SourceState.Offline || state is SourceState.Failed)) {
            NetworkAccessAfterFailure(config.baseUrl)
        }
        Row(verticalAlignment = Alignment.CenterVertically) {
            if (state is SourceState.Syncing) Action(R.string.pref_stop) { send(SourceIntent.CancelScan(id)) }
            else Action(R.string.pref_rescan, config.enabled) { send(SourceIntent.Rescan(id, false)) }
            if (config.kind != SourceKind.Local || config.isAndroidMusic) Action(R.string.pref_edit, onClick = edit)
            IconButton({ remove = true }) { AppIcon("trash-bin-trash", stringResource(R.string.pref_remove)) }
        }
    }
    if (remove) AlertDialog({ remove = false }, title = { Text(stringResource(R.string.pref_remove_ask, config.name)) },
        confirmButton = { Action(R.string.pref_remove) { remove = false; send(SourceIntent.Remove(id)) } },
        dismissButton = { Action(R.string.pref_cancel) { remove = false } })
}

@Composable
internal fun Sources(core: CoreClient, back: () -> Unit) {
    val sources by core.sources.collectAsState()
    var adding by rememberSaveable { mutableStateOf(false) }
    var editingId by rememberSaveable { mutableStateOf<Long?>(null) }
    val existing = sources.sources.firstOrNull { it.config.id == editingId }?.config
    var phone by rememberSaveable { mutableStateOf(false) }
    val close = { adding = false; editingId = null; phone = false }
    BackHandler(adding, close)
    Column(Modifier.fillMaxSize()) {
        if (adding) {
            PageHeader(stringResource(if (editingId == null) R.string.pref_add else R.string.pref_edit), close)
            FormBody {
                if (editingId != null && existing == null) {
                    Text(stringResource(R.string.pref_source_missing), color = Tokens.colors.danger)
                    return@FormBody
                }
                if (existing == null) Segmented(listOf(stringResource(R.string.pref_phone), stringResource(R.string.pref_server)),
                    if (phone) 0 else 1) { phone = it == 0 }
                if (phone || existing?.isAndroidMusic == true) FolderPicker(core, close) else ServerForm(core, existing, close)
            }
        } else {
            PageHeader(stringResource(R.string.pref_sources), back)
            LazyColumn(Modifier.weight(1f)) {
                if (sources.sources.isEmpty()) item { Text(stringResource(R.string.pref_empty), Modifier.padding(24.dp)) }
                items(sources.sources, key = { it.config.id }) { source ->
                    SourceRow(core, source) { editingId = source.config.id; adding = true }
                }
            }
            Button({ adding = true }, Modifier.fillMaxWidth().padding(16.dp).heightIn(min = 48.dp)) {
                Text(stringResource(R.string.pref_add))
            }
        }
    }
}

@Composable
private fun FormBody(content: @Composable ColumnScope.() -> Unit) {
    Column(Modifier.fillMaxWidth().imePadding().verticalScroll(rememberScrollState()).padding(24.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp), content = content)
}

@Composable
internal fun Onboarding(core: CoreClient, finish: () -> Unit) {
    var way by rememberSaveable { mutableStateOf(Way.Phone) }
    var index by rememberSaveable { mutableIntStateOf(0) }
    val step = way.steps()[index]
    val back = { index = (index - 1).coerceAtLeast(0) }
    BackHandler(index > 0, back)
    val label = when (step) {
        Step.Choose -> R.string.pref_question
        Step.Folder -> R.string.pref_phone
        Step.Server -> R.string.pref_server
        Step.Look -> R.string.pref_style
    }
    Column {
        PageHeader(stringResource(label), if (index > 0) back else null)
        key(step) {
            FormBody {
                when (step) {
                    Step.Choose -> {
                        for ((choice, title) in listOf(Way.Phone to R.string.pref_phone,
                            Way.Server to R.string.pref_server, Way.Both to R.string.pref_both)) {
                            FilledTonalButton({ way = choice; index++ }, Modifier.fillMaxWidth().heightIn(min = 56.dp)) {
                                Text(stringResource(title))
                            }
                        }
                    }
                    Step.Folder -> FolderPicker(core) { index++ }
                    Step.Server -> ServerForm(core, null) { index++ }
                    Step.Look -> {
                        val home by core.home.collectAsState()
                        if (home.presets.isNotEmpty()) {
                            Text(stringResource(R.string.pref_scene))
                            Dropdown(home.presets.map { it.name }, home.presets.indexOfFirst { it.active }.coerceAtLeast(0)) {
                                core.dispatch(Intent.Home(HomeIntent.Apply(home.presets[it].id)))
                            }
                        }
                        if (home.skins.isNotEmpty()) {
                            Text(stringResource(R.string.pref_theme))
                            Dropdown(home.skins.map { it.name }, home.skins.indexOfFirst { it.id == home.skin.id }.coerceAtLeast(0)) {
                                core.dispatch(Intent.Home(HomeIntent.Edit(EditOp.SetSkin(home.doc.skin.copy(id = home.skins[it].id)))))
                            }
                        }
                        Button(finish, Modifier.fillMaxWidth().heightIn(min = 48.dp)) { Text(stringResource(R.string.pref_done)) }
                    }
                }
                if (step != Step.Look) Action(R.string.pref_skip) { if (index == 0) finish() else index++ }
            }
        }
    }
}
