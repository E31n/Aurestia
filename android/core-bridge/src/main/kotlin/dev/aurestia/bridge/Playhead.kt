package dev.aurestia.bridge

import java.util.concurrent.atomic.AtomicLong

fun PlaybackSlice.positionAt(monoMs: Long): Int {
    if (status != PlayStatus.Playing) return positionMs
    val at = positionMs + (monoMs - atMonoMs).coerceAtLeast(0) * dsp.speed.toDouble()
    loopRange?.let {
        if (it.startMs < it.endMs && it.endMs <= durationMs && positionMs <= it.endMs && at >= it.endMs) {
            return it.startMs + ((at - it.endMs) % (it.endMs - it.startMs)).toInt()
        }
    }
    return at.toInt().coerceIn(0, maxOf(durationMs, positionMs))
}

private val previewSequence = AtomicLong()

class Playhead {
    private var held: Int? = null
    private var chosen: PlaybackIntent.SeekTo? = null
    fun hold(ms: Int) { held = ms }
    fun letGo(ms: Int, core: CoreClient) {
        held = null
        val slice = core.playback.value
        val seq = (core as? Core)?.sequence() ?: previewSequence.updateAndGet { maxOf(it, slice.seekSequence) + 1 }
        val seek = PlaybackIntent.SeekTo(ms, slice.play, seq)
        chosen = seek
        core.dispatch(Intent.Playback(seek))
    }

    fun at(slice: PlaybackSlice, monoMs: Long): Int {
        held?.let { return it }
        chosen?.let { if (slice.play == it.play && slice.seekSequence < it.sequence) return it.ms }
        chosen = null
        return slice.positionAt(monoMs)
    }
}
