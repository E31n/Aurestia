package dev.aurestia.design

import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.graphics.toPixelMap
import androidx.compose.ui.input.key.Key
import dev.aurestia.testing.enterKeyboardMode
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.unit.dp
import dev.aurestia.bridge.SettingKey
import dev.aurestia.bridge.ThemeMode
import dev.aurestia.testing.FakeCore
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.io.File

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [36])
class DesignTest {
    @get:Rule val ui = createComposeRule()
    private val core = FakeCore()

    @Test fun every_token_is_mapped() {
        val tokens = core.theme.value.tokens
        val palette = Palette(tokens, MusicColorStyle.Tonal)
        val fields = tokens.javaClass.declaredFields.filter { it.type == String::class.java }
        assertEquals(30, fields.size)
        for (field in fields) {
            field.isAccessible = true
            val other = palette.javaClass.getDeclaredField(field.name).apply { isAccessible = true }
            assertEquals(field.name, rgba(field.get(tokens) as String).value.toLong(), other.getLong(palette))
        }
        assertEquals(Color(0x80112233), rgba("#11223380"))
    }

    @Test fun system_motion_tracks_disabled_animations_only_without_an_override() {
        val settings = core.settings.value
        fun withMotion(value: JsonPrimitive) = settings.copy(values = mapOf(SettingKey.ThemeReduceMotion to value))
        assertTrue(settings.reduceMotion(0f))
        assertFalse(settings.reduceMotion(.5f))
        assertTrue(withMotion(JsonNull).reduceMotion(0f))
        assertFalse(withMotion(JsonNull).reduceMotion(1f))
        assertFalse(withMotion(JsonPrimitive(false)).reduceMotion(0f))
        assertTrue(withMotion(JsonPrimitive(true)).reduceMotion(1f))
    }

    @Test fun vibrant_is_the_default_but_saved_styles_take_priority() {
        val settings = core.settings.value
        assertEquals(MusicColorStyle.Vibrant, settings.musicColorStyle())
        assertEquals(MusicColorStyle.Vibrant, Palette(core.theme.value.tokens).style)
        val legacy = SettingKey.Ui("visualizer") to buildJsonObject { put("colorStyle", JsonPrimitive("tonal")) }
        val saved = SettingKey.Ui("appearance.colorStyle") to JsonPrimitive("mono")
        assertEquals(MusicColorStyle.Tonal, settings.copy(values = mapOf(legacy)).musicColorStyle())
        assertEquals(MusicColorStyle.Mono, settings.copy(values = mapOf(legacy, saved)).musicColorStyle())
    }

    @Test fun bright_accents_remain_readable_on_light_surfaces() {
        fun contrast(a: Color, b: Color): Float {
            val x = a.luminance()
            val y = b.luminance()
            return (maxOf(x, y) + .05f) / (minOf(x, y) + .05f)
        }
        for (seed in listOf("#FFFF00", "#00FF00", "#00FFFF")) {
            val tokens = core.theme.value.tokens.copy(
                background = "#F1F3F6", surface = "#FFFFFF", surfaceRaised = "#E5E7EA",
                accent = seed, focus = seed, viz1 = seed, viz2 = seed, viz3 = seed,
            )
            for (style in MusicColorStyle.entries) {
                val palette = Palette(tokens, style)
                for (color in listOf(palette.accent, palette.focus, palette.viz1, palette.viz2, palette.viz3)) {
                    assertTrue("$style $seed", contrast(color, palette.surfaceRaised) >= 4.5f)
                }
                assertTrue("$style $seed", contrast(palette.accentInk, palette.accent) >= 4.5f)
            }
        }
    }

    @Test @GraphicsMode(GraphicsMode.Mode.NATIVE)
    @Config(fontScale = 1.8f)
    fun track_list_50k() {
        val reads = mutableListOf<Int>()
        ui.setContent {
            AurestiaTheme(core.theme.value) {
                TrackList(core, 50000, { offset, limit ->
                    reads.add(offset)
                    List(limit) { i -> core.tracks.first().copy(title = "Song " + (i + offset)) }
                }, { _, _ -> }, Modifier.testTag("songs"))
            }
        }
        ui.onNodeWithTag("songs").performScrollToIndex(49999)
        ui.onNodeWithText("Song 49999").assertIsDisplayed()
        ui.runOnIdle { assertTrue(reads.size in 2..8) }
    }

    @Test fun touch_targets_are_48dp() {
        ui.setContent {
            AurestiaTheme(core.theme.value) {
                Column {
                    PageHeader("Shelf", {}) {
                        IconButton({}) { AppIcon("menu-dots", stringResource(R.string.kit_more)) }
                    }
                    TrackRow(core, core.tracks.first(), {})
                    Chip("Folk") {}
                }
            }
        }
        ui.onNodeWithContentDescription("More").assertHasClickAction().assertTouchHeightIsEqualTo(48.dp)
        ui.onNodeWithContentDescription("Back").assertHasClickAction().assertTouchWidthIsEqualTo(48.dp)
        ui.onNodeWithText("Folk").assertHeightIsAtLeast(48.dp)
        ui.onNodeWithText(core.tracks.first().title).assertHasClickAction().assertHeightIsAtLeast(48.dp)
    }

    @Test fun dropdown_opens_at_selection_and_accepts_keyboard_navigation() {
        var selected by mutableIntStateOf(1)
        lateinit var root: android.view.View
        ui.setContent {
            root = androidx.compose.ui.platform.LocalView.current
            AurestiaTheme(core.theme.value) {
                Dropdown(listOf("Title", "Artist", "Album"), selected) { selected = it }
            }
        }
        ui.runOnIdle { root.enterKeyboardMode() }
        ui.onNodeWithText("Artist").assertHeightIsAtLeast(48.dp).requestFocus().assertIsFocused().performKeyInput {
            pressKey(Key.Enter)
        }
        ui.onNode(hasText("Artist") and isSelected()).assertIsFocused().performKeyInput {
            pressKey(Key.DirectionDown)
        }
        ui.onNodeWithText("Album").assertIsFocused().performKeyInput { pressKey(Key.Enter) }
        ui.runOnIdle { assertEquals(2, selected) }
        ui.onNodeWithText("Album").assertIsFocused()
    }

    @Test @Config(fontScale = 1.8f, qualifiers = "w320dp-h580dp")
    fun unavailable_selection_has_a_label_and_keeps_long_options_reachable() {
        val longName = "Recently added favourites from the library"
        var selected by mutableIntStateOf(-1)
        ui.setContent {
            AurestiaTheme(core.theme.value) {
                Row(Modifier.horizontalScroll(rememberScrollState())) {
                    Dropdown(listOf(longName), selected, Modifier.widthIn(max = 160.dp)) { selected = it }
                }
            }
        }
        ui.onNodeWithText("Choose…").assertIsDisplayed().performClick()
        ui.onNodeWithText(longName).assertIsDisplayed().performClick()
        ui.onNodeWithText(longName).assertIsDisplayed()
        ui.runOnIdle { assertEquals(0, selected) }
    }

    @Test fun keyboard_seeking_respects_fine_steps_and_track_bounds() {
        val positions = mutableListOf<Int>()
        ui.setContent {
            AurestiaTheme(core.theme.value) { Seekbar(2000, 6000) { positions += it } }
        }
        ui.onNodeWithContentDescription("Seek").requestFocus().performKeyInput {
            pressKey(Key.DirectionLeft)
            withKeyDown(Key.ShiftLeft) { pressKey(Key.DirectionRight) }
            pressKey(Key.DirectionRight)
            pressKey(Key.MoveHome)
            pressKey(Key.MoveEnd)
        }
        assertEquals(listOf(0, 3000, 6000, 0, 6000), positions)
    }

    @Test fun field_pairs_text_and_caret_with_their_container() {
        val palette = Palette(core.theme.value.tokens)
        lateinit var colors: TextFieldColors
        ui.setContent { AurestiaTheme(core.theme.value) { colors = fieldColors() } }
        ui.runOnIdle {
            assertEquals(palette.accentSoft, colors.focusedContainerColor)
            assertEquals(palette.accentSoftInk, colors.focusedTextColor)
            assertEquals(palette.accentSoftInk, colors.cursorColor)
            assertEquals(palette.accentSoftInk, colors.focusedPlaceholderColor)
            assertEquals(palette.accentSoftInk, colors.focusedLabelColor)
            assertEquals(palette.surfaceRaised, colors.unfocusedContainerColor)
            assertEquals(palette.ink, colors.unfocusedTextColor)
            assertEquals(palette.inkMuted, colors.unfocusedPlaceholderColor)
            assertEquals(palette.inkMuted, colors.unfocusedLabelColor)
        }
    }

    @Test fun strings_match_fluent() {
        val root = File(System.getProperty("design.root")!!)
        val keys = Regex("(?m)^([a-z0-9-]+) = ").findAll(root.resolve("ui/au-ui-kit/i18n/en/kit.ftl").readText())
            .map { "kit_" + it.groupValues[1].replace('-', '_') }.toSet()
        val xml = root.resolve("android/design/src/main/res/values/strings.xml").readText()
        assertEquals(keys, Regex("name=\"(kit_\\w+)\"").findAll(xml).map { it.groupValues[1] }.toSet())
    }

    @Test fun seekbar_has_fine_mode() {
        assertEquals(.5f, seekDelta(100f, 200, false), .0001f)
        assertEquals(.0625f, seekDelta(100f, 200, true), .0001f)
    }

    @Test @GraphicsMode(GraphicsMode.Mode.NATIVE)
    @Config(fontScale = 2f, qualifiers = "w412dp-h915dp")
    fun screenshot_surfaces_and_large_type() {
        val base = core.theme.value
        var theme by mutableStateOf(base)
        ui.setContent {
            AurestiaTheme(theme) {
                Surface(Modifier.fillMaxSize().testTag("page"), color = Tokens.colors.background) {
                    Column {
                        PageHeader("Shelf")
                        TrackRow(core, core.tracks.first(), {})
                    }
                }
            }
        }
        for ((mode, background, ink) in listOf(Triple(ThemeMode.Dark, "#11151B", "#FFFFFF"),
            Triple(ThemeMode.Light, "#F4F7F8", "#15181C"), Triple(ThemeMode.Amoled, "#000000", "#FFFFFF"))) {
            ui.runOnIdle { theme = base.copy(mode = mode, tokens = base.tokens.copy(background = background, ink = ink)) }
            val image = ui.onNodeWithTag("page").captureToImage().toPixelMap()
            assertEquals(rgba(background), image[image.width - 1, image.height / 2])
            ui.onNodeWithText("Shelf").assertIsDisplayed()
        }
    }
}
