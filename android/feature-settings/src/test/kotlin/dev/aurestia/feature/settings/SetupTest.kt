package dev.aurestia.feature.settings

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

    @Test fun only_real_local_folders() {
        assertEquals("/root/Music/Jazz", localPath("primary:Music/Jazz", "/root"))
        assertNull(localPath("cloud:Music", "/root"))
        assertNull(localPath("primary:../other", "/root"))
    }
}
