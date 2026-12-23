package io.github.kurosiko.yadori

import io.github.kurosiko.yadori.ui.config.ConfigSchemaParser
import io.github.kurosiko.yadori.ui.config.JsonValue
import io.github.kurosiko.yadori.ui.config.SimpleJson
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class ConfigSchemaFormTest {
    @Test
    fun simpleJsonRoundTripsEscapesAndNumbers() {
        val src = """{"a":"hello\n\"world\"","n":42,"f":3.5,"b":true,"x":null,"arr":[1,2]}"""
        val parsed = SimpleJson.parse(src).getOrThrow() as JsonValue.Obj
        assertEquals("hello\n\"world\"", (parsed.entries["a"] as JsonValue.Str).value)
        assertTrue((parsed.entries["n"] as JsonValue.Num).isIntegerLiteral)
        assertEquals(false, (parsed.entries["f"] as JsonValue.Num).isIntegerLiteral)
        assertEquals(src, SimpleJson.stringify(parsed))
        assertTrue(SimpleJson.parse("""{"a":1} trailing""").isFailure)
    }

    @Test
    fun parsesAndValidatesAllSupportedSchemaTypesAndOneLevelNesting() {
        val schema = """
            {
              "type": "object",
              "properties": {
                "endpoint": { "type": "string", "format": "uri", "title": "Endpoint" },
                "contact": { "type": "string", "format": "email", "title": "Email" },
                "retries": { "type": "integer", "title": "Retries" },
                "ratio": { "type": "number", "title": "Ratio" },
                "enabled": { "type": "boolean", "title": "Enabled" },
                "mode": { "enum": ["fast", "safe"], "title": "Mode" },
                "auth": {
                  "type": "object",
                  "title": "Auth",
                  "properties": {
                    "issuer": { "type": "string", "format": "uri", "title": "Issuer" }
                  },
                  "required": ["issuer"]
                }
              },
              "required": ["endpoint"]
            }
        """.trimIndent()
        val existing = """{"endpoint":"https://moodle.example.edu","retries":3,"auth":{"issuer":"https://idp.example.edu"}}"""
        val model = ConfigSchemaParser.parse(schema, existing).getOrThrow()
        assertEquals("https://moodle.example.edu", model.initialValues["endpoint"])
        assertEquals("3", model.initialValues["retries"])
        assertEquals("https://idp.example.edu", model.initialValues["auth.issuer"])

        val valid = model.validateAndSerialize(
            mapOf(
                "endpoint" to "https://moodle.example.edu/api",
                "contact" to "user@example.edu",
                "retries" to "5",
                "ratio" to "0.75",
                "enabled" to "true",
                "mode" to "safe",
                "auth.issuer" to "https://idp.example.edu",
            ),
        ).getOrThrow()
        val obj = SimpleJson.parse(valid).getOrThrow() as JsonValue.Obj
        assertEquals("https://moodle.example.edu/api", (obj.entries["endpoint"] as JsonValue.Str).value)
        assertEquals("5", (obj.entries["retries"] as JsonValue.Num).raw)
        assertEquals(true, (obj.entries["enabled"] as JsonValue.Bool).value)
        assertEquals("safe", (obj.entries["mode"] as JsonValue.Str).value)
        val auth = obj.entries["auth"] as JsonValue.Obj
        assertEquals("https://idp.example.edu", (auth.entries["issuer"] as JsonValue.Str).value)

        // Missing required
        assertTrue(model.validateAndSerialize(emptyMap()).isFailure)
        // Bad URI scheme
        assertTrue(model.validateAndSerialize(mapOf("endpoint" to "ftp://bad.example")).isFailure)
        // Bad email
        assertTrue(
            model.validateAndSerialize(
                mapOf("endpoint" to "https://ok.example", "contact" to "not-an-email"),
            ).isFailure,
        )
        // Non-integer for integer field
        assertTrue(
            model.validateAndSerialize(
                mapOf("endpoint" to "https://ok.example", "retries" to "1.5"),
            ).isFailure,
        )
        // Invalid enum value
        assertTrue(
            model.validateAndSerialize(
                mapOf("endpoint" to "https://ok.example", "mode" to "turbo"),
            ).isFailure,
        )
    }

    @Test
    fun emptySchemaReturnsEmptyObject() {
        val model = ConfigSchemaParser.parse(null, "{}").getOrThrow()
        assertTrue(model.isEmpty)
        assertEquals("{}", model.validateAndSerialize(emptyMap()).getOrThrow())
    }
}
