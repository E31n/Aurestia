package dev.aurestia.bridge

import kotlinx.serialization.encodeToString
import uniffi.au_ffi.Ears
import uniffi.au_ffi.Speaker

interface AudioBackend : AutoCloseable {
    fun start(events: (AudioEvent) -> Unit)
    fun load(item: PlayItem, startMs: Int, autoplay: Boolean)
    fun preloadNext(item: PlayItem?)
    fun play()
    fun pause()
    fun stop()
    fun seek(token: Long, ms: Int, seq: Int)
    fun setDsp(settings: DspSettings)
    fun setLoop(range: Span?)
    fun setAmbient(layers: List<AmbientLayer>)
    fun sound(path: String, volume: Float)
    fun setOutput(device: String?)
    fun outputs(): List<OutputDevice>
}

internal class SpeakerAdapter(private val audio: AudioBackend) : Speaker, AutoCloseable {
    private var ears: Ears? = null

    override fun start(sink: Ears) {
        ears = sink
        audio.start { event -> send(event) }
    }

    @Synchronized private fun send(event: AudioEvent) {
        ears?.emit(contractJson.encodeToString(event))
    }

    override fun load(json: String, startMs: Long, autoplay: Boolean) =
        audio.load(contractJson.decodeFromString(json), startMs.toInt(), autoplay)
    override fun preload(json: String) = audio.preloadNext(contractJson.decodeFromString(json))
    override fun play() = audio.play()
    override fun pause() = audio.pause()
    override fun stop() = audio.stop()
    override fun seek(token: Long, ms: Long, seq: Long) = audio.seek(token, ms.toInt(), seq.toInt())
    override fun dsp(json: String) = audio.setDsp(contractJson.decodeFromString(json))
    override fun loopRange(json: String) = audio.setLoop(contractJson.decodeFromString(json))
    override fun ambient(json: String) = audio.setAmbient(contractJson.decodeFromString(json))
    override fun sound(path: String, volume: Float) = audio.sound(path, volume)
    override fun output(device: String?) = audio.setOutput(device)
    override fun outputs() = contractJson.encodeToString(audio.outputs())

    @Synchronized override fun close() {
        ears?.close()
        ears = null
        audio.close()
    }
}
