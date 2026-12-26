package dev.aurestia.design

import androidx.compose.runtime.Composable
import androidx.compose.ui.res.stringResource
import dev.aurestia.bridge.*

typealias Screen = @Composable (core: CoreClient, route: Route, open: (Route) -> Unit, back: () -> Unit) -> Unit

fun RouteKind.route(id: Long? = null, text: String? = null) = Route(this, id, text)

class ScreenRegistry {
    private val screens = mutableMapOf<RouteKind, Screen>()

    fun register(kind: RouteKind, screen: Screen) {
        check(kind !in screens) { "Duplicate route $kind" }
        screens[kind] = screen
    }

    operator fun get(kind: RouteKind): Screen? = screens[kind]

    @Composable
    fun Show(core: CoreClient, route: Route, open: (Route) -> Unit, back: () -> Unit) {
        val screen = screens[route.kind]
        if (screen != null) screen(core, route, open, back)
        else EmptyState(stringResource(R.string.kit_not_here_title), stringResource(R.string.kit_not_here_help))
    }
}
