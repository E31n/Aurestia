package dev.aurestia.playback

import android.app.PendingIntent
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import androidx.media3.common.ForwardingSimpleBasePlayer
import androidx.media3.common.MediaItem
import androidx.media3.common.MediaMetadata
import androidx.media3.common.Player
import androidx.media3.common.util.UnstableApi
import androidx.media3.session.CommandButton
import androidx.media3.session.MediaSession
import androidx.media3.session.MediaSessionService
import androidx.media3.session.SessionCommand
import androidx.media3.session.SessionResult
import com.google.common.util.concurrent.Futures
import com.google.common.util.concurrent.ListenableFuture
import dev.aurestia.bridge.*
import kotlinx.coroutines.*

interface PlaybackHost {
    val core: CoreClient
    val backend: ExoAudioBackend
}

internal const val PAUSE_TIMEOUT = 10 * 60 * 1000L

/** Main-thread guard covers both a pending startService call and an existing session.
 * A service started by a media button can also be the first one here. */
internal class PlaybackSession(private val prompt: () -> Unit, private val start: () -> Unit) {
    var active = false

    fun begin() {
        if (active) return
        try {
            prompt()
        } catch (_: RuntimeException) {
            // A missing Activity or notification permission cannot prevent media playback.
        }
        start()
        active = true
    }
}

internal class PauseTimer(stop: () -> Unit) {
    private val main = Handler(Looper.getMainLooper())
    private val timeout = Runnable { stop() }
    private var pending = false
    fun paused(value: Boolean) {
        if (value == pending) return
        pending = value
        if (value) main.postDelayed(timeout, PAUSE_TIMEOUT) else main.removeCallbacks(timeout)
    }
}

internal fun CoreClient.button(intent: PlaybackIntent) = dispatch(Intent.Playback(intent))

internal fun CoreClient.likeCurrent() {
    val track = playback.value.track ?: return
    dispatch(Intent.Library(LibraryIntent.SetLiked(PlayTarget.Tracks(listOf(track.id)), !track.state.liked)))
}

/** The session can describe the queue and ask the engine to play it. Only resolve can supply a URI. */
@UnstableApi
internal class Controls(player: Player, private val core: CoreClient) : ForwardingSimpleBasePlayer(player) {
    override fun getState(): State {
        val state = super.getState()
        val commands = state.availableCommands.buildUpon()
            .add(Player.COMMAND_SEEK_TO_NEXT).add(Player.COMMAND_SEEK_TO_PREVIOUS)
            .add(Player.COMMAND_SEEK_TO_NEXT_MEDIA_ITEM).add(Player.COMMAND_SEEK_TO_PREVIOUS_MEDIA_ITEM)
            .remove(Player.COMMAND_CHANGE_MEDIA_ITEMS)
            .remove(Player.COMMAND_SET_SPEED_AND_PITCH)
            .remove(Player.COMMAND_SET_SHUFFLE_MODE)
            .remove(Player.COMMAND_SET_REPEAT_MODE)
            .build()
        return state.buildUpon().setAvailableCommands(commands).build()
    }
    private fun send(command: PlaybackIntent): ListenableFuture<*> {
        core.button(command)
        return Futures.immediateVoidFuture()
    }
    override fun handleSetPlayWhenReady(playWhenReady: Boolean) =
        send(if (playWhenReady) PlaybackIntent.Play else PlaybackIntent.Pause)
    override fun handleStop() = send(PlaybackIntent.Stop)
    override fun handleSeek(mediaItemIndex: Int, positionMs: Long, seekCommand: Int) = send(when (seekCommand) {
        Player.COMMAND_SEEK_TO_NEXT, Player.COMMAND_SEEK_TO_NEXT_MEDIA_ITEM -> PlaybackIntent.Next
        Player.COMMAND_SEEK_TO_PREVIOUS, Player.COMMAND_SEEK_TO_PREVIOUS_MEDIA_ITEM -> PlaybackIntent.Previous
        Player.COMMAND_SEEK_FORWARD -> PlaybackIntent.SeekBy(seekForwardIncrement.toInt())
        Player.COMMAND_SEEK_BACK -> PlaybackIntent.SeekBy(-seekBackIncrement.toInt())
        else -> PlaybackIntent.SeekTo(positionMs.coerceIn(0, Int.MAX_VALUE.toLong()).toInt(), core.playback.value.play, 0)
    })
    // Resumption uses metadata only. The subsequent play command restores the real item through Rust.
    override fun handleSetMediaItems(mediaItems: List<MediaItem>, startIndex: Int, startPositionMs: Long) =
        Futures.immediateVoidFuture()
    override fun handlePrepare() = Futures.immediateVoidFuture()
}

@androidx.annotation.OptIn(UnstableApi::class)
class AurestiaPlaybackService : MediaSessionService() {
    private val host get() = application as PlaybackHost
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private val like = SessionCommand("dev.aurestia.like", Bundle.EMPTY)
    private lateinit var session: MediaSession

    private val timer = PauseTimer { pauseAllPlayersAndStopSelf() }
    private val listener = object : Player.Listener {
        override fun onPlayWhenReadyChanged(playWhenReady: Boolean, reason: Int) = schedule()
        override fun onPlaybackStateChanged(playbackState: Int) = schedule()
    }

    private fun schedule() {
        val player = host.backend.player
        timer.paused(!player.playWhenReady || player.playbackState == Player.STATE_ENDED || player.playbackState == Player.STATE_IDLE)
    }

    private val callbacks = object : MediaSession.Callback {
        override fun onConnect(session: MediaSession, controller: MediaSession.ControllerInfo): MediaSession.ConnectionResult {
            val commands = MediaSession.ConnectionResult.DEFAULT_SESSION_COMMANDS.buildUpon().add(like).build()
            return MediaSession.ConnectionResult.AcceptedResultBuilder(session)
                .setAvailableSessionCommands(commands).build()
        }

        override fun onCustomCommand(
            session: MediaSession, controller: MediaSession.ControllerInfo, customCommand: SessionCommand, args: Bundle,
        ): ListenableFuture<SessionResult> {
            if (customCommand != like) return Futures.immediateFuture(SessionResult(SessionResult.RESULT_ERROR_NOT_SUPPORTED))
            host.core.likeCurrent()
            return Futures.immediateFuture(SessionResult(SessionResult.RESULT_SUCCESS))
        }

        override fun onPlaybackResumption(
            mediaSession: MediaSession, controller: MediaSession.ControllerInfo, isForPlayback: Boolean,
        ): ListenableFuture<MediaSession.MediaItemsWithStartPosition> {
            val state = host.core.playback.value
            val track = state.track ?: return Futures.immediateFailedFuture(IllegalStateException())
            val metadata = MediaMetadata.Builder().setTitle(track.title).setArtist(track.artists.joinToString { it.name }).build()
            val item = MediaItem.Builder().setMediaId(track.id.toString()).setMediaMetadata(metadata).build()
            return Futures.immediateFuture(MediaSession.MediaItemsWithStartPosition(listOf(item), 0, state.positionMs.toLong()))
        }
    }

    private fun heart(liked: Boolean): CommandButton {
        val icon = if (liked) CommandButton.ICON_HEART_FILLED else CommandButton.ICON_HEART_UNFILLED
        return CommandButton.Builder(icon).setSessionCommand(like)
            .setDisplayName(getString(if (liked) R.string.unlike else R.string.like)).build()
    }

    override fun onCreate() {
        super.onCreate()
        setForegroundServiceTimeoutMs(PAUSE_TIMEOUT)
        val core = host.core
        val backend = host.backend
        val builder = MediaSession.Builder(this, backend.controls(core)).setCallback(callbacks)
            .setMediaButtonPreferences(listOf(heart(core.playback.value.track?.state?.liked == true)))
        packageManager.getLaunchIntentForPackage(packageName)?.let {
            builder.setSessionActivity(PendingIntent.getActivity(this, 0, it,
                PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT))
        }
        session = builder.build()
        addSession(session)
        backend.session.active = true
        backend.player.addListener(listener)
        schedule()
        scope.launch {
            var last: Track? = null
            var play = -1L
            core.playback.collect { state ->
                val track = state.track
                if (track != null && (last != track || state.play != play)) {
                    backend.metadata(track)
                    session.setMediaButtonPreferences(listOf(heart(track.state.liked)))
                    last = track
                    play = state.play
                }
            }
        }
    }

    override fun onGetSession(controllerInfo: MediaSession.ControllerInfo): MediaSession? =
        session.takeIf { controllerInfo.isTrusted || controllerInfo.packageName == packageName }

    override fun onDestroy() {
        host.backend.session.active = false
        timer.paused(false)
        scope.cancel()
        host.backend.player.removeListener(listener)
        session.release()
        super.onDestroy()
    }
}
