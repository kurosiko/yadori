package io.github.kurosiko.yadori

import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.mutableStateOf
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
        val declared = MoodleSites.slots.flatMap { it.secrets }.toSet()
        val saved = mutableStateOf(config)
        val configured = mutableStateOf(setOf("moodle_token"))
        val keys = mutableListOf<String>()
        ui.setContent {
            MaterialTheme {
                val sites = requireNotNull(MoodleSites.from("modile", schema, saved.value, declared))
                MoodleSitesCard(
                    sites, configured.value,
                    { saved.value = it; true },
                    { key, _ -> configured.value += key; keys.add(key) },
                )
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
        ui.onNodeWithText(label(R.string.moodle_make_default)).assertIsOn()
        ui.onNodeWithText(label(R.string.moodle_login)).performScrollTo().performClick()
        inputs.assertCountEquals(4)
        inputs[2].performScrollTo().performTextInput("student")
        save.assertIsNotEnabled()
        inputs[3].performScrollTo().performTextInput("test-password")
        save.assertIsEnabled()
        ui.onNodeWithText(label(R.string.moodle_token)).performScrollTo().performClick()
        inputs[2].performScrollTo().performTextInput("test-only")
        save.performClick()
        ui.waitForIdle()
        assertEquals(listOf("site_2_moodle_token"), keys)
        assertFalse(saved.value.contains("test-only"))
        val values = ConfigSchemaParser.parse(schema, saved.value).getOrThrow().initialValues
        assertEquals("https://uni.example.edu", values["base_url"])
        assertEquals("Lab", values["site_2.alias"])
        assertEquals("site_2", values["default_site"])

        ui.onNodeWithText("Lab").assertIsDisplayed()
        ui.onAllNodesWithText(label(R.string.moodle_ready)).assertCountEquals(2)
        val beforeEdit = saved.value
        ui.onNodeWithText("Campus").performClick()
        inputs[0].performTextReplacement("https://new.example.edu")
        save.performClick()
        ui.onNodeWithText(label(R.string.moodle_continue)).assertIsDisplayed()
        ui.onNodeWithText(label(R.string.action_cancel)).performClick()
        inputs[0].assertTextContains("https://new.example.edu")
        assertEquals(listOf("site_2_moodle_token"), keys)
        assertEquals(beforeEdit, saved.value)
        ui.onNodeWithText(label(R.string.action_cancel)).performClick()
        ui.onNodeWithText("Lab").performClick()
        inputs[1].performTextReplacement("Research")
        save.performClick()
        ui.onNodeWithText("Research").assertIsDisplayed()
        assertEquals(listOf("site_2_moodle_token"), keys)
        assertEquals("site_2", ConfigSchemaParser.parse(schema, saved.value).getOrThrow().initialValues["default_site"])
    }
}
