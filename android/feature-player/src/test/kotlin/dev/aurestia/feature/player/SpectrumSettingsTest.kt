package dev.aurestia.feature.player

import dev.aurestia.live.SpectrumStyle
import dev.aurestia.live.SpectrumColorStyle
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Test

class SpectrumSettingsTest {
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
            assertEquals(halo, readSpectrum(saved))
            assertEquals("\"keep\"", saved["extra"].toString())
            assertEquals("\"${color.name.lowercase()}\"", saved["colorStyle"].toString())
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
