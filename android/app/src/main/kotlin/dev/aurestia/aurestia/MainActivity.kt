package dev.aurestia.aurestia

import android.content.Intent
import android.net.Uri
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.runtime.*
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.platform.LocalView
import androidx.core.view.WindowCompat
import dev.aurestia.bridge.CoreClient
import dev.aurestia.bridge.RouteKind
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

class MainActivity : ComponentActivity() {
    private var pending by mutableStateOf<Uri?>(null)

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        pending = if (savedInstanceState == null) incoming(intent)
            else savedInstanceState.getString("pending")?.let(Uri::parse)
        val core = (application as? ScreenHost)?.client ?: (application as AurestiaApplication).core
        setContent {
            val theme by core.theme.collectAsStateWithLifecycle()
            val registry = remember { screens() }
            AurestiaTheme(theme) {
                val light = Tokens.colors.background.luminance() > .45f
                val view = LocalView.current
                SideEffect {
                    val controller = WindowCompat.getInsetsController(window, view)
                    controller.isAppearanceLightStatusBars = light
                    controller.isAppearanceLightNavigationBars = light
                }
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

internal fun screens() = ScreenRegistry().also { registry ->
    registry.register(RouteKind.Home) { core, _, open, _ -> Lobby(core, open) }
    registerLibrary(registry)
    registerSound(registry)
    registerSettings(registry)
    registerDiscover(registry)
    registerConnect(registry)
    registerPlayer(registry) { LyricsScreen(it) }
}
