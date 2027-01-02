package dev.aurestia.aurestia

import android.content.Intent
import android.net.Uri
import android.os.Bundle
import android.view.View
import android.view.ViewTreeObserver
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.runtime.*
import androidx.compose.foundation.layout.*
import androidx.compose.material3.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import dev.aurestia.feature.settings.SavedServerAccess
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.platform.LocalView
import androidx.core.view.WindowCompat
import dev.aurestia.bridge.ArtState
import dev.aurestia.bridge.CoreClient
import dev.aurestia.bridge.Intent as CoreIntent
import dev.aurestia.bridge.RouteKind
import dev.aurestia.bridge.ThemeIntent
import dev.aurestia.design.*
import dev.aurestia.feature.connect.registerConnect
import dev.aurestia.feature.discover.registerDiscover
import dev.aurestia.feature.settings.registerSettings
import dev.aurestia.feature.library.registerLibrary
import dev.aurestia.feature.lyrics.LyricsScreen
import dev.aurestia.feature.player.registerPlayer
import dev.aurestia.feature.sound.registerSound
import androidx.lifecycle.compose.collectAsStateWithLifecycle

/** Test applications can supply a client without starting the native playback service. */
interface ScreenHost { val client: CoreClient }

/** Nothing of the window is drawn before this, so Android keeps its launch screen with the logo. */
internal fun View.holdLaunchScreen(until: () -> Boolean) {
    viewTreeObserver.addOnPreDrawListener(object : ViewTreeObserver.OnPreDrawListener {
        override fun onPreDraw(): Boolean {
            if (!until()) return false
            viewTreeObserver.removeOnPreDrawListener(this)
            return true
        }
    })
}

/** The lobby's pictures should be there when it opens. A slow one comes later. */
internal suspend fun CoreClient.awaitLobby() {
    withTimeoutOrNull(1500) {
        home.first { it.scene !is ArtState.Loading && (it.doc.hero == null || it.hero !is ArtState.Loading) }
    }
}

class MainActivity : ComponentActivity() {
    private var pending by mutableStateOf<Uri?>(null)

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        pending = if (savedInstanceState == null) incoming(intent)
            else savedInstanceState.getString("pending")?.let(Uri::parse)
        var drawn = false
        window.decorView.holdLaunchScreen { drawn }
        setContent {
            var client by remember { mutableStateOf((application as? ScreenHost)?.client) }
            var failed by remember { mutableStateOf(false) }
            var attempt by remember { mutableIntStateOf(0) }
            val core = client
            if (core == null) {
                LaunchedEffect(attempt) {
                    try {
                        val app = application as AurestiaApplication
                        // Media3 belongs to the main looper. Database setup and
                        // the initial UniFFI snapshots can then run off it.
                        app.backend
                        val opened = withContext(Dispatchers.IO) { app.core }
                        if (pending == null) opened.awaitLobby()
                        client = opened
                    } catch (cancel: CancellationException) {
                        throw cancel
                    } catch (_: Exception) {
                        failed = true
                    }
                }
                // The launch screen covers this until the app is there. Only a failure is ever shown, on the same black.
                Surface(Modifier.fillMaxSize(), color = Color.Black, contentColor = Color.White) {
                    Column(Modifier.padding(24.dp), horizontalAlignment = Alignment.CenterHorizontally,
                        verticalArrangement = Arrangement.spacedBy(16.dp, Alignment.CenterVertically)) {
                        if (failed) {
                            SideEffect { drawn = true }
                            Text(stringResource(R.string.shell_open_failed))
                            Button(onClick = { failed = false; attempt++ }) { Text(stringResource(R.string.shell_retry_open)) }
                        } else if (attempt > 0) {
                            CircularProgressIndicator()
                            Text(stringResource(R.string.shell_opening))
                        }
                    }
                }
                return@setContent
            }
            SideEffect { drawn = true }
            SystemAppearance(core)
            val theme by core.theme.collectAsStateWithLifecycle()
            val registry = remember { screens() }
            val settings by core.settings.collectAsStateWithLifecycle()
            AurestiaTheme(theme, settings) {
                val light = Tokens.colors.background.luminance() > .45f
                val view = LocalView.current
                SideEffect {
                    val controller = WindowCompat.getInsetsController(window, view)
                    controller.isAppearanceLightStatusBars = light
                    controller.isAppearanceLightNavigationBars = light
                }
                SavedServerAccess(core)
                val uri = pending
                LiveAudio(application as? AurestiaApplication) {
                    AppScaffold(core, registry, uri?.let(::routeForLink)) { pending = null }
                }
                if (uri?.scheme == "content") ExternalAudio(core, uri) { pending = null }
            }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        incoming(intent)?.let { pending = it }
    }

    override fun onSaveInstanceState(outState: Bundle) {
        outState.putString("pending", pending?.toString())
        super.onSaveInstanceState(outState)
    }

    internal fun incoming(intent: Intent): Uri? = intent.data?.takeIf {
        intent.action == Intent.ACTION_VIEW && (it.scheme == "aurestia" ||
            (it.scheme == "content" && intent.type?.startsWith("audio/") == true))
    }
}

@Composable
internal fun SystemAppearance(core: CoreClient) {
    // Keep the device value current even while an explicit theme wins in the engine.
    val systemDark = isSystemInDarkTheme()
    LaunchedEffect(core, systemDark) {
        core.dispatch(CoreIntent.Theme(ThemeIntent.SystemLooks(systemDark)))
    }
}

internal fun screens() = ScreenRegistry().also { registry ->
    registry.register(RouteKind.Home) { core, _, open, _ -> Lobby(core, open) }
    registry.register(RouteKind.Customise) { core, _, open, back -> LobbyOptions(core, false, open, back) }
    registry.register(RouteKind.WidgetBuilder) { core, _, open, back -> LobbyOptions(core, true, open, back) }
    registerLibrary(registry)
    registerSound(registry)
    registerSettings(registry)
    registerDiscover(registry)
    registerConnect(registry)
    registerPlayer(registry) { LyricsScreen(it) }
}
