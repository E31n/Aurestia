package dev.aurestia.home.blocks

import dev.aurestia.live.SpectrumStyle
import org.junit.Assert.assertEquals
import org.junit.Test

class SpectrumStyleTest {
    @Test
    fun haloAndLegacyTileNamesResolveToLiveStyles() {
        assertEquals(SpectrumStyle.Halo, spectrumStyle("halo"))
        assertEquals(SpectrumStyle.Ring, spectrumStyle("burst"))
        assertEquals(SpectrumStyle.Wave, spectrumStyle("strings"))
        assertEquals(SpectrumStyle.Bars, spectrumStyle("unknown"))
    }
}
