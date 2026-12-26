package dev.aurestia.aurestia

import android.content.ActivityNotFoundException
import android.content.Intent as AndroidIntent
import android.net.Uri
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.aurestia.bridge.*
import dev.aurestia.design.route
import kotlinx.coroutines.launch

internal fun routeForLink(uri: Uri): Route? {
    if (uri.scheme != "aurestia" || !uri.isHierarchical) return null
    val kind = RouteKind.entries.find { it.name.equals(uri.host, ignoreCase = true) } ?: return null
    val id = uri.pathSegments.firstOrNull()?.toLongOrNull()
    if (kind in listOf(RouteKind.Album, RouteKind.Artist, RouteKind.Playlist) && id == null) return null
    return kind.route(id, if (kind == RouteKind.Search) uri.getQueryParameter("q") else null)
}

@Composable
internal fun Requests(core: CoreClient, messages: SnackbarHostState, open: (Route) -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val notices by core.notices.collectAsStateWithLifecycle()
    val requests by core.requests.collectAsStateWithLifecycle()
    val first = notices.firstOrNull()
    LaunchedEffect(first?.id) {
        val notice = first?.value ?: return@LaunchedEffect
        var message = context.getString(noticeString(notice.key) ?: R.string.shell_notice)
        for ((name, text) in notice.args) message = message.replace("{$name}", text)
        val action = notice.action
        val label = if (action == null) null else context.getString(noticeString(notice.key + "-action") ?: R.string.shell_action)
        val answer = messages.showSnackbar(message, label, duration = SnackbarDuration.Long)
        if (action != null && answer == SnackbarResult.ActionPerformed) core.dispatch(action)
        core.done(first)
    }
    val entry = requests.firstOrNull() ?: return
    fun failed() {
        scope.launch { messages.showSnackbar(context.getString(R.string.shell_failed)) }
    }
    val request = entry.value
    if (request is UiRequest.Browse) {
        val uri = Uri.parse(request.url.value)
        val dismiss = { core.done(entry) }
        AlertDialog(onDismissRequest = dismiss, title = { Text(stringResource(R.string.shell_browse_title)) },
            text = { Text(uri.toString() + "\n\n" + stringResource(R.string.shell_browse_help)) },
            confirmButton = {
                TextButton({
                    dismiss()
                    if (uri.scheme in listOf("http", "https") && !uri.host.isNullOrBlank()) {
                        try { context.startActivity(AndroidIntent(AndroidIntent.ACTION_VIEW, uri)) }
                        catch (_: ActivityNotFoundException) { failed() }
                        catch (_: SecurityException) { failed() }
                    } else failed()
                }) { Text(stringResource(R.string.shell_browse_open)) }
            }, dismissButton = { TextButton(dismiss) { Text(stringResource(R.string.shell_browse_cancel)) } })
    } else LaunchedEffect(entry.id) {
        when (request) {
            is UiRequest.Open -> open(request.route)
            is UiRequest.Command -> {
                val message = if (request.grants != null) R.string.shell_command_refused else R.string.shell_command_unknown
                messages.showSnackbar(context.getString(message))
            }
            UiRequest.Raise -> context.startActivity(AndroidIntent(context, MainActivity::class.java)
                .addFlags(AndroidIntent.FLAG_ACTIVITY_REORDER_TO_FRONT or AndroidIntent.FLAG_ACTIVITY_SINGLE_TOP))
            is UiRequest.Browse -> Unit
        }
        core.done(entry)
    }
}
