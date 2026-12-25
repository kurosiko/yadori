import XCTest
@testable import Yadori

final class ConfigSchemaFormTests: XCTestCase {
    func testSimpleJsonParseAndStringifyRoundTrip() throws {
        let input = #"{"a":1,"b":true,"c":"hi\n\"world\"","d":[null,2.5],"e":{"x":"ok"}}"#
        let parsed = try SimpleJson.parse(input).get()
        XCTAssertEqual(SimpleJson.stringify(parsed), input)

        // Escaped unicode surrogate pair (emoji)
        let emojiParsed = try SimpleJson.parse(#""\uD83D\uDE00""#).get()
        XCTAssertEqual(emojiParsed, .str("😀"))
        XCTAssertTrue((try? SimpleJson.parse("{bad}").get()) == nil)
        XCTAssertTrue((try? SimpleJson.parse("123 trailing").get()) == nil)
    }

    func testConfigSchemaParserAndValidationAllTypes() throws {
        let schema = """
        {
          "type": "object",
          "required": ["base_url", "auth"],
          "properties": {
            "base_url": { "type": "string", "format": "uri", "title": "Base URL" },
            "email": { "type": "string", "format": "email", "title": "Email" },
            "retries": { "type": "integer", "title": "Retries" },
            "ratio": { "type": "number", "title": "Ratio" },
            "enabled": { "type": "boolean", "title": "Enabled" },
            "mode": { "type": "string", "enum": ["fast", "safe"], "title": "Mode" },
            "auth": {
              "type": "object",
              "title": "Auth",
              "required": ["issuer"],
              "properties": {
                "issuer": { "type": "string", "format": "uri", "title": "Issuer" },
                "scope": { "type": "string", "title": "Scope" }
              }
            }
          }
        }
        """
        let current = #"{"base_url":"https://moodle.example.edu","auth":{"issuer":"https://sso.example.edu"}}"#
        let model = try ConfigSchemaParser.parse(schemaJson: schema, currentConfigJson: current).get()
        XCTAssertEqual(model.fields.count, 8)
        XCTAssertEqual(model.initialValues["base_url"], "https://moodle.example.edu")
        XCTAssertEqual(model.initialValues["auth.issuer"], "https://sso.example.edu")

        // Valid full serialization
        let serialized = try model.validateAndSerialize([
            "base_url": "https://moodle.example.edu",
            "email": "user@example.edu",
            "retries": "3",
            "ratio": "0.75",
            "enabled": "true",
            "mode": "safe",
            "auth.issuer": "https://sso.example.edu",
            "auth.scope": "openid",
        ]).get()
        let parsed = try SimpleJson.parse(serialized).get()
        guard case .obj(let dict) = parsed else {
            return XCTFail("Expected JSON object")
        }
        XCTAssertEqual(dict["retries"], .num(raw: "3", value: 3))
        XCTAssertEqual(dict["ratio"], .num(raw: "0.75", value: 0.75))
        XCTAssertEqual(dict["enabled"], .bool(true))
        XCTAssertEqual(dict["mode"], .str("safe"))

        // Missing required top-level and nested section fails
        XCTAssertThrowsError(try model.validateAndSerialize([:]).get())
        // Invalid URI/email/integer/enum fails
        XCTAssertThrowsError(try model.validateAndSerialize([
            "base_url": "ftp://invalid",
            "email": "not-an-email",
            "retries": "3.14",
            "mode": "unknown",
            "auth.issuer": "https://sso.example.edu",
        ]).get())
    }
}
