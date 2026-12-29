package dev.aurestia.feature.settings

import dev.aurestia.bridge.*
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.serialization.json.JsonObject

internal fun problem(code: ErrorCode) = when (code) {
    ErrorCode.Unauthorized, ErrorCode.PermissionDenied -> R.string.pref_wrong_password
    ErrorCode.Timeout, ErrorCode.Offline -> R.string.pref_network
    ErrorCode.NotFound, ErrorCode.InvalidInput -> R.string.pref_bad_address
    is ErrorCode.Certificate -> R.string.pref_certificate
    else -> R.string.pref_failed
}

internal fun server(
    kind: SourceKind,
    name: String,
    address: String,
    username: String,
    existing: SourceConfig?,
): SourceConfig? {
    val url = serverAddress(address) ?: return null
    val user = username.trim().takeUnless { it.isEmpty() || kind == SourceKind.HttpPlugin }
    val options = existing?.takeIf { it.baseUrl == url && it.username == user }?.options ?: JsonObject(emptyMap())
    return SourceConfig(existing?.id ?: 0, kind, name.trim(), existing?.enabled ?: true,
        existing?.priority ?: 0, url, user, options)
}

/** Dispatch queues a command. Only a matching published source confirms that the core accepted it. */
internal suspend fun CoreClient.saveSource(config: SourceConfig, secret: Secret?, original: SourceConfig? = null): Boolean {
    if (config.baseUrl?.startsWith("https://") != true) return false
    val before = sources.value.sources.associateBy { it.config.id }
    val add = config.id == 0L
    if (original != null && before[config.id]?.config != original) return false
    if (!add && before[config.id] == null) return false
    if (!add && before[config.id]?.config == config && secret == null) return true
    val lastNotice = notices.value.maxOfOrNull { it.id } ?: 0L
    dispatch(Intent.Source(if (add) SourceIntent.Add(config, secret) else SourceIntent.Update(config, secret)))
    // A credential-only edit can leave the status identical. Wait for the
    // post-commit notification instead of racing the queued edit with a probe.
    if (!add && secret != null) {
        return withTimeoutOrNull(15_000) {
            notices.first { list -> list.any {
                it.id > lastNotice && it.value.key == "sources.credentials-saved" &&
                    it.value.args["id"] == config.id.toString()
            } }
        } != null
    }
    return withTimeoutOrNull(15_000) {
        sources.first { slice ->
            slice.sources.any { status ->
                val saved = status.config
                val matchesId = if (add) saved.id !in before && saved.id > 0 else saved.id == config.id
                matchesId && status != before[saved.id] && saved.kind == config.kind && saved.name == config.name &&
                    saved.username == config.username && saved.baseUrl?.let(::serverAddress) == config.baseUrl &&
                    saved.libraryIds() == config.libraryIds()
            }
        }
    } != null
}
