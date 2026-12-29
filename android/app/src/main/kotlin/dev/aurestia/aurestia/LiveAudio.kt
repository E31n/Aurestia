package dev.aurestia.aurestia

import androidx.compose.runtime.*
import dev.aurestia.live.Analyser
import dev.aurestia.live.LocalSpectrum
import dev.aurestia.live.SpectrumSource
import dev.aurestia.playback.SampleListener

@Composable
internal fun LiveAudio(application: AurestiaApplication?, content: @Composable () -> Unit) {
    val source = remember(application) { application?.let(::PlaybackSpectrum) }
    CompositionLocalProvider(LocalSpectrum provides source, content = content)
}

/** Subscribe only while a resumed player, Lobby spectrum or audio meter is drawing. */
private class PlaybackSpectrum(private val app: AurestiaApplication) : SpectrumSource {
    private var readers = 0
    private lateinit var analyser: Analyser
    private lateinit var listener: SampleListener

    override fun start() {
        if (readers++ != 0) return
        // An in-flight callback from the previous subscription must stay on its old buffer.
        val buffer = Analyser()
        analyser = buffer
        listener = object : SampleListener {
            override fun samples(mono: FloatArray, count: Int, sampleRate: Int) = buffer.accept(mono, count, sampleRate)
            override fun flush() = buffer.flush()
        }
        app.backend.samples = listener
    }

    override fun read(frameNanos: Long) = analyser.read(frameNanos, app.core.playback.value.dsp.speed)

    override fun stop() {
        if (--readers == 0 && app.backend.samples === listener) app.backend.samples = null
    }
}
