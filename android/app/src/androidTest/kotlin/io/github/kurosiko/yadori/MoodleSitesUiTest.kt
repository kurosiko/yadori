package io.github.kurosiko.yadori

import androidx.compose.material3.MaterialTheme
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.test.platform.app.InstrumentationRegistry
import io.github.kurosiko.yadori.ui.MoodleSitesCard
import io.github.kurosiko.yadori.ui.config.ConfigSchemaParser
import io.github.kurosiko.yadori.ui.config.MoodleSites
import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test

class MoodleSitesUiTest {
    @get:Rule val ui = createComposeRule()
    private fun label(id: Int) = InstrumentationRegistry.getInstrumentation().targetContext.getString(id)

    @Test
    fun addSecondSiteAndSaveOnlyItsCredentials() {
        val fields = """"base_url":{"type":"string"},"service":{"type":"string"}"""
        val groups = (2..4).joinToString(",") {
            """"site_$it":{"type":"object","properties":{$fields,"alias":{"type":"string"}}}"""
        }
        val schema = """{"properties":{$fields,"site_label":{"type":"string"},"default_site":{"type":"string"},$groups}}"""
        val config = """{"base_url":"https://uni.example.edu","site_label":"Campus"}"""
        val sites = requireNotNull(MoodleSites.from("modile", schema, config, MoodleSites.slots.flatMap { it.secrets }.toSet()))
        var saved = ""
        val keys = mutableListOf<String>()
        ui.setContent {
            MaterialTheme {
                MoodleSitesCard(sites, setOf("moodle_token"), { saved = it; true }, { key, _ -> keys.add(key) })
            }
        }
        ui.onNodeWithText("Campus").assertIsDisplayed()
        ui.onNodeWithText(label(R.string.moodle_token)).assertDoesNotExist()
        ui.onNodeWithText(label(R.string.moodle_add)).performClick()
        val save = ui.onNodeWithText(label(R.string.action_save))
        save.assertIsNotEnabled()
        val inputs = ui.onAllNodes(hasSetTextAction())
        inputs.assertCountEquals(3)
        inputs[0].performTextInput("https://lab.example.edu")
        inputs[1].performTextInput("Campus")
        save.assertIsNotEnabled()
        inputs[1].performTextReplacement("Lab")
        ui.onNodeWithText(label(R.string.moodle_make_default)).performScrollTo().performClick()
        inputs[2].performScrollTo().performTextInput("test-only")
        save.performClick()
        ui.waitForIdle()
        assertEquals(listOf("site_2_moodle_token"), keys)
        assertFalse(saved.contains("test-only"))
        val values = ConfigSchemaParser.parse(schema, saved).getOrThrow().initialValues
        assertEquals("https://uni.example.edu", values["base_url"])
        assertEquals("Lab", values["site_2.alias"])
        assertEquals("site_2", values["default_site"])

        // The fixture intentionally keeps the original configuration after the callback.
        ui.onNodeWithText("Campus").performClick()
        inputs[0].performTextReplacement("https://new.example.edu")
        save.performClick()
        ui.onNodeWithText(label(R.string.moodle_continue)).assertIsDisplayed()
        ui.onNodeWithText(label(R.string.action_cancel)).performClick()
        inputs[0].assertTextContains("https://new.example.edu")
        assertEquals(listOf("site_2_moodle_token"), keys)
        assertEquals("site_2", ConfigSchemaParser.parse(schema, saved).getOrThrow().initialValues["default_site"])
    }
}
