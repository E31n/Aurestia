package dev.aurestia.feature.sound

import dev.aurestia.bridge.RouteKind
import dev.aurestia.design.ScreenRegistry
import dev.aurestia.design.route

fun registerSound(registry: ScreenRegistry) {
    registry.register(RouteKind.Sound) { core, _, open, back ->
        SoundScreen(core, back) { open(RouteKind.Ambient.route()) }
    }
    registry.register(RouteKind.Ambient) { core, _, _, back -> AmbientScreen(core, back) }
}
