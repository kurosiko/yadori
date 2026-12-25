package io.github.kurosiko.yadori

import io.github.kurosiko.yadori.ui.config.MoodleSites
import org.junit.Assert.*
import org.junit.Test

class MoodleSitesTest {
    private val fields = """"base_url":{"type":"string"},"service":{"type":"string"}"""
    private val groups = (2..4).joinToString(",") {
        """"site_$it":{"type":"object","properties":{$fields,"alias":{"type":"string"}},"required":["base_url"]}"""
    }
    private val schema = """{"properties":{$fields,"site_label":{"type":"string"},"default_site":{"type":"string"},$groups}}"""
    private val keys = MoodleSites.slots.flatMap { it.secrets }.toSet()
    private fun sites(json: String) = requireNotNull(MoodleSites.from("modile", schema, json, keys))

    @Test
    fun preserveDefaultAndCredentialSlotsAcrossRenameRemovalAndGapFill() {
        val initial = sites("""{"base_url":"https://one.edu","site_3":{"base_url":"https://three.edu","alias":"Lab"},"default_site":"lab"}""")
        val (first, second, third) = MoodleSites.slots
        assertEquals(third, initial.default)
        assertEquals(second, initial.next)
        assertTrue(initial.aliasTaken(first, "LAB"))
        assertTrue(initial.aliasTaken(third, "site_1"))
        val renamed = sites(initial.update(third, "https://three.edu", "Research", "", true).getOrThrow())
        assertEquals(third, renamed.default)
        val removed = sites(renamed.remove(first).getOrThrow())
        assertEquals(listOf(third), removed.active)
        val added = sites(removed.update(first, "https://new.edu", "", "", false).getOrThrow())
        assertEquals(third, added.default)
        assertEquals(first, sites(added.remove(third).getOrThrow()).default)
        assertFalse(third.authenticated(setOf(third.username, first.password)))
        assertTrue(third.authenticated(setOf(third.username, third.password)))
    }

    @Test
    fun incompatibleLayoutsKeepGenericEditor() {
        assertNull(MoodleSites.from("other", schema, "{}", keys))
        assertNull(MoodleSites.from("modile", schema, "{}", keys - "moodle_token"))
        assertNull(MoodleSites.from("modile", schema.replace("service", "other"), "{}", keys))
    }
}
