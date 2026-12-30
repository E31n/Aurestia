package dev.aurestia.feature.settings

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import dev.aurestia.bridge.*
import dev.aurestia.design.Field
import dev.aurestia.design.Tokens

internal fun LazyListScope.pluginCatalog(browser: PluginBrowser, settings: SettingsSlice, sources: SourcesSlice) {
    val saved = pluginRepositories(settings.values[pluginRepositoriesKey])
    item { RepositoryInput(browser) }
    val official = saved.find { it.equals(OFFICIAL_PLUGINS, ignoreCase = true) }
    item { RepositoryLink(browser, official ?: OFFICIAL_PLUGINS, official != null, official = true) }
    items(saved.filterNot { it == official }) { RepositoryLink(browser, it, saved = true) }

    if (browser.loading) item {
        Text(stringResource(R.string.catalog_loading, browser.input))
        LinearProgressIndicator(Modifier.fillMaxWidth())
    }
    if (browser.failed) item {
        val hint = when (browser.failure) {
            ErrorCode.Offline -> R.string.catalog_offline
            is ErrorCode.RateLimited -> R.string.catalog_rate_limit
            ErrorCode.NotFound -> R.string.catalog_not_found
            else -> R.string.catalog_failed
        }
        Text(stringResource(hint), color = Tokens.colors.danger)
    }
    val catalog = browser.catalog
    val install = sources.pluginInstall
    if (install?.busy == true && (catalog == null || !catalog.repository.equals(install.repository, ignoreCase = true) ||
            catalog.plugins.none { it.id == install.id })) {
        item {
            Text(stringResource(R.string.catalog_install_progress, install.id, install.repository))
            LinearProgressIndicator(Modifier.fillMaxWidth())
        }
    }
    if (catalog == null) return
    item {
        Text(stringResource(R.string.catalog_release, catalog.repository, catalog.version),
            style = Tokens.type.titleMedium, modifier = Modifier.padding(top = 12.dp))
        if (catalog.plugins.isEmpty()) Text(stringResource(R.string.catalog_empty))
    }
    val installed = sources.plugins.associateBy { it.id }
    items(catalog.plugins) { plugin ->
        CatalogEntry(browser, catalog, plugin, installed[plugin.id], install)
    }
}

@Composable
private fun RepositoryInput(browser: PluginBrowser) {
    val focus = LocalFocusManager.current
    val valid = pluginRepository(browser.input) != null
    fun browse() {
        if (valid && !browser.loading) {
            focus.clearFocus()
            browser.browse()
        }
    }
    Column(Modifier.padding(top = 12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Text(stringResource(R.string.catalog_title), style = Tokens.type.titleLarge)
        Text(stringResource(R.string.catalog_help), color = Tokens.colors.inkMuted)
        Field(
            browser.input, browser::edit, Modifier.fillMaxWidth(), singleLine = true,
            label = { Text(stringResource(R.string.catalog_repository)) },
            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri, imeAction = ImeAction.Go),
            keyboardActions = KeyboardActions(onGo = { browse() }),
        )
        if (browser.input.isNotBlank() && !valid) {
            Text(stringResource(R.string.catalog_invalid), color = Tokens.colors.danger)
        }
        val label = when {
            browser.failed -> R.string.pref_retry
            browser.catalog != null -> R.string.catalog_refresh
            else -> R.string.catalog_browse
        }
        Button(::browse, Modifier.fillMaxWidth().heightIn(min = 48.dp), enabled = valid && !browser.loading) {
            Text(stringResource(label))
        }
    }
}

@Composable
private fun RepositoryLink(browser: PluginBrowser, repo: String, saved: Boolean, official: Boolean = false) {
    val focus = LocalFocusManager.current
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        TextButton(
            onClick = {
                focus.clearFocus()
                browser.browse(repo)
            },
            modifier = Modifier.weight(1f),
            enabled = !browser.loading || !repo.equals(browser.input, ignoreCase = true),
        ) {
            Column(Modifier.fillMaxWidth()) {
                if (official) Text(stringResource(R.string.catalog_official))
                Text(repo)
            }
        }
        if (saved) Action(R.string.catalog_forget) { browser.forget(repo) }
    }
}

@Composable
private fun CatalogEntry(
    browser: PluginBrowser,
    catalog: PluginCatalog,
    plugin: CatalogPlugin,
    installed: PluginStatus?,
    install: PluginInstall?,
) {
    val active = install?.takeIf { it.repository.equals(catalog.repository, ignoreCase = true) && it.id == plugin.id }
    val busy = install?.busy == true
    var reviewing by remember(catalog, plugin.id, installed, busy) { mutableStateOf(false) }
    val row = Modifier.fillMaxWidth().heightIn(min = 56.dp)
    Column(Modifier.padding(vertical = 12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Row(
            if (installed != null) row else row.toggleable(false, enabled = !busy, role = Role.Switch) { reviewing = true },
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Column(Modifier.weight(1f)) {
                Text(plugin.title, style = Tokens.type.titleMedium)
                Text(stringResource(R.string.catalog_byline, plugin.version, plugin.author), color = Tokens.colors.inkMuted)
                if (plugin.description.isNotBlank()) Text(plugin.description)
                Text(
                    if (plugin.hosts.isEmpty()) stringResource(R.string.plugin_offline)
                    else stringResource(R.string.plugin_hosts, plugin.hosts.joinToString()),
                    color = Tokens.colors.inkMuted,
                )
            }
            if (installed == null) Switch(false, null, enabled = !busy)
        }
        if (installed != null) {
            Text(stringResource(R.string.catalog_installed_id, plugin.id, installed.name))
        }
        when {
            active?.busy == true -> {
                Text(stringResource(R.string.catalog_installing))
                LinearProgressIndicator(Modifier.fillMaxWidth())
            }
            active?.error != null -> {
                Text(active.error.orEmpty().ifBlank { stringResource(R.string.catalog_install_failed) }, color = Tokens.colors.danger)
                if (installed == null) {
                    Action(R.string.pref_retry) { reviewing = true }
                } else if (!installed.on) {
                    Text(stringResource(R.string.catalog_enable_retry), color = Tokens.colors.inkMuted)
                }
            }
        }
    }
    if (reviewing) {
        ReviewCatalogPlugin(catalog, plugin, dismiss = { reviewing = false }) {
            reviewing = false
            browser.install(catalog, plugin)
        }
    }
}

@Composable
private fun ReviewCatalogPlugin(catalog: PluginCatalog, plugin: CatalogPlugin, dismiss: () -> Unit, confirm: () -> Unit) {
    AlertDialog(
        onDismissRequest = dismiss,
        title = { Text(stringResource(R.string.plugin_review)) },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(plugin.title, style = Tokens.type.titleMedium)
                Text(stringResource(R.string.catalog_byline, plugin.version, plugin.author))
                Text(stringResource(R.string.catalog_identity, catalog.repository, plugin.id))
                Text(stringResource(R.string.plugin_network), style = MaterialTheme.typography.titleSmall)
                Text(plugin.hosts.joinToString("\n").ifEmpty { stringResource(R.string.plugin_offline) })
                Text(stringResource(R.string.catalog_trust))
            }
        },
        confirmButton = { Action(R.string.catalog_install, onClick = confirm) },
        dismissButton = { Action(R.string.pref_cancel, onClick = dismiss) },
    )
}
