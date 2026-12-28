package dev.aurestia.feature.settings

import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.provider.Settings
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import dev.aurestia.bridge.CoreClient
import dev.aurestia.bridge.SourceIntent
import java.net.URI
import java.net.InetAddress

private const val LAN = "android.permission.ACCESS_LOCAL_NETWORK"

// Do not resolve a server name just to decide whether we should ask for access.
internal fun localServer(address: String?): Boolean {
    val host = address?.let { runCatching { URI(it).host }.getOrNull() }
        ?.removeSurrounding("[", "]")?.lowercase()?.trimEnd('.') ?: return false
    if (host.isBlank() || host == "localhost") return false
    if (':' in host) {
        val ip = runCatching { InetAddress.getByName(host.substringBefore('%')) }.getOrNull() ?: return false
        return ip.isSiteLocalAddress || ip.isLinkLocalAddress || (ip.address[0].toInt() and 254) == 252
    }
    if ('.' !in host || host.endsWith(".local") || host.endsWith(".lan") || host.endsWith(".home.arpa")) return true
    val octets = host.split('.').map { it.toIntOrNull()?.takeIf { n -> n in 0..255 } ?: return false }
    if (octets.size != 4) return false
    val (a, b) = octets
    return a == 10 || a == 172 && b in 16..31 || a == 192 && b == 168 || a == 169 && b == 254
}

@Composable
fun LocalNetworkAccess(address: String?, onReady: @Composable () -> Unit) {
    if (Build.VERSION.SDK_INT < 37 || !localServer(address)) {
        onReady()
        return
    }
    NetworkGate(onReady = onReady)
}

@Composable
fun SavedServerAccess(core: CoreClient) {
    if (Build.VERSION.SDK_INT < 37) return
    val sources by core.sources.collectAsState()
    val local = sources.sources.filter { it.config.enabled && localServer(it.config.baseUrl) }
    if (local.isEmpty()) return
    var dismissed by rememberSaveable { mutableStateOf(false) }
    if (!dismissed) NetworkGate(dismiss = { dismissed = true }, granted = {
        for (source in local) core.dispatch(dev.aurestia.bridge.Intent.Source(SourceIntent.Rescan(source.config.id, false)))
    }) {}
}

/** A DNS name can resolve to a private address even without a LAN suffix. */
@Composable
internal fun NetworkAccessAfterFailure(address: String?) {
    if (Build.VERSION.SDK_INT >= 37 && !localServer(address)) NetworkGate {}
}

@Composable
private fun NetworkGate(
    dismiss: (() -> Unit)? = null,
    granted: () -> Unit = {},
    onReady: @Composable () -> Unit,
) {
    val context = LocalContext.current
    fun allowed() = context.checkSelfPermission(LAN) == PackageManager.PERMISSION_GRANTED
    var access by remember { mutableStateOf(allowed()) }
    var denied by rememberSaveable { mutableStateOf(false) }
    fun refresh(ok: Boolean) {
        val changed = ok && !access
        access = ok
        if (changed) granted()
    }
    LifecycleEventEffect(Lifecycle.Event.ON_RESUME) { refresh(allowed()) }
    val request = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { ok ->
        denied = !ok
        refresh(ok)
    }
    if (access) {
        onReady()
        return
    }
    val help = stringResource(if (denied) R.string.lan_denied else R.string.lan_reason)
    val action = stringResource(if (denied) R.string.lan_settings else R.string.lan_grant)
    val ask: () -> Unit = {
        if (denied) context.startActivity(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS,
            Uri.fromParts("package", context.packageName, null)))
        else request.launch(LAN)
    }
    if (dismiss == null) {
        Text(help)
        Button(onClick = ask) { Text(action) }
    } else {
        AlertDialog(onDismissRequest = dismiss, title = { Text(stringResource(R.string.lan_title)) },
            text = { Text(help) }, confirmButton = { TextButton(ask) { Text(action) } },
            dismissButton = { TextButton(dismiss) { Text(stringResource(R.string.lan_later)) } })
    }
}
