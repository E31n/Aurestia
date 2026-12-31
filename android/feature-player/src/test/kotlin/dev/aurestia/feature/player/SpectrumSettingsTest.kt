package dev.aurestia.feature.player

import dev.aurestia.live.SpectrumStyle
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Test

class SpectrumSettingsTest {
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
