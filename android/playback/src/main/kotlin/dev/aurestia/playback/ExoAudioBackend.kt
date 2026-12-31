package dev.aurestia.playback

import android.content.Context
import android.content.Intent as ServiceIntent
import android.media.AudioDeviceInfo
import android.media.AudioManager
import android.net.Uri
import android.os.Build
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
import androidx.media3.common.Timeline
import androidx.media3.exoplayer.DefaultLoadControl
import androidx.media3.exoplayer.ExoPlaybackException
import androidx.media3.exoplayer.ExoPlayer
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
    var waiting = false
    var lastBuffer = -1000L
}

@androidx.annotation.OptIn(androidx.media3.common.util.UnstableApi::class)
class ExoAudioBackend(
    context: Context,
    firstPlay: () -> Unit = {},
    startSession: () -> Unit = {
        val app = context.applicationContext
        checkNotNull(app.startService(ServiceIntent(app, AurestiaPlaybackService::class.java)))
    },
) : AudioBackend {
    private val app = context.applicationContext
    internal val session = PlaybackSession(firstPlay, startSession)
    private val main = Handler(Looper.getMainLooper())
    private val manager = app.getSystemService(AudioManager::class.java)!!
    private val tap = SampleTap()
    var samples: SampleListener?
        get() = tap.listener
        set(value) { tap.listener = value }

    private val attributes = AudioAttributes.Builder().setUsage(C.USAGE_MEDIA)
        .setContentType(C.AUDIO_CONTENT_TYPE_MUSIC).build()
    internal val player = ExoPlayer.Builder(app, Renderers(app, tap).setEnableDecoderFallback(true))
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
    private var next: Deck? = null
    private var sessionTrack: Long? = null
    private var sessionMetadata = MediaMetadata.EMPTY
    private var rejectedPreload: java.io.IOException? = null
    private var dsp = DspSettings()
    private var sameAlbum = false
    private var loop: Span? = null
    private var output: String? = null
    private var preferred: AudioDeviceInfo? = null
    private var routes = emptyList<AudioDeviceInfo>()
    private var events: (AudioEvent) -> Unit = {}
    private val sounds = mutableSetOf<ExoPlayer>()
    private val layers = mutableMapOf<String, ExoPlayer>()
    private var released = false

    private fun post(block: () -> Unit) { main.post { if (!released) block() } }

    private fun clearDeck() {
        deck = null
        next = null
        rejectedPreload = null
        loop = null
        main.removeCallbacks(tick)
    }

    private fun fail(current: Deck, error: CoreError) {
        if (deck !== current) return
        clearDeck()
        events(AudioEvent.Failed(current.token, error))
        post {
            if (deck == null) {
                player.pause()
                player.stop()
                player.clearMediaItems()
            }
        }
    }

    private fun begin(current: Deck): Boolean = try {
        session.begin()
        true
    } catch (_: RuntimeException) {
        fail(current, sharedError(ErrorCode.DeviceUnavailable, "playback service unavailable"))
        false
    }

    private fun waiting(current: Deck) {
        val on = player.playWhenReady && (player.playbackState == Player.STATE_BUFFERING ||
            player.playbackSuppressionReason != Player.PLAYBACK_SUPPRESSION_REASON_NONE)
        if (current.waiting == on) return
        current.waiting = on
        events(AudioEvent.Waiting(current.token, on))
    }

    private val listener = object : Player.Listener {
        override fun onPlaybackStateChanged(playbackState: Int) {
            val current = deck ?: return
            when (playbackState) {
                Player.STATE_READY -> {
                    loaded(current)
                    waiting(current)
                }
                Player.STATE_BUFFERING -> waiting(current)
                Player.STATE_ENDED -> {
                    position(current)
                    clearDeck()
                    events(AudioEvent.Ended(current.token, current.heard.total))
                }
            }
        }

        override fun onIsPlayingChanged(isPlaying: Boolean) {
            val current = deck ?: return
            if (current.running == isPlaying) return
            position(current)
            current.running = isPlaying
            if (isPlaying) {
                loaded(current)
                events(AudioEvent.Started(current.token))
            }
            schedule()
        }

        override fun onPlayWhenReadyChanged(playWhenReady: Boolean, reason: Int) {
            if (playWhenReady) routes = mediaRoutes()
            val current = deck ?: return
            waiting(current)
            if (!playWhenReady) {
                position(current)
                if (reason == Player.PLAY_WHEN_READY_CHANGE_REASON_AUDIO_BECOMING_NOISY) {
                    events(AudioEvent.OutputLost(output.orEmpty()))
                }
                events(AudioEvent.Paused(current.token))
            }
        }

        override fun onPlaybackSuppressionReasonChanged(playbackSuppressionReason: Int) {
            deck?.let(::waiting)
        }

        override fun onPositionDiscontinuity(oldPosition: Player.PositionInfo, newPosition: Player.PositionInfo, reason: Int) {
            val current = deck ?: return
            if (oldPosition.mediaItem?.mediaId != current.token.toString()) return
            current.heard.sample(oldPosition.positionMs.toInt(), current.running)
            if (reason == Player.DISCONTINUITY_REASON_AUTO_TRANSITION) {
                val advanced = next ?: return
                if (newPosition.mediaItem?.mediaId != advanced.token.toString()) return
                val successor = advanced.item
                deck = advanced
                sameAlbum = successor.album != null && successor.album == current.item.album
                tap.update(dsp, successor.gain, sameAlbum)
                next = null
                loop = null
                events(AudioEvent.Advanced(current.token, successor.token, current.heard.total))
                advanced.running = player.isPlaying
                if (player.playbackState == Player.STATE_READY) loaded(advanced)
                // The playback state may not change across the boundary, so no state callback is guaranteed.
                waiting(advanced)
                if (advanced.running) events(AudioEvent.Started(advanced.token))
                schedule()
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
            val rejected = rejectedPreload
            if (rejected != null && generateSequence<Throwable>(error) { it.cause }.take(12).any { it === rejected }) {
                rejectedPreload = null
                post { if (deck === current) player.prepare() }
                return
            }
            val problem = playbackError(error)
            val upcoming = next
            val period = (error as? ExoPlaybackException)?.mediaPeriodId
            val timeline = player.currentTimeline
            val index = period?.let { timeline.getIndexOfPeriod(it.periodUid) } ?: C.INDEX_UNSET
            val window = if (index >= 0) timeline.getPeriod(index, Timeline.Period()).windowIndex else C.INDEX_UNSET
            if (upcoming != null && window > player.currentMediaItemIndex &&
                player.getMediaItemAt(window).mediaId == upcoming.token.toString()) {
                // Media3 goes idle after a fatal load. Remove only the bad successor, then
                // resume the current period from its retained position after this callback.
                post {
                    if (deck !== current) return@post
                    if (next === upcoming) {
                        next = null
                        val index = player.currentMediaItemIndex + 1
                        if (index < player.mediaItemCount && player.getMediaItemAt(index).mediaId == upcoming.token.toString()) {
                            player.removeMediaItem(index)
                        }
                        events(AudioEvent.Failed(upcoming.token, problem))
                    }
                    player.prepare()
                }
            } else {
                fail(current, problem)
            }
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

    override fun start(events: (AudioEvent) -> Unit) = post {
        this.events = events
        player.addListener(listener)
        manager.registerAudioDeviceCallback(devices, main)
    }

    override fun load(item: PlayItem, startMs: Int, autoplay: Boolean) = post {
        val previousAlbum = deck?.item?.album
        clearDeck()
        player.stop()
        player.pause()
        val current = Deck(item, startMs)
        deck = current
        sameAlbum = item.album != null && item.album == previousAlbum
        tap.update(dsp, item.gain, sameAlbum)
        try {
            val source = sourceFor(item)
            if (autoplay && !begin(current)) return@post
            player.setMediaSource(source, startMs.toLong())
            player.playWhenReady = autoplay
            player.prepare()
        } catch (error: Exception) {
            fail(current, playbackError(error))
        }
    }

    override fun preloadNext(item: PlayItem?) = post {
        if (deck == null || next?.item == item || item?.token == deck?.token) return@post
        next = null
        val index = player.currentMediaItemIndex + 1
        if (index < player.mediaItemCount) player.removeMediaItems(index, player.mediaItemCount)
        if (item != null) {
            // Clearing and re-adding even the same PlayItem creates a distinct load attempt.
            val upcoming = Deck(item, 0)
            next = upcoming
            try {
                val source = sourceFor(item)
                source.addEventListener(main, PreloadListener { failure ->
                    if (released || next !== upcoming || deck == null) return@PreloadListener
                    val position = player.currentMediaItemIndex + 1
                    if (position >= player.mediaItemCount || player.getMediaItemAt(position).mediaId != item.token.toString()) {
                        return@PreloadListener
                    }
                    rejectedPreload = failure
                    next = null
                    player.removeMediaItem(position)
                    events(AudioEvent.Failed(item.token, playbackError(failure)))
                })
                player.addMediaSource(source)
            } catch (error: Exception) {
                next = null
                events(AudioEvent.Failed(item.token, playbackError(error)))
            }
        }
    }

    override fun play() = post {
        val current = deck ?: return@post
        if (begin(current)) {
            try { player.play() }
            catch (error: RuntimeException) { fail(current, playbackError(error)) }
        }
    }
    override fun pause() = post { player.pause() }
    override fun stop() = post {
        clearDeck()
        player.pause()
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
        dsp = settings
        tap.update(settings, deck?.item?.gain, sameAlbum)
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
    // On older releases Media3's noisy broadcast is the signal for system-routed playback.
    private fun mediaRoutes(): List<AudioDeviceInfo> {
        if (Build.VERSION.SDK_INT < 33) return emptyList()
        return try {
            manager.getAudioDevicesForAttributes(attributes.platformAudioAttributes)
        } catch (_: RuntimeException) {
            emptyList()
        }
    }

    override fun outputs() = outputs(mediaRoutes())
    private fun outputs(defaults: List<AudioDeviceInfo>) = outputsNow().map { device ->
        val kind = when (device.type) {
            AudioDeviceInfo.TYPE_BUILTIN_SPEAKER, AudioDeviceInfo.TYPE_BUILTIN_SPEAKER_SAFE -> OutputKind.Speakers
            AudioDeviceInfo.TYPE_BLUETOOTH_A2DP, AudioDeviceInfo.TYPE_BLUETOOTH_SCO,
            AudioDeviceInfo.TYPE_BLE_HEADSET, AudioDeviceInfo.TYPE_BLE_SPEAKER,
            AudioDeviceInfo.TYPE_BLE_BROADCAST, AudioDeviceInfo.TYPE_HEARING_AID -> OutputKind.Bluetooth
            AudioDeviceInfo.TYPE_WIRED_HEADSET, AudioDeviceInfo.TYPE_WIRED_HEADPHONES -> OutputKind.Headphones
            AudioDeviceInfo.TYPE_USB_DEVICE, AudioDeviceInfo.TYPE_USB_HEADSET -> OutputKind.Usb
            AudioDeviceInfo.TYPE_HDMI -> OutputKind.Hdmi
            else -> OutputKind.Unknown
        }
        // A device lists supported rates. Only a negotiated stream can tell us the active one.
        OutputDevice(key(device), device.productName.toString(), kind, defaults.any { it.samePort(device) }, null)
    }.distinctBy { it.key }

    private fun AudioDeviceInfo.samePort(other: AudioDeviceInfo) = id == other.id && type == other.type

    override fun setOutput(device: String?) = post {
        output = device
        refreshRoute()
    }

    private fun refreshRoute() {
        routes = mediaRoutes()
        val target = output?.let { selected -> outputsNow().find { key(it) == selected } }
        if (target != preferred) {
            preferred = target
            player.setPreferredAudioDevice(target)
        }
    }

    private val devices = object : android.media.AudioDeviceCallback() {
        override fun onAudioDevicesAdded(addedDevices: Array<out AudioDeviceInfo>) {
            refreshRoute()
            events(AudioEvent.OutputsChanged(outputs(routes)))
        }
        override fun onAudioDevicesRemoved(removedDevices: Array<out AudioDeviceInfo>) {
            // Look at the previous route. Android may already report the speaker by now.
            val lost = removedDevices.firstOrNull { removed ->
                preferred?.samePort(removed) ?: routes.any { it.samePort(removed) }
            }
            // Media3 may already have paused on ACTION_AUDIO_BECOMING_NOISY.
            if (lost != null && player.playWhenReady) {
                player.pause()
                events(AudioEvent.OutputLost(key(lost)))
            }
            refreshRoute()
            events(AudioEvent.OutputsChanged(outputs(routes)))
        }
    }

    // Core can publish the track before its source is resolved, including on a retry of the same song.
    private fun sourceFor(item: PlayItem) =
        playbackSource(app, item, if (sessionTrack == item.track) sessionMetadata else MediaMetadata.EMPTY)

    internal fun metadata(track: Track) {
        if (released) return
        val meta = MediaMetadata.Builder().setTitle(track.title)
            .setArtist(track.artists.joinToString { it.name }).setAlbumTitle(track.album?.title).build()
        sessionTrack = track.id
        sessionMetadata = meta
        val media = player.currentMediaItem ?: return
        if (deck?.item?.track != track.id) return
        if (media.mediaMetadata != meta) {
            player.replaceMediaItem(player.currentMediaItemIndex, media.buildUpon().setMediaMetadata(meta).build())
        }
    }

    override fun close() = post {
        released = true
        clearDeck()
        events = {}
        player.removeListener(listener)
        main.removeCallbacksAndMessages(null)
        manager.unregisterAudioDeviceCallback(devices)
        sounds.forEach { it.release() }
        layers.values.forEach { it.release() }
        controller?.release() ?: player.release()
        tap.listener = null
    }
}
