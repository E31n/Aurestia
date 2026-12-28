package dev.aurestia.feature.settings

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class LocalNetworkTest {
    @Test fun localHostsNeedPermission() {
        listOf("192.168.0.42", "10.1.1.1", "172.31.255.255", "music.local", "nas", "[fd00::1]").forEach {
            assertTrue(it, localServer("https://$it:4040/music"))
        }
        listOf("example.org", "172.32.0.1", "127.0.0.1", "[::1]", "music.local.example.org").forEach {
            assertFalse(it, localServer("https://$it"))
        }
        assertFalse(localServer(null))
    }
}
