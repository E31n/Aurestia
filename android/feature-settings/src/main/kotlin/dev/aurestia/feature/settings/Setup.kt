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
    if (uri.host.isNullOrBlank() || uri.port !in -1..65535 || uri.userInfo != null ||
        uri.query != null || uri.fragment != null) return null
    val path = uri.rawPath.trimEnd('/').removeSuffix("/rest").removeSuffix("/web").trimEnd('/')
    return "$scheme://${uri.rawAuthority}$path"
}

// The native local provider opens paths. A document URI or opaque cloud ID
// cannot be used as one. Only accept a path within the selected volume.
internal fun localPath(document: String, primary: String): String? {
    val volume = document.substringBefore(':')
    if (':' !in document) return null
    val root = when {
        volume.equals("primary", true) -> primary
        volume.matches(Regex("[a-fA-F0-9]{4}-[a-fA-F0-9]{4}")) -> "/storage/$volume"
        else -> return null
    }
    val parts = document.substringAfter(':').split('/')
    if (parts.any { it.isEmpty() || it == ".." || it == "." }) return null
    return root.trimEnd('/') + "/" + parts.joinToString("/")
}
