package dev.aurestia.live

import androidx.compose.foundation.layout.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.unit.dp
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

    @Test fun analyser_measures_real_samples() {
        val analyser = Analyser()
        val tone = FloatArray(1024) { sin(2 * PI * it / 32).toFloat() }
        analyser.accept(tone, tone.size, 48000)
        val bins = analyser.read()
        assertTrue(bins.max() > .95f)
        assertTrue(bins.first() < .05f)
        analyser.accept(FloatArray(1024), 1024, 48000)
        assertEquals(0f, analyser.read().max(), .001f)
    }

    @Test fun bars_ring_wave() {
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
}
