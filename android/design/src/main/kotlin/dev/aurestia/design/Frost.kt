package dev.aurestia.design

import android.os.Build
import androidx.compose.foundation.background
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import dev.chrisbanes.haze.HazeInput
import dev.chrisbanes.haze.hazeSource
import dev.chrisbanes.haze.rememberHazeState
import dev.chrisbanes.haze.blur.hazeBlur

/** Draw the source first, then a bar or sheet using the second modifier. */
@Composable
fun FrostedSurface(enabled: Boolean, content: @Composable (source: Modifier, sheet: Modifier) -> Unit) {
    val c = Tokens.colors
    if (Build.VERSION.SDK_INT >= 31 && enabled) {
        val state = rememberHazeState()
        content(Modifier.hazeSource(state), Modifier.hazeBlur(HazeInput.Sources(state)).background(c.sheet))
    } else content(Modifier, Modifier.background(c.surface))
}
