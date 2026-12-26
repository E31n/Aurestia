package dev.aurestia.feature.settings

import dev.aurestia.bridge.*
import kotlinx.serialization.json.*

internal fun folder(path: String) = SourceConfig(
    0, SourceKind.Local, path.substringAfterLast('/'), true, 0, null, null,
    buildJsonObject {
        putJsonArray("roots") {
            addJsonObject {
                put("id", "root")
                put("path", path)
            }
        }
    },
)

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

internal fun CoreClient.saveSource(config: SourceConfig, secret: Secret? = null) {
    val action = if (config.id == 0L) SourceIntent.Add(config, secret) else SourceIntent.Update(config, secret)
    dispatch(Intent.Source(action))
}
