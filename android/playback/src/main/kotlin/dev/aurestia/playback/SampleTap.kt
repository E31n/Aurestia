package dev.aurestia.playback

import android.content.Context
import androidx.media3.common.C
import androidx.media3.common.audio.AudioProcessor
import androidx.media3.common.audio.BaseAudioProcessor
import androidx.media3.common.util.UnstableApi
import androidx.media3.exoplayer.DefaultRenderersFactory
import androidx.media3.exoplayer.audio.AudioSink
import androidx.media3.exoplayer.audio.DefaultAudioSink
import java.nio.ByteBuffer
import java.nio.ByteOrder

fun interface SampleListener {
    /** Called on the audio thread. The buffer is reused after this call. */
    fun samples(mono: FloatArray, count: Int, sampleRate: Int)
}

@UnstableApi
internal class SampleTap : BaseAudioProcessor() {
    @Volatile var listener: SampleListener? = null
    private val mono = FloatArray(1024)

    override fun onConfigure(inputAudioFormat: AudioProcessor.AudioFormat): AudioProcessor.AudioFormat =
        if (inputAudioFormat.encoding == C.ENCODING_PCM_16BIT) inputAudioFormat else AudioProcessor.AudioFormat.NOT_SET

    override fun queueInput(inputBuffer: ByteBuffer) {
        listener?.let { sink ->
            val pcm = inputBuffer.asReadOnlyBuffer().order(ByteOrder.nativeOrder())
            val channels = inputAudioFormat.channelCount
            while (pcm.remaining() >= channels * 2) {
                val frames = minOf(mono.size, pcm.remaining() / (channels * 2))
                for (frame in 0 until frames) {
                    var sum = 0
                    repeat(channels) { sum += pcm.short.toInt() }
                    mono[frame] = sum / (32768f * channels)
                }
                sink.samples(mono, frames, inputAudioFormat.sampleRate)
            }
        }
        replaceOutputBuffer(inputBuffer.remaining()).put(inputBuffer).flip()
    }
}

@UnstableApi
internal class Renderers(context: Context, private val tap: SampleTap) : DefaultRenderersFactory(context) {
    override fun buildAudioSink(context: Context, enableFloatOutput: Boolean, enableAudioOutputPlaybackParams: Boolean): AudioSink =
        DefaultAudioSink.Builder(context).setAudioProcessors(arrayOf(tap)).build()
}
