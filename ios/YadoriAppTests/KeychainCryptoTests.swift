import CryptoKit
import Security
import XCTest
@testable import Yadori

final class KeychainCryptoTests: XCTestCase {
    func testDevicePublicKeyIsUncompressedSec1AndSignatureVerifies() throws {
        let crypto = InMemoryKeychainCrypto()
        let pub = crypto.devicePublicKeySec1()
        XCTAssertEqual(pub.count, 65)
        XCTAssertEqual(pub.first, 0x04)

        let payload = Data("yadori-ios-grant-test-payload".utf8)
        let sig = try crypto.sign(data: payload)
        XCTAssertEqual(sig.count, 64)

        let verifyingKey = try P256.Signing.PublicKey(x963Representation: pub)
        let parsedSig = try P256.Signing.ECDSASignature(rawRepresentation: sig)
        XCTAssertTrue(verifyingKey.isValidSignature(parsedSig, for: payload))
        XCTAssertFalse(verifyingKey.isValidSignature(parsedSig, for: Data("tampered".utf8)))
    }

    func testSealAndOpenRoundTripUsesUniqueNoncesAndRejectsTampering() throws {
        let crypto = InMemoryKeychainCrypto()
        let secret = Data("super-secret-moodle-token".utf8)

        let sealed1 = try crypto.seal(plaintext: secret)
        let sealed2 = try crypto.seal(plaintext: secret)
        XCTAssertNotEqual(sealed1, sealed2)
        XCTAssertGreaterThan(sealed1.count, 28)

        XCTAssertEqual(try crypto.open(sealed: sealed1), secret)
        XCTAssertEqual(try crypto.open(sealed: sealed2), secret)

        var tampered = sealed1
        tampered[tampered.count - 1] ^= 0xFF
        XCTAssertThrowsError(try crypto.open(sealed: tampered))
        XCTAssertThrowsError(try crypto.open(sealed: Data(repeating: 0, count: 28)))
    }

    func testIosKeychainCryptoManagerRoundTripIfEntitled() throws {
        let testService = "io.github.kurosiko.yadori.test.\(UUID().uuidString)"
        let manager: IosKeychainCryptoManager
        do {
            manager = try IosKeychainCryptoManager(service: testService)
        } catch KeychainCryptoError.keychainFailure(let status) where status == errSecMissingEntitlement {
            throw XCTSkip("Keychain entitlement unavailable in unsigned test host")
        }

        let pub = manager.devicePublicKeySec1()
        XCTAssertEqual(pub.count, 65)
        XCTAssertEqual(pub.first, 0x04)

        let msg = Data("yadori-ios-keychain-roundtrip".utf8)
        let sig = try manager.sign(data: msg)
        let vk = try P256.Signing.PublicKey(x963Representation: pub)
        XCTAssertTrue(vk.isValidSignature(try P256.Signing.ECDSASignature(rawRepresentation: sig), for: msg))

        let sealed = try manager.seal(plaintext: msg)
        XCTAssertEqual(try manager.open(sealed: sealed), msg)
    }
}
