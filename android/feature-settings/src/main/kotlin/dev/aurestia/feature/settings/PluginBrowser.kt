package dev.aurestia.feature.settings

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import dev.aurestia.bridge.*
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonPrimitive

internal const val OFFICIAL_PLUGINS = "E31n/Aurestia-Plugins"
internal val pluginRepositoriesKey = SettingKey.Ui("plugins.repositories")

private val githubRepository = Regex(
    """(?:(?:https://)?github\.com/)?([a-z0-9](?:[a-z0-9-]{0,37}[a-z0-9])?)/([a-z0-9._-]{1,100}?)(?:\.git)?/?""",
    RegexOption.IGNORE_CASE,
)

internal fun pluginRepository(input: String): String? {
    val (owner, name) = githubRepository.matchEntire(input.trim())?.destructured ?: return null
    if (name == "." || name == ".." || "--" in owner) return null
    return "$owner/$name"
}

internal fun pluginRepositories(value: JsonElement?): List<String> =
    (value as? JsonArray).orEmpty().mapNotNull {
        (it as? JsonPrimitive)?.takeIf { entry -> entry.isString }?.content?.let(::pluginRepository)
    }.distinctBy { it.lowercase() }

// Keep the query scoped to the Plugins page, independent of the lifetime of a lazy list row.
internal class PluginBrowser(private val core: CoreClient, private val scope: CoroutineScope) {
    var input by mutableStateOf("")
        private set
    var catalog by mutableStateOf<PluginCatalog?>(null)
        private set
    var loading by mutableStateOf(false)
        private set
    var failed by mutableStateOf(false)
        private set
    var failure by mutableStateOf<ErrorCode?>(null)
        private set
    private var request: Job? = null

    fun edit(text: String) {
        request?.cancel()
        input = text
        loading = false
        failed = false
        failure = null
        catalog = null
    }

    fun browse(text: String = input) {
        val repo = pluginRepository(text) ?: return
        edit(repo)
        loading = true
        request = scope.launch {
            var reason: ErrorCode? = null
            val result = try {
                val value = (core.query(Query.PluginCatalog(repo)) as QueryResult.PluginCatalog).value
                require(value.repository.equals(repo, ignoreCase = true) && value.digest.isNotBlank())
                value
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (error: CoreException) {
                reason = error.error.code
                null
            } catch (_: Exception) {
                null
            }
            // A native query may return even after an edit, refresh or navigation cancelled it.
            if (!isActive) return@launch
            loading = false
            failed = result == null
            failure = reason
            catalog = result
            if (result != null) {
                val saved = pluginRepositories(core.settings.value.values[pluginRepositoriesKey])
                if (saved.none { it.equals(repo, ignoreCase = true) }) save(saved + result.repository)
            }
        }
    }

    fun forget(repo: String) {
        if (pluginRepository(input).equals(repo, ignoreCase = true)) edit("")
        val saved = pluginRepositories(core.settings.value.values[pluginRepositoriesKey])
        save(saved.filterNot { it.equals(repo, ignoreCase = true) })
    }

    private fun save(repositories: List<String>) {
        val value = JsonArray(repositories.map { JsonPrimitive(it) })
        core.dispatch(Intent.Settings(SettingsIntent.Set(pluginRepositoriesKey, value)))
    }

    fun install(reviewed: PluginCatalog, plugin: CatalogPlugin) {
        val sources = core.sources.value
        if (catalog !== reviewed || plugin !in reviewed.plugins) return
        if (sources.pluginInstall?.busy == true || sources.plugins.any { it.id == plugin.id }) return
        val change = PluginChange.Install(repository = reviewed.repository, id = plugin.id, digest = reviewed.digest)
        core.dispatch(Intent.Source(SourceIntent.Plugin(change)))
    }
}
