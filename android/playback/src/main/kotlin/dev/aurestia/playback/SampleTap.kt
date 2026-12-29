package dev.aurestia.playback

import android.content.Context
import androidx.media3.common.C
import androidx.media3.common.audio.AudioProcessor
import androidx.media3.common.audio.BaseAudioProcessor
import androidx.media3.common.util.UnstableApi
import androidx.media3.exoplayer.DefaultRenderersFactory
import androidx.media3.exoplayer.audio.AudioSink
import androidx.media3.exoplayer.audio.DefaultAudioSink
import dev.aurestia.bridge.DspSettings
import dev.aurestia.bridge.GainMode
import dev.aurestia.bridge.EqCurve
import dev.aurestia.bridge.ReplayGain
import java.nio.ByteBuffer
import java.nio.ByteOrder
import kotlin.math.pow
import kotlin.math.roundToInt

fun interface SampleListener {
    /** Called on the audio thread. The buffer is reused after this call. */
    fun samples(mono: FloatArray, count: Int, sampleRate: Int)
    /** Discard queued samples at a stream discontinuity. Also called on the audio thread. */
    fun flush() {}
}

@UnstableApi
internal class SampleTap : BaseAudioProcessor() {
    @Volatile var listener: SampleListener? = null
    private val mono = FloatArray(1024)
    private data class Mix(val gain: Float, val balance: Float, val mono: Boolean, val eq: EqCurve? = null)
    private var curve: EqCurve? = null
    private var eq: Equalizer? = null
    override fun onFlush() {
        curve = null
        eq = null
        val sink = listener ?: return
        try {
            sink.flush()
        } catch (_: RuntimeException) {
            if (listener === sink) listener = null
        }
    }
    @Volatile private var mix = Mix(1f, 0f, false)

    // Publish one immutable snapshot per change. Compute ReplayGain and its -1 dB
    // peak ceiling off the audio thread, following au-dsp's gain stage.
    fun update(settings: DspSettings, tags: ReplayGain?, sameAlbum: Boolean) {
        val album = settings.gainMode == GainMode.Album || settings.gainMode == GainMode.Auto && sameAlbum
        val db = if (album) tags?.albumDb else tags?.trackDb
        val peak = if (album) tags?.albumPeak else tags?.trackPeak
        val total = (db?.takeIf { it.isFinite() } ?: settings.untaggedDb) + settings.preampDb
        val linear = 10f.pow(total.coerceIn(-120f, 120f) / 20f)
        val gain = when {
            settings.gainMode == GainMode.Off || !linear.isFinite() -> 1f
            peak != null && peak.isFinite() && peak > 0f -> minOf(linear, 0.8912509f / peak)
            else -> linear
        }
        mix = Mix(gain, settings.balance.takeIf { it.isFinite() }?.coerceIn(-1f, 1f) ?: 0f, settings.mono, settings.eq)
    }

    override fun onConfigure(inputAudioFormat: AudioProcessor.AudioFormat): AudioProcessor.AudioFormat =
        if (inputAudioFormat.encoding == C.ENCODING_PCM_16BIT) inputAudioFormat else AudioProcessor.AudioFormat.NOT_SET

    override fun queueInput(inputBuffer: ByteBuffer) {
        // Media3 polls the pipeline with EMPTY_BUFFER before the first sample.
        // replaceOutputBuffer(0) can return that very same shared buffer.
        if (!inputBuffer.hasRemaining()) return
        val state = mix
        val channels = inputAudioFormat.channelCount
        if (channels <= 0) return
        if (curve != state.eq) {
            curve = state.eq
            eq = state.eq?.let { Equalizer(it, inputAudioFormat.sampleRate, channels) }
        }
        val filter = eq
        val pcm = replaceOutputBuffer(inputBuffer.remaining()).order(ByteOrder.nativeOrder())
        if (channels == 2 && (filter != null || state.mono || state.balance != 0f || state.gain != 1f)) {
            val leftGain = state.gain * (1f - maxOf(state.balance, 0f))
            val rightGain = state.gain * (1f + minOf(state.balance, 0f))
            inputBuffer.order(ByteOrder.nativeOrder())
            while (inputBuffer.remaining() >= 4) {
                val rawLeft = inputBuffer.short.toFloat()
                val rawRight = inputBuffer.short.toFloat()
                val left = filter?.apply(rawLeft, 0) ?: rawLeft
                val right = filter?.apply(rawRight, 1) ?: rawRight
                val center = (left + right) * 0.5f
                pcm.putShort(sample(if (state.mono) center else left, leftGain))
                pcm.putShort(sample(if (state.mono) center else right, rightGain))
            }
        } else if (filter != null || state.gain != 1f) {
            inputBuffer.order(ByteOrder.nativeOrder())
            var channel = 0
            while (inputBuffer.remaining() >= 2) {
                val value = inputBuffer.short.toFloat()
                pcm.putShort(sample(filter?.apply(value, channel) ?: value, state.gain))
                channel = (channel + 1) % channels
            }
        }
        pcm.put(inputBuffer).flip()
        val sink = listener ?: return
        var offset = 0
        while (pcm.limit() - offset >= channels * 2) {
            val frames = minOf(mono.size, (pcm.limit() - offset) / (channels * 2))
            for (frame in 0 until frames) {
                var sum = 0
                repeat(channels) {
                    sum += pcm.getShort(offset).toInt()
                    offset += 2
                }
                mono[frame] = sum / (32768f * channels)
            }
            try {
                sink.samples(mono, frames, inputAudioFormat.sampleRate)
            } catch (_: RuntimeException) {
                // The optional visualizer must never take down the audio renderer.
                if (listener === sink) listener = null
                return
            }
        }
    }

    private fun sample(value: Float, gain: Float) =
        (value * gain).roundToInt().coerceIn(-32768, 32767).toShort()
}

@UnstableApi
internal class Renderers(context: Context, private val tap: SampleTap) : DefaultRenderersFactory(context) {
    override fun buildAudioSink(context: Context, enableFloatOutput: Boolean, enableAudioOutputPlaybackParams: Boolean): AudioSink =
        DefaultAudioSink.Builder(context)
            .setEnableFloatOutput(enableFloatOutput)
            .setEnableAudioOutputPlaybackParameters(enableAudioOutputPlaybackParams)
            .setAudioProcessors(arrayOf(tap))
            .build()
}
