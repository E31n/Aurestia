package dev.aurestia.aurestia

import androidx.compose.runtime.*
import androidx.lifecycle.compose.LifecycleResumeEffect
import dev.aurestia.live.Analyser
import dev.aurestia.live.LocalSpectrum
import dev.aurestia.playback.SampleListener

@Composable
internal fun LiveAudio(application: AurestiaApplication?, content: @Composable () -> Unit) {
    val analyser = remember { Analyser() }
    val listener = remember { SampleListener(analyser::accept) }
    LifecycleResumeEffect(application) {
        val backend = application?.backend
        backend?.samples = listener
        onPauseOrDispose {
            if (backend?.samples === listener) backend?.samples = null
        }
    }
    val read: () -> FloatArray = remember { analyser::read }
    CompositionLocalProvider(LocalSpectrum provides read, content = content)
}
