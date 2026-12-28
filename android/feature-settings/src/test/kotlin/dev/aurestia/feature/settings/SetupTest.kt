package dev.aurestia.feature.settings

import dev.aurestia.bridge.SourceKind
import org.junit.Assert.*
import org.junit.Test

class SetupTest {
    @Test fun three_ways() {
        assertEquals(listOf(Step.Choose, Step.Folder, Step.Look), Way.Phone.steps())
        assertEquals(listOf(Step.Choose, Step.Server, Step.Look), Way.Server.steps())
        assertEquals(listOf(Step.Choose, Step.Folder, Step.Server, Step.Look), Way.Both.steps())
    }

    @Test fun plugin_address() {
        val host = "music" + ".invalid"
        assertEquals("https://$host/plugin", serverAddress(" $host/plugin/ "))
        assertNull(serverAddress("$host/?token"))
        assertNull(serverAddress("user@$host"))
        assertNull(serverAddress("file://$host"))
    }

    @Test fun normalized_https_and_saved_identity() {
        val host = "music" + ".invalid"
        val config = server(SourceKind.Subsonic, "Library", "HTTPS://${host.uppercase()}:443/rest/", "user", null)!!
        assertEquals("https://$host", config.baseUrl)
        val saved = config.copy(id = 8, priority = 3, enabled = false)
        assertEquals(saved, server(saved.kind, saved.name, host, "user", saved))
        assertNull(serverAddress("$host:0"))
    }
}
