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

internal fun runCommand(core: CoreClient, request: UiRequest.Command, open: (Route) -> Unit): Int? {
    val area = when (request.id) {
        "play-pause", "next", "previous", "home.hideTiles", "home.loosen" -> "app"
        "like-song" -> "library"
        "lobby", "search", "mute" -> null
        else -> return R.string.shell_command_unknown
    }
    val grants = request.grants
    if (grants != null && (area == null || Permission.Do(area) !in grants)) return R.string.shell_command_refused
    when (request.id) {
        // The visible lobby observes this request and owns the temporary visibility state.
        "home.hideTiles" -> Unit
        "home.loosen" -> open(RouteKind.Customise.route())
        "lobby" -> open(RouteKind.Home.route())
        "search" -> open(RouteKind.Search.route())
        "play-pause" -> core.dispatch(Intent.Playback(PlaybackIntent.Toggle))
        "next" -> core.dispatch(Intent.Playback(PlaybackIntent.Next))
        "previous" -> core.dispatch(Intent.Playback(PlaybackIntent.Previous))
        "mute" -> core.dispatch(Intent.Playback(PlaybackIntent.SetMuted(!core.playback.value.dsp.muted)))
        "like-song" -> core.playback.value.track?.let {
            core.dispatch(Intent.Library(LibraryIntent.SetLiked(PlayTarget.Tracks(listOf(it.id)), !it.state.liked)))
        }
    }
    return null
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
                val error = runCommand(core, request, open)
                if (error != null) messages.showSnackbar(context.getString(error))
            }
            UiRequest.Raise -> context.startActivity(AndroidIntent(context, MainActivity::class.java)
                .addFlags(AndroidIntent.FLAG_ACTIVITY_REORDER_TO_FRONT or AndroidIntent.FLAG_ACTIVITY_SINGLE_TOP))
            is UiRequest.Browse -> Unit
        }
        core.done(entry)
    }
}
