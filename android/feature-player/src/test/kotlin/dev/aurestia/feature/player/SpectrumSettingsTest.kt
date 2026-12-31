package dev.aurestia.feature.player

import dev.aurestia.live.SpectrumStyle
import dev.aurestia.live.SpectrumColorStyle
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Test

class SpectrumSettingsTest {
    @Test
    fun rotationFollowsTheActiveRadialStyleAndPreservesOtherSetups() {
        val prefs = Json.parseToJsonElement(
            """{"style":"spokes","setups":{"ring":{"rotate":false,"bars":42,"gain":80},
                "spokes":{"rotate":true,"bars":32,"gain":140,"artGap":20},"burst":{"rotate":true}}}""",
        ).jsonObject
        val halo = readSpectrum(prefs, SpectrumStyle.Halo)
        assertEquals(true, halo.rotate)
        val switched = saveSpectrum(prefs, readSpectrum(prefs, SpectrumStyle.Bars))
        assertEquals(true, readSpectrum(switched, SpectrumStyle.Ring).rotate)
        val off = saveSpectrum(prefs, halo.copy(rotate = false))
        val setups = off.getValue("setups").jsonObject
        for (style in listOf("ring", "spokes", "halo")) {
            assertEquals("false", setups.getValue(style).jsonObject["rotate"].toString())
        }
        assertEquals("20", setups.getValue("spokes").jsonObject["artGap"].toString())
        assertEquals("140", setups.getValue("spokes").jsonObject["gain"].toString())
        assertEquals("42", setups.getValue("ring").jsonObject["bars"].toString())
        assertEquals("true", setups.getValue("burst").jsonObject["rotate"].toString())
        val ring = readSpectrum(off, SpectrumStyle.Ring)
        assertEquals(false, ring.rotate)
        val on = saveSpectrum(off, ring.copy(rotate = true))
        assertEquals(true, readSpectrum(on, SpectrumStyle.Halo).rotate)
        assertEquals("true", on.getValue("setups").jsonObject.getValue("spokes").jsonObject["rotate"].toString())
    }

    @Test
    fun enablingRotationCreatesCompleteDesktopSetupsFromLegacyDefaults() {
        val legacy = Json.parseToJsonElement("""{"density":"few","sensitivity":"strong"}""").jsonObject
        val on = saveSpectrum(legacy, readSpectrum(legacy).copy(rotate = true))
        for (style in listOf("ring", "spokes", "halo")) {
            val setup = on.getValue("setups").jsonObject.getValue(style).jsonObject
            assertEquals("32", setup["bars"].toString())
            assertEquals("145", setup["gain"].toString())
            assertEquals("true", setup["rotate"].toString())
        }
    }

    @Test
    fun legacyDefaultsAndSharedColorPreferencesSurviveSwitchingStyles() {
        val legacy = readSpectrum(null)
        assertEquals(SpectrumColorStyle.Tonal, legacy.colorStyle)
        assertEquals(true, legacy.blurredBackground)
        val prefs = Json.parseToJsonElement(
            """{"style":"ring","colorStyle":"vibrant","blurredBackground":false,"extra":"keep"}""",
        ).jsonObject
        val ring = readSpectrum(prefs)
        assertEquals(SpectrumColorStyle.Vibrant, ring.colorStyle)
        assertEquals(false, ring.blurredBackground)
        for (color in SpectrumColorStyle.entries) {
            val halo = ring.copy(style = SpectrumStyle.Halo, colorStyle = color)
            val saved = saveSpectrum(prefs, halo)
            assertEquals(halo.copy(colorStyle = SpectrumColorStyle.Vibrant), readSpectrum(saved))
            assertEquals("\"keep\"", saved["extra"].toString())
            assertEquals("\"vibrant\"", saved["colorStyle"].toString())
            assertEquals("false", saved["blurredBackground"].toString())
            assertEquals(ring, readSpectrum(saved, SpectrumStyle.Ring))
        }
    }

    @Test
    fun selectingHaloPreservesOtherSetupsAndUnknownKeys() {
        val existing = Json.parseToJsonElement(
            """{"style":"Ring","setups":{"ring":{"bars":42,"gain":130},"halo":{"extra":7,"look":{"hole":145,"future":8}}}}""",
        ).jsonObject
        val ring = readSpectrum(existing)
        assertEquals(SpectrumStyle.Ring, ring.style)
        val halo = readSpectrum(existing, SpectrumStyle.Halo).copy(sensitivity = 1.17f)
        assertEquals(145, halo.look.hole)
        val saved = saveSpectrum(existing, halo)
        assertEquals(halo, readSpectrum(saved))
        assertEquals(ring, readSpectrum(saved, SpectrumStyle.Ring))
        val setup = saved.getValue("setups").jsonObject.getValue("halo").jsonObject
        assertEquals("7", setup["extra"].toString())
        assertEquals("8", setup.getValue("look").jsonObject["future"].toString())
    }
}
