import XCTest
@testable import Yadori

final class AppPreferencesTests: XCTestCase {
    func testRelayUrlNormalizationAndValidation() {
        XCTAssertEqual(AppPreferences.normalizeRelayUrl("  https://yadori.kurosiko.com/// "), "https://yadori.kurosiko.com")

        XCTAssertTrue(AppPreferences.isValidRelayUrl("https://yadori.kurosiko.com"))
        XCTAssertTrue(AppPreferences.isValidRelayUrl("https://relay.example.org:8443/"))
        XCTAssertTrue(AppPreferences.isValidRelayUrl("http://localhost:8787"))
        XCTAssertTrue(AppPreferences.isValidRelayUrl("http://127.0.0.1:8787"))
        XCTAssertTrue(AppPreferences.isValidRelayUrl("http://[::1]:8787"))

        XCTAssertFalse(AppPreferences.isValidRelayUrl(""))
        XCTAssertFalse(AppPreferences.isValidRelayUrl("http://example.com"))
        XCTAssertFalse(AppPreferences.isValidRelayUrl("ftp://relay.example.com"))
        XCTAssertFalse(AppPreferences.isValidRelayUrl("https://relay.example.com?foo=bar"))
        XCTAssertFalse(AppPreferences.isValidRelayUrl("https://relay.example.com#frag"))
        XCTAssertFalse(AppPreferences.isValidRelayUrl("https://user:pass@relay.example.com"))
        XCTAssertFalse(AppPreferences.isValidRelayUrl("https://relay.example.com/has space"))
    }

    func testRelayPreferenceDefaultAndReset() {
        let suiteName = "io.github.kurosiko.yadori.tests.\(UUID().uuidString)"
        let defaults = UserDefaults(suiteName: suiteName)!
        defer { defaults.removePersistentDomain(forName: suiteName) }

        let prefs = AppPreferences(defaults: defaults, defaultRelayUrl: "https://default.example.test/")
        XCTAssertEqual(prefs.relayUrl, "https://default.example.test")
        XCTAssertFalse(prefs.hasCustomRelayUrl)

        prefs.relayUrl = "https://custom.example.test///"
        XCTAssertEqual(prefs.relayUrl, "https://custom.example.test")
        XCTAssertTrue(prefs.hasCustomRelayUrl)

        prefs.resetRelayUrlToDefault()
        XCTAssertEqual(prefs.relayUrl, "https://default.example.test")
        XCTAssertFalse(prefs.hasCustomRelayUrl)
    }
}
