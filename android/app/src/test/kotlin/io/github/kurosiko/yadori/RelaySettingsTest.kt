package io.github.kurosiko.yadori

import io.github.kurosiko.yadori.data.AppPreferences
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class RelaySettingsTest {
    @Test
    fun normalizeTrimsWhitespaceAndTrailingSlashes() {
        assertEquals(
            "https://yadori.kurosiko.com",
            AppPreferences.normalizeRelayUrl("  https://yadori.kurosiko.com///  "),
        )
        assertEquals("", AppPreferences.normalizeRelayUrl("   "))
    }

    @Test
    fun isValidRelayUrlEnforcesHttpsExceptLoopback() {
        assertTrue(AppPreferences.isValidRelayUrl("https://yadori.kurosiko.com"))
        assertTrue(AppPreferences.isValidRelayUrl("https://relay.example.com/"))
        assertTrue(AppPreferences.isValidRelayUrl("http://127.0.0.1:8787"))
        assertTrue(AppPreferences.isValidRelayUrl("http://localhost:8787"))
        assertTrue(AppPreferences.isValidRelayUrl("http://[::1]:8787"))

        assertFalse(AppPreferences.isValidRelayUrl(""))
        assertFalse(AppPreferences.isValidRelayUrl("http://yadori.kurosiko.com"))
        assertFalse(AppPreferences.isValidRelayUrl("http://example.com"))
        assertFalse(AppPreferences.isValidRelayUrl("ftp://example.com"))
        assertFalse(AppPreferences.isValidRelayUrl("https://user:pass@example.com"))
        assertFalse(AppPreferences.isValidRelayUrl("https://example.com?foo=bar"))
        assertFalse(AppPreferences.isValidRelayUrl("https://example.com#frag"))
        assertFalse(AppPreferences.isValidRelayUrl("not a url"))
    }
}
