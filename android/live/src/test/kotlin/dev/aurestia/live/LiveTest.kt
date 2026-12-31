package dev.aurestia.live

import androidx.compose.foundation.layout.*
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleOwner
import androidx.lifecycle.LifecycleRegistry
import androidx.lifecycle.compose.LocalLifecycleOwner
import dev.aurestia.bridge.*
import dev.aurestia.design.AurestiaTheme
import dev.aurestia.testing.FakeCore
import kotlin.math.*
import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [36])
class LiveTest {
    @get:Rule val ui = createComposeRule()
    @Test fun words_light_up_on_time() {
        val word = LyricWord(1500, 3500, 0, 5)
        val line = LyricLine(1500, 3500, "Glass", listOf(word), Voice.Main, emptyList(), null, null)
        val doc = LyricsDoc(LyricsOrigin.Embedded, SyncLevel.Word, null, listOf(line), emptyList())
        assertEquals(-1, doc.lineAt(1499))
        for (i in 0 until 40) {
            val now = 1500 + 50 * i
            assertEquals(0, doc.lineAt(now))
            assertTrue(abs(word.share(now, false) * 2000 + 1500 - now) <= 30)
        }
        assertEquals(1f, word.share(1500, true), 0f)
        assertEquals(0f, word.share(1499, true), 0f)
    }

    @Test @Config(fontScale = 2f)
    fun ruby_over_the_right_characters() {
        val text = "☀🌊海"
        val ruby = Ruby(7, 10, "うみ")
        assertEquals("海", text.substring(text.charIndex(ruby.from), text.charIndex(ruby.to)))
        val line = LyricLine(0, 1000, text, emptyList(), Voice.Main, listOf(ruby), null, null)
        ui.setContent {
            AurestiaTheme(FakeCore().theme.value) {
                SungLine(line, true, LyricLayers(true, false, false), { 100 })
            }
        }
        ui.onNodeWithText(text).assertIsDisplayed()
    }

    @Test fun low_tone_does_not_fill_several_display_bands() {
        val analyser = Analyser()
        val tone = FloatArray(1024) { sin(2 * PI * it / 512).toFloat() }
        analyser.accept(tone, tone.size, 48000)
        val bins = analyser.read(0)
        assertTrue(bins.max() > .8f)
        assertTrue(bins.count { it > .7f } <= 3)
    }

    @Test fun analyser_measures_real_samples() {
        val analyser = Analyser()
        val tone = FloatArray(1024) { sin(2 * PI * it / 32).toFloat() }
        analyser.accept(tone, tone.size, 48000)
        val bins = analyser.read(0)
        assertTrue(bins.max() > .95f)
        assertTrue(bins.first() < .05f)
        analyser.accept(FloatArray(1024), 1024, 48000)
        assertEquals(0f, analyser.read(22_000_000).max(), .001f)
    }

    @Test fun every_style_draws_when_paused() {
        val core = FakeCore()
        ui.setContent {
            AurestiaTheme(core.theme.value) {
                Column {
                    for (style in SpectrumStyle.entries)
                        Spectrum(false, SpectrumSettings(style), Modifier.size(96.dp).testTag(style.name))
                }
            }
        }
        SpectrumStyle.entries.forEach { ui.onNodeWithTag(it.name).assertIsDisplayed() }
    }

    @Test fun ring_and_halo_center_the_cover_on_the_shorter_axis() {
        val core = FakeCore()
        val styles = listOf(SpectrumStyle.Ring, SpectrumStyle.Halo)
        ui.setContent {
            AurestiaTheme(core.theme.value) {
                Column {
                    for (style in styles) {
                        val size = if (style == SpectrumStyle.Ring) Modifier.size(200.dp, 100.dp) else Modifier.size(100.dp, 200.dp)
                        Spectrum(false, SpectrumSettings(style), size.testTag(style.name)) { cover ->
                            Box(cover.testTag("cover-${style.name}"))
                        }
                    }
                }
            }
        }
        for (style in styles) {
            val stage = ui.onNodeWithTag(style.name).fetchSemanticsNode().boundsInRoot
            val cover = ui.onNodeWithTag("cover-${style.name}").fetchSemanticsNode().boundsInRoot
            assertEquals(stage.center.x, cover.center.x, 1f)
            assertEquals(stage.center.y, cover.center.y, 1f)
            assertEquals(cover.width, cover.height, 1f)
            assertEquals(min(stage.width, stage.height) * SpectrumSettings(style).ringDiameterFraction(), cover.width, 1f)
        }
    }

    @Test fun playhead_resyncs_after_resume_without_a_new_playback_snapshot() {
        val core = FakeCore()
        val playing = core.playback.value.copy(status = PlayStatus.Playing, atMonoMs = 0, positionMs = 2000)
        val owner = object : LifecycleOwner {
            override val lifecycle = LifecycleRegistry(this)
        }
        lateinit var position: androidx.compose.runtime.State<Int>
        ui.runOnUiThread { owner.lifecycle.currentState = Lifecycle.State.RESUMED }
        ui.mainClock.autoAdvance = false
        try {
            ui.setContent {
                CompositionLocalProvider(LocalLifecycleOwner provides owner) {
                    position = rememberPlayhead(core, playing)
                }
            }
            ui.mainClock.advanceTimeBy(96)
            assertTrue(position.value > 2000)
            ui.runOnUiThread { owner.lifecycle.currentState = Lifecycle.State.STARTED }
            ui.mainClock.advanceTimeBy(64)
            val stopped = position.value
            ui.mainClock.advanceTimeBy(96)
            assertEquals(stopped, position.value)
            ui.runOnUiThread {
                core.now = 30_000
                owner.lifecycle.currentState = Lifecycle.State.RESUMED
            }
            ui.mainClock.advanceTimeBy(96)
            assertTrue(position.value in 32_000..32_100)
            assertTrue(core.intents.isEmpty())
        } finally {
            ui.runOnUiThread { owner.lifecycle.currentState = Lifecycle.State.DESTROYED }
            ui.mainClock.autoAdvance = true
        }
    }

    @Test fun spectrum_reads_each_frame_only_while_playing_and_resumed() {
        val core = FakeCore()
        val clock = SpectrumClock()
        val settings = SpectrumSettings(SpectrumStyle.Halo, rotate = true)
        val playing = mutableStateOf(true)
        val owner = object : LifecycleOwner {
            override val lifecycle = LifecycleRegistry(this)
        }
        val bins = FloatArray(128)
        var reads = 0
        var compositions = 0
        val source = SpectrumSource {
            reads++
            bins[0] = (reads % 2).toFloat()
            bins
        }
        ui.runOnUiThread { owner.lifecycle.currentState = Lifecycle.State.RESUMED }
        // Pause the test clock before attaching the continuously animated view.
        ui.mainClock.autoAdvance = false
        ui.setContent {
            AurestiaTheme(core.theme.value) {
                CompositionLocalProvider(LocalLifecycleOwner provides owner, LocalSpectrum provides source) {
                    SideEffect { compositions++ }
                    Spectrum(playing.value, settings, Modifier.size(96.dp), clock = clock)
                }
            }
        }
        try {
            ui.mainClock.advanceTimeBy(96)
            val initial = reads
            val initialTurn = clock.radians
            val composed = compositions
            ui.mainClock.advanceTimeBy(96)
            assertTrue("Expected continuous frame reads, got $initial then $reads", reads >= initial + 4)
            assertTrue(clock.radians > initialTurn)
            assertEquals(composed, compositions)
            ui.runOnUiThread { owner.lifecycle.currentState = Lifecycle.State.STARTED }
            ui.mainClock.advanceTimeBy(32)
            val background = reads
            val backgroundTurn = clock.radians
            ui.mainClock.advanceTimeBy(96)
            assertEquals(background, reads)
            assertEquals(backgroundTurn, clock.radians, 0f)
            ui.runOnUiThread { owner.lifecycle.currentState = Lifecycle.State.RESUMED }
            ui.mainClock.advanceTimeBy(96)
            assertTrue(reads > background)
            ui.runOnUiThread {
                playing.value = false
                androidx.compose.runtime.snapshots.Snapshot.sendApplyNotifications()
            }
            ui.mainClock.advanceTimeBy(32)
            val paused = reads
            val pausedTurn = clock.radians
            ui.mainClock.advanceTimeBy(96)
            assertEquals(paused, reads)
            assertEquals(pausedTurn, clock.radians, 0f)
            ui.runOnUiThread {
                playing.value = true
                androidx.compose.runtime.snapshots.Snapshot.sendApplyNotifications()
            }
            ui.mainClock.advanceTimeBy(96)
            assertTrue("resuming playback must restart analysis", reads > paused)
            assertTrue(clock.radians > pausedTurn)
        } finally {
            ui.runOnUiThread { owner.lifecycle.currentState = Lifecycle.State.DESTROYED }
            ui.mainClock.autoAdvance = true
        }
    }
}
