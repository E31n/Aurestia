package dev.aurestia.playback

import android.content.Context
import android.content.Intent as ServiceIntent
import android.media.AudioDeviceInfo
import android.media.AudioManager
import android.net.Uri
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import androidx.media3.common.AudioAttributes
import androidx.media3.common.C
import androidx.media3.common.MediaItem
import androidx.media3.common.MediaMetadata
import androidx.media3.common.PlaybackException
import androidx.media3.common.PlaybackParameters
import androidx.media3.common.Player
import androidx.media3.datasource.DefaultDataSource
import androidx.media3.datasource.DefaultHttpDataSource
import androidx.media3.exoplayer.DefaultLoadControl
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.exoplayer.source.DefaultMediaSourceFactory
import androidx.media3.exoplayer.source.MediaSource
import dev.aurestia.bridge.*
import java.io.File
import kotlin.math.pow

/** Count actual timeline progress. A discontinuity only contributes the part before the jump. */
internal class Heard(start: Int) {
    private var last = start
    var total = 0
        private set
    fun sample(at: Int, playing: Boolean) {
        if (playing) total += (at - last).coerceAtLeast(0)
        last = at
    }
}

private class Deck(val item: PlayItem, start: Int) {
    val heard = Heard(start)
    val token get() = item.token
    var seq = 0
    var loaded = false
    var running = false
    var lastBuffer = -1000L
}

@androidx.annotation.OptIn(androidx.media3.common.util.UnstableApi::class)
class ExoAudioBackend(
    context: Context,
    private val firstPlay: () -> Unit = {},
    private val startSession: () -> Unit = {
        context.applicationContext.startService(ServiceIntent(context.applicationContext, AurestiaPlaybackService::class.java))
    },
) : AudioBackend {
    private val app = context.applicationContext
    private val main = Handler(Looper.getMainLooper())
    private val manager = app.getSystemService(AudioManager::class.java)!!
    private val tap = SampleTap()
    var samples: SampleListener?
        get() = tap.listener
        set(value) { tap.listener = value }

    private val attributes = AudioAttributes.Builder().setUsage(C.USAGE_MEDIA)
        .setContentType(C.AUDIO_CONTENT_TYPE_MUSIC).build()
    internal val player = ExoPlayer.Builder(app, Renderers(app, tap))
        .setLooper(main.looper)
        .setAudioAttributes(attributes, true)
        .setHandleAudioBecomingNoisy(true)
        .setWakeMode(C.WAKE_MODE_NETWORK)
        .setLoadControl(DefaultLoadControl.Builder().setBufferDurationsMs(30000, 30000, 1000, 2000).build())
        .build()
    private var controller: Controls? = null
    internal fun controls(core: CoreClient): Player =
        controller ?: Controls(player, core).also { controller = it }

    private var deck: Deck? = null
    private var next: PlayItem? = null
    private var loop: Span? = null
    private var output: String? = null
    private var events: (AudioEvent) -> Unit = {}
    private val sounds = mutableSetOf<ExoPlayer>()
    private val layers = mutableMapOf<String, ExoPlayer>()
    private var released = false

    private fun post(block: () -> Unit) { main.post { if (!released) block() } }

    private fun failed(token: Long) = events(AudioEvent.Failed(token,
        CoreError(ErrorCode.MediaUnplayable, "media", false, null)))

    private fun source(item: PlayItem): MediaSource {
        val http = DefaultHttpDataSource.Factory()
        val uri = when (val stream = item.source) {
            is StreamSource.File -> Uri.fromFile(File(stream.path))
            is StreamSource.Http -> {
                http.setDefaultRequestProperties(stream.headers.associate { it.name to it.value.value })
                Uri.parse(stream.url.value)
            }
            is StreamSource.Blob -> error("browser stream")
        }
        val clip = MediaItem.ClippingConfiguration.Builder().setStartPositionMs(item.trim.startMs.toLong())
        item.trim.endMs?.let { clip.setEndPositionMs(it.toLong()) }
        val media = MediaItem.Builder().setMediaId(item.token.toString()).setUri(uri)
            .setClippingConfiguration(clip.build()).build()
        return DefaultMediaSourceFactory(DefaultDataSource.Factory(app, http)).createMediaSource(media)
    }

    private val listener = object : Player.Listener {
        override fun onPlaybackStateChanged(playbackState: Int) {
            val current = deck ?: return
            when (playbackState) {
                Player.STATE_READY -> {
                    loaded(current)
                    events(AudioEvent.Waiting(current.token, false))
                }
                Player.STATE_BUFFERING -> events(AudioEvent.Waiting(current.token, true))
                Player.STATE_ENDED -> {
                    position(current)
                    deck = null
                    events(AudioEvent.Ended(current.token, current.heard.total))
                    main.removeCallbacks(tick)
                }
            }
        }

        override fun onIsPlayingChanged(isPlaying: Boolean) {
            val current = deck ?: return
            position(current)
            current.running = isPlaying
            if (isPlaying) {
                loaded(current)
                events(AudioEvent.Started(current.token))
            }
            schedule()
        }

        override fun onPlayWhenReadyChanged(playWhenReady: Boolean, reason: Int) {
            val current = deck ?: return
            if (!playWhenReady) {
                position(current)
                if (reason == Player.PLAY_WHEN_READY_CHANGE_REASON_AUDIO_BECOMING_NOISY) {
                    events(AudioEvent.OutputLost(output.orEmpty()))
                }
                events(AudioEvent.Paused(current.token))
            }
        }

        override fun onPlaybackSuppressionReasonChanged(playbackSuppressionReason: Int) {
            val current = deck ?: return
            events(AudioEvent.Waiting(current.token, playbackSuppressionReason != Player.PLAYBACK_SUPPRESSION_REASON_NONE))
        }

        override fun onPositionDiscontinuity(oldPosition: Player.PositionInfo, newPosition: Player.PositionInfo, reason: Int) {
            val current = deck ?: return
            if (oldPosition.mediaItem?.mediaId != current.token.toString()) return
            current.heard.sample(oldPosition.positionMs.toInt(), current.running)
            if (reason == Player.DISCONTINUITY_REASON_AUTO_TRANSITION) {
                val successor = next ?: return
                if (newPosition.mediaItem?.mediaId != successor.token.toString()) return
                val advanced = Deck(successor, 0)
                deck = advanced
                next = null
                loop = null
                events(AudioEvent.Advanced(current.token, successor.token, current.heard.total))
                advanced.running = player.isPlaying
                if (player.playbackState == Player.STATE_READY) loaded(advanced)
                if (advanced.running) events(AudioEvent.Started(advanced.token))
                // Drop played sources only after Media3 has finished notifying listeners.
                post {
                    if (deck === advanced && player.currentMediaItemIndex > 0) {
                        player.removeMediaItems(0, player.currentMediaItemIndex)
                    }
                }
            } else {
                current.heard.sample(newPosition.positionMs.toInt(), false)
            }
        }

        override fun onPlayerError(error: PlaybackException) {
            val current = deck ?: return
            deck = null
            main.removeCallbacks(tick)
            failed(current.token)
        }
    }

    private fun loaded(current: Deck) {
        if (current.loaded) return
        current.loaded = true
        val duration = player.duration.takeIf { it > 0 }?.toInt() ?: current.item.durationMs
        events(AudioEvent.Loaded(current.token, current.item.format, duration))
    }

    private val tick = Runnable { pulse() }
    private fun schedule() {
        main.removeCallbacks(tick)
        if (deck == null || !player.isPlaying) return
        val delay = loop?.let { ((it.endMs - player.currentPosition) / player.playbackParameters.speed).toLong() }
        main.postDelayed(tick, delay?.coerceIn(1, 250) ?: 250L)
    }

    private fun position(current: Deck) {
        val ms = player.currentPosition.toInt().coerceAtLeast(0)
        current.heard.sample(ms, current.running)
        events(AudioEvent.Position(current.token, current.seq, ms, 0, current.heard.total))
    }

    private fun pulse() {
        val current = deck ?: return
        loop?.let { if (player.currentPosition >= it.endMs) player.seekTo(it.startMs.toLong()) }
        position(current)
        val now = SystemClock.elapsedRealtime()
        if (now - current.lastBuffer >= 1000) {
            current.lastBuffer = now
            events(AudioEvent.Buffered(current.token, listOf(Span(0, player.bufferedPosition.toInt().coerceAtLeast(0)))))
        }
        schedule()
    }

    private fun begin() {
        firstPlay()
        startSession()
    }

    override fun start(events: (AudioEvent) -> Unit) = post {
        this.events = events
        player.addListener(listener)
        manager.registerAudioDeviceCallback(devices, main)
    }

    override fun load(item: PlayItem, startMs: Int, autoplay: Boolean) = post {
        deck = null
        next = null
        loop = null
        player.stop()
        main.removeCallbacks(tick)
        try {
            player.setMediaSource(source(item), startMs.toLong())
            player.playWhenReady = autoplay
            deck = Deck(item, startMs)
            if (autoplay) begin()
            player.prepare()
        } catch (_: RuntimeException) {
            deck = null
            failed(item.token)
        }
    }

    override fun preloadNext(item: PlayItem?) = post {
        if (deck == null) return@post
        val index = player.currentMediaItemIndex + 1
        if (index < player.mediaItemCount) player.removeMediaItems(index, player.mediaItemCount)
        next = item
        if (item != null) {
            try { player.addMediaSource(source(item)) }
            catch (_: RuntimeException) {
                next = null
                failed(item.token)
            }
        }
    }

    override fun play() = post {
        if (deck != null) {
            try { begin(); player.play() }
            catch (_: IllegalStateException) { deck?.let { failed(it.token) } }
        }
    }
    override fun pause() = post { player.pause() }
    override fun stop() = post {
        deck = null
        next = null
        main.removeCallbacks(tick)
        player.stop()
        player.clearMediaItems()
    }

    override fun seek(token: Long, ms: Int, seq: Int) = post {
        val current = deck ?: return@post
        if (token != current.token || seq <= current.seq) return@post
        current.seq = seq
        player.seekTo(ms.toLong())
        position(current)
        schedule()
    }
    override fun setLoop(range: Span?) = post {
        loop = range?.takeIf { it.endMs > it.startMs }
        schedule()
    }
    override fun setDsp(settings: DspSettings) = post {
        player.volume = if (settings.muted) 0f else settings.volume.pow(3)
        player.playbackParameters = PlaybackParameters(settings.speed, 2f.pow(settings.pitchSemitones / 12f))
        player.skipSilenceEnabled = settings.skipSilence
    }

    private fun extra(volume: Float): ExoPlayer = ExoPlayer.Builder(app).setAudioAttributes(attributes, false).build()
        .apply { this.volume = volume.coerceIn(0f, 1f) }

    override fun sound(path: String, volume: Float) = post {
        if (!File(path).isFile || sounds.size >= 4) return@post
        val effect = extra(volume)
        sounds.add(effect)
        fun finish() { if (sounds.remove(effect)) effect.release() }
        effect.addListener(object : Player.Listener {
            override fun onPlaybackStateChanged(state: Int) { if (state == Player.STATE_ENDED) finish() }
            override fun onPlayerError(error: PlaybackException) = finish()
        })
        effect.setMediaItem(MediaItem.fromUri(Uri.fromFile(File(path))))
        effect.prepare()
        effect.play()
        main.postDelayed({ finish() }, 11000)
    }

    override fun setAmbient(layers: List<AmbientLayer>) = post {
        val wanted = layers.associate { it.sound to it.volume }
        for (key in this.layers.keys - wanted.keys) this.layers.remove(key)?.release()
        for ((key, volume) in wanted) {
            if (!key.matches(Regex("[a-z-]+"))) continue
            val file = File(app.noBackupFilesDir, "ambient/$key.ogg")
            if (!file.isFile) continue
            this.layers.getOrPut(key) {
                extra(volume).apply {
                    repeatMode = Player.REPEAT_MODE_ONE
                    setMediaItem(MediaItem.fromUri(Uri.fromFile(file)))
                    prepare()
                    play()
                }
            }.volume = volume
        }
    }

    private fun outputsNow() = manager.getDevices(AudioManager.GET_DEVICES_OUTPUTS)
    private fun key(info: AudioDeviceInfo) = "${info.type}-${info.productName}"
    override fun outputs() = outputsNow().map { device ->
        val kind = when (device.type) {
            AudioDeviceInfo.TYPE_BUILTIN_SPEAKER -> OutputKind.Speakers
            AudioDeviceInfo.TYPE_BLUETOOTH_A2DP, AudioDeviceInfo.TYPE_BLE_HEADSET -> OutputKind.Bluetooth
            AudioDeviceInfo.TYPE_WIRED_HEADSET, AudioDeviceInfo.TYPE_WIRED_HEADPHONES -> OutputKind.Headphones
            AudioDeviceInfo.TYPE_USB_DEVICE, AudioDeviceInfo.TYPE_USB_HEADSET -> OutputKind.Usb
            AudioDeviceInfo.TYPE_HDMI -> OutputKind.Hdmi
            else -> OutputKind.Unknown
        }
        OutputDevice(key(device), device.productName.toString(), kind, false, device.sampleRates.firstOrNull())
    }.distinctBy { it.key }
    override fun setOutput(device: String?) = post {
        output = device
        player.setPreferredAudioDevice(outputsNow().find { key(it) == device })
    }
    private val devices = object : android.media.AudioDeviceCallback() {
        override fun onAudioDevicesAdded(addedDevices: Array<out AudioDeviceInfo>) {
            events(AudioEvent.OutputsChanged(outputs()))
        }
        override fun onAudioDevicesRemoved(removedDevices: Array<out AudioDeviceInfo>) {
            val lost = output
            if (lost != null && removedDevices.any { key(it) == lost }) {
                player.pause()
                events(AudioEvent.OutputLost(lost))
            }
            events(AudioEvent.OutputsChanged(outputs()))
        }
    }

    internal fun metadata(track: Track) {
        val media = player.currentMediaItem ?: return
        if (deck?.item?.track != track.id) return
        val meta = MediaMetadata.Builder().setTitle(track.title)
            .setArtist(track.artists.joinToString { it.name }).setAlbumTitle(track.album?.title).build()
        if (media.mediaMetadata != meta) {
            player.replaceMediaItem(player.currentMediaItemIndex, media.buildUpon().setMediaMetadata(meta).build())
        }
    }

    override fun close() = post {
        released = true
        main.removeCallbacksAndMessages(null)
        manager.unregisterAudioDeviceCallback(devices)
        sounds.forEach { it.release() }
        layers.values.forEach { it.release() }
        controller?.release() ?: player.release()
        tap.listener = null
        events = {}
    }
}
