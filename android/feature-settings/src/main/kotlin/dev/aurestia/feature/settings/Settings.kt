package dev.aurestia.feature.settings

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.dp
import dev.aurestia.bridge.*
import dev.aurestia.design.*
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.json.JSONObject

fun registerSettings(registry: ScreenRegistry) {
    registry.register(RouteKind.Sources) { core, _, _, back -> Sources(core, back) }
    registry.register(RouteKind.Onboarding) { core, _, open, _ ->
        Onboarding(core) { open(RouteKind.Home.route()) }
    }
    registry.register(RouteKind.Settings) { core, route, open, back ->
        Settings(core, route.text, open, back)
    }
}

private val Section.destination get() = when (this) {
    Section.Sources -> RouteKind.Sources
    Section.Sound -> RouteKind.Sound
    Section.Connect -> RouteKind.Connect
    else -> null
}

@Composable
internal fun Settings(core: CoreClient, initial: String?, open: (Route) -> Unit, back: () -> Unit) {
    var section by rememberSaveable(initial) { mutableStateOf(Section.entries.find { it.name.equals(initial, true) }) }
    var query by rememberSaveable { mutableStateOf("") }
    val context = LocalContext.current
    val term = query.trim()
    fun matchesLabel(id: Int) = context.getString(id).contains(term, ignoreCase = true)
    val backupMatches = matchesLabel(R.string.pref_backup_title) ||
        matchesLabel(R.string.pref_backup_export) || matchesLabel(R.string.pref_backup_import)
    val matches = Section.entries.filter { page ->
        matchesLabel(page.title) || (page == Section.Storage && backupMatches) ||
            sections[page].orEmpty().any { row ->
                matchesLabel(row.title) || row.help?.let(::matchesLabel) == true ||
                    composites[row.key].orEmpty().any { matchesLabel(it.title) }
            }
    }
    val focus = LocalFocusManager.current
    BoxWithConstraints(Modifier.fillMaxSize().imePadding()) {
        val wide = maxWidth >= 840.dp
        val compact = maxHeight < 240.dp
        val current = section ?: if (wide) matches.firstOrNull { it.destination == null } else null
        val close = { section = null }
        BackHandler(section != null && !wide && initial == null, close)
        Row {
            if (wide || current == null) Column(Modifier.weight(if (wide) .4f else 1f)) {
                if (!compact) PageHeader(stringResource(R.string.pref_settings), back)
                // Keep the same editor (and input connection) when the keyboard reduces the height.
                Row(Modifier.padding(if (compact) 4.dp else 16.dp), verticalAlignment = Alignment.CenterVertically) {
                    if (compact) IconButton(back) {
                        AppIcon("arrow-left", stringResource(dev.aurestia.design.R.string.design_back))
                    }
                    Field(query, { query = it; section = null }, Modifier.weight(1f),
                        singleLine = true, label = { Text(stringResource(R.string.pref_search), maxLines = 1) },
                        keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done),
                        keyboardActions = KeyboardActions(onDone = { focus.clearFocus() }))
                }
                LazyColumn(Modifier.weight(1f)) {
                    if (matches.isEmpty()) item { Text(stringResource(R.string.pref_no_match), Modifier.padding(24.dp)) }
                    items(matches) { page ->
                        Row(Modifier.fillMaxWidth().heightIn(min = 56.dp).clickable {
                            focus.clearFocus()
                            val destination = page.destination
                            if (destination != null) open(destination.route()) else section = page
                        }.padding(horizontal = 24.dp), verticalAlignment = Alignment.CenterVertically) {
                            Text(stringResource(page.title), Modifier.weight(1f), style = Tokens.type.titleMedium,
                                color = if (page == current) Tokens.colors.accent else Tokens.colors.ink)
                            AppIcon("alt-arrow-right", tint = Tokens.colors.inkMuted)
                        }
                    }
                }
            }
            if (current != null) key(current) {
                Column(Modifier.weight(if (wide) .6f else 1f)) {
                    PageHeader(stringResource(current.title), if (wide) null else if (initial == null) close else back)
                    SettingsDetail(core, current, open)
                }
            }
        }
    }
}

@Composable
private fun SettingsDetail(core: CoreClient, page: Section, open: (Route) -> Unit) {
    val settings by core.settings.collectAsState()
    val sources by core.sources.collectAsState()
    val widgets by core.widgets.collectAsState()
    val system by core.system.collectAsState()
    // Keep the document launchers and pending confirmation alive when the row scrolls offscreen.
    val backup = if (page == Section.Storage) rememberBackupActions(core) else null
    val importer = if (page == Section.Plugins && sources.pluginFolder != null) rememberPluginImport(core) else null
    val browser = if (page == Section.Plugins) key(core) {
        val scope = rememberCoroutineScope()
        remember { PluginBrowser(core, scope) }
    } else null
    LazyColumn(contentPadding = PaddingValues(horizontal = 24.dp, vertical = 8.dp)) {
        items(sections[page].orEmpty(), key = { it.key }) { row -> PreferenceRow(row, settings, core) }
        when (page) {
            Section.Privacy -> {
                item {
                    Text(stringResource(R.string.pref_assets), color = Tokens.colors.inkMuted)
                    Action(R.string.pref_links) { open(RouteKind.Sources.route()) }
                }
                items(sources.sources.filter { it.config.kind != SourceKind.Local }) { source ->
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Text(source.config.name, Modifier.weight(1f))
                        Switch(source.config.enabled, { on ->
                            core.dispatch(Intent.Source(SourceIntent.SetEnabled(source.config.id, on)))
                        })
                    }
                }
                items(widgets.installed) { widget ->
                    val hosts = widget.grants.filterIsInstance<Permission.Net>().map { it.host }
                    if (hosts.isNotEmpty()) Text(widget.name + " · " + hosts.joinToString())
                }
                items(sources.plugins) { plugin ->
                    if (plugin.on && !plugin.reaches.isNullOrEmpty()) Text(plugin.name + " · " + plugin.reaches.orEmpty().joinToString())
                }
            }
            Section.Home -> item {
                Action(R.string.pref_look) { open(RouteKind.Customise.route()) }
                Action(R.string.pref_widgets) { open(RouteKind.WidgetBuilder.route()) }
            }
            Section.Plugins -> {
                if (sources.pluginUpdateAccess || settings.values[SettingKey.PluginsAutoUpdate]?.toString() == "true") {
                    item { UpdateAccess(core, sources.pluginUpdateAccess) }
                }
                if (browser != null) pluginCatalog(browser, settings, sources)
                if (importer != null) item { PluginImportControls(importer) }
                item {
                    Text(stringResource(R.string.catalog_installed), style = Tokens.type.titleLarge,
                        modifier = Modifier.padding(top = 16.dp))
                }
                if (sources.plugins.isEmpty()) item {
                    Text(stringResource(R.string.pref_no_plugins))
                    Action(R.string.pref_add) { open(RouteKind.Sources.route()) }
                }
                items(sources.plugins, key = { it.id }) { plugin -> PluginControls(core, plugin) }
                if (sources.pluginFolder != null) item {
                    Action(R.string.pref_reload) { core.dispatch(Intent.Source(SourceIntent.Plugin(PluginChange.Reload))) }
                }
            }
            Section.Storage -> {
                item { Action(R.string.pref_open_downloads) { open(RouteKind.Downloads.route()) } }
                if (backup != null) item { BackupControls(backup) }
            }
            Section.Scrobbling -> {
                item { Text(stringResource(R.string.pref_service_help_more), color = Tokens.colors.inkMuted) }
                items(LoginService.entries) { service ->
                    Login(core, service, settings.logins.find { it.service == service }?.state ?: LoginState.Off)
                }
                item { Action(R.string.pref_privacy) { open(RouteKind.Settings.route(text = "privacy")) } }
            }
            Section.About -> item {
                Text(if (system.version.isBlank()) stringResource(R.string.pref_unknown)
                    else stringResource(R.string.pref_version, system.version), style = Tokens.type.titleLarge)
                Text(stringResource(R.string.pref_licenses), Modifier.padding(vertical = 16.dp))
                Text(stringResource(R.string.pref_notice))
                var asset by rememberSaveable { mutableStateOf<String?>(null) }
                TextButton({ asset = "" }) { Text(stringResource(R.string.pref_all_notices)) }
                for (name in listOf("Solar-LICENSE.md", "Inter-LICENSE.txt")) {
                    TextButton({ asset = "notices/android/design/src/main/assets/$name" }) {
                        Text(name.substringBefore('-'))
                    }
                }
                asset?.let { NoticeDialog(it, { asset = it }, { asset = null }) }
            }
            else -> Unit
        }
    }
}

@Composable
private fun NoticeDialog(file: String, select: (String) -> Unit, close: () -> Unit) {
    val assets = LocalContext.current.assets
    val notices by produceState<JSONObject?>(null, assets) {
        value = withContext(Dispatchers.IO) {
            runCatching {
                assets.open("notices.json").bufferedReader().use { JSONObject(it.readText()) }
            }.getOrElse { JSONObject() }
        }
    }
    val names = remember(notices) { notices?.keys()?.asSequence()?.toList().orEmpty() }
    var query by rememberSaveable { mutableStateOf("") }
    AlertDialog(
        onDismissRequest = { if (file.isEmpty()) close() else select("") },
        confirmButton = { Action(R.string.pref_cancel, onClick = close) },
        dismissButton = {
            if (file.isNotEmpty()) Action(R.string.pref_all_notices) { select("") }
        },
        text = {
            when {
                notices == null -> CircularProgressIndicator()
                names.isEmpty() || (file.isNotEmpty() && file !in names) ->
                    Text(stringResource(R.string.pref_no_licences))
                file.isEmpty() -> Column {
                    Field(query, { query = it }, singleLine = true,
                        label = { Text(stringResource(R.string.pref_find_notice)) })
                    val matches = names.filter { it.contains(query, ignoreCase = true) }
                    LazyColumn {
                        if (matches.isEmpty()) item { Text(stringResource(R.string.pref_no_match)) }
                        items(matches) { name ->
                            TextButton({ select(name) }) { Text(name) }
                        }
                    }
                }
                else -> {
                    // The dependency index can exceed a single Compose text layout.
                    val lines = remember(file, notices) { notices?.optString(file).orEmpty().lines() }
                    LazyColumn {
                        item { Text(file, style = Tokens.type.titleMedium) }
                        items(lines) { Text(it) }
                    }
                }
            }
        },
    )
}

@Composable
private fun Login(core: CoreClient, service: LoginService, state: LoginState) {
    var token by remember { mutableStateOf("") }
    val title = when (service) {
        LoginService.ListenBrainz -> R.string.pref_lb
        LoginService.LastFm -> R.string.pref_lfm
        LoginService.Translate -> R.string.pref_translation_key
    }
    Column(Modifier.padding(vertical = 16.dp)) {
        Text(stringResource(title), style = Tokens.type.titleMedium)
        when (state) {
            is LoginState.On -> Text(state.name)
            is LoginState.Waiting -> Text(stringResource(R.string.pref_wait))
            is LoginState.Failed -> Text(stringResource(R.string.pref_sign_failed), color = Tokens.colors.danger)
            LoginState.Off -> Unit
        }
        if (state is LoginState.On || state is LoginState.Waiting) {
            Action(R.string.pref_logout) { core.dispatch(Intent.Settings(SettingsIntent.Logout(service))) }
        } else {
            if (service != LoginService.LastFm) SecretField(R.string.pref_token, token) { token = it }
            Action(R.string.pref_login, service == LoginService.LastFm || token.isNotBlank()) {
                core.dispatch(Intent.Settings(SettingsIntent.Login(service, token.takeIf { it.isNotBlank() }?.let { Secret(it) })))
                token = ""
            }
        }
    }
}

@Composable
private fun UpdateAccess(core: CoreClient, saved: Boolean) {
    var input by remember(saved) { mutableStateOf("") }
    fun save(value: Secret?) {
        core.dispatch(Intent.Source(SourceIntent.Plugin(PluginChange.UpdateAccess(value))))
        input = ""
    }
    Column(Modifier.fillMaxWidth().padding(vertical = 8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Text(stringResource(R.string.plugin_update_access_help), color = Tokens.colors.inkMuted)
        SecretField(R.string.plugin_update_access, input) { input = it }
        Action(R.string.pref_save, enabled = input.isNotBlank()) { save(Secret(input.trim())) }
        if (saved) Action(R.string.plugin_forget_access) { save(null) }
    }
}

@Composable
private fun PluginControls(core: CoreClient, plugin: PluginStatus) {
    fun send(change: PluginChange) = core.dispatch(Intent.Source(SourceIntent.Plugin(change)))
    Row(Modifier.fillMaxWidth().heightIn(min = 56.dp)
        .toggleable(plugin.on, role = Role.Switch) { send(PluginChange.Toggle(plugin.id, it)) },
        verticalAlignment = Alignment.CenterVertically) {
        Column(Modifier.weight(1f)) {
            Text(plugin.name, style = Tokens.type.titleMedium)
            val state = when (plugin.state) {
                PluginState.Off -> R.string.plugin_disabled
                PluginState.Starting -> R.string.plugin_starting
                PluginState.Running -> R.string.plugin_running
                is PluginState.Failed -> R.string.plugin_failed
            }
            Text(listOf(plugin.version, stringResource(state)).filter(String::isNotBlank).joinToString(" · "),
                color = Tokens.colors.inkMuted)
        }
        Switch(plugin.on, null)
    }
    if (plugin.description.isNotBlank()) Text(plugin.description, color = Tokens.colors.inkMuted)
    plugin.reaches?.takeIf { it.isNotEmpty() }?.let {
        Text(stringResource(R.string.plugin_hosts, it.joinToString()), color = Tokens.colors.inkMuted)
    }
    if (plugin.state is PluginState.Failed) Text(stringResource(R.string.plugin_retry), color = Tokens.colors.danger)
    if (!plugin.on && plugin.reaches != null) {
        var removing by remember(plugin.id) { mutableStateOf(false) }
        Action(R.string.plugin_remove_files) { removing = true }
        if (removing) AlertDialog(
            onDismissRequest = { removing = false },
            title = { Text(stringResource(R.string.plugin_remove_title, plugin.name)) },
            text = { Text(stringResource(R.string.plugin_remove_help)) },
            confirmButton = {
                Action(R.string.pref_remove) {
                    removing = false
                    send(PluginChange.RemoveFiles(plugin.id))
                }
            },
            dismissButton = { Action(R.string.pref_cancel) { removing = false } },
        )
    }
    for (option in plugin.options) key(option.key) {
        fun save(input: String?) = send(PluginChange.Set(plugin.id, option.key, input?.let { Secret(it) }))
        Text(option.label, style = Tokens.type.titleSmall)
        when (val type = option.kind) {
            PluginOptionKind.Switch -> Switch(option.value.toBoolean(), { save(it.toString()) })
            is PluginOptionKind.Choice -> Dropdown(type.options, type.options.indexOf(option.value)) { save(type.options[it]) }
            else -> {
                var draft by remember(option.value) { mutableStateOf(option.value) }
                if (type == PluginOptionKind.Secret) SecretField(R.string.pref_token, draft) { draft = it }
                else Field(draft, { draft = it }, singleLine = true)
                Action(R.string.pref_save) { save(draft); if (type == PluginOptionKind.Secret) draft = "" }
            }
        }
        if (option.help.isNotEmpty()) Text(option.help, color = Tokens.colors.inkMuted)
        if (option.kept) Action(R.string.pref_reset) { save(null) }
    }
}
