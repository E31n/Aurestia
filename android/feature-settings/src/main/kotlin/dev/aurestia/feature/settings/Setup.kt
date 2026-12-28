package dev.aurestia.feature.settings

import java.net.URI

internal enum class Way { Phone, Server, Both }
internal enum class Step { Choose, Folder, Server, Look }

internal fun Way.steps(): List<Step> = buildList {
    add(Step.Choose)
    if (this@steps != Way.Server) add(Step.Folder)
    if (this@steps != Way.Phone) add(Step.Server)
    add(Step.Look)
}

internal fun serverAddress(input: String): String? {
    val raw = input.trim()
    if (raw.isBlank()) return null
    val uri = runCatching { URI(if ("://" in raw) raw else "https://$raw") }.getOrNull() ?: return null
    val scheme = uri.scheme?.lowercase()
    if (scheme != "https" && scheme != "http") return null
    if (uri.host.isNullOrBlank() || uri.port !in -1..65535 || uri.port == 0 || uri.userInfo != null ||
        uri.rawAuthority.endsWith(':') || uri.query != null || uri.fragment != null) return null
    val path = uri.normalize().rawPath.trimEnd('/').removeSuffix("/rest").removeSuffix("/web").trimEnd('/')
    val defaultPort = if (scheme == "https") 443 else 80
    val port = if (uri.port == -1 || uri.port == defaultPort) "" else ":${uri.port}"
    return "$scheme://${uri.host.lowercase()}$port$path"
}
