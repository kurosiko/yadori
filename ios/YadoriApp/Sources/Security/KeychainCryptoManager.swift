import CryptoKit
import Foundation
import Security

enum KeychainCryptoError: Error, LocalizedError {
    case keychainFailure(OSStatus)
    case invalidSealedData
    case sealFailed
    case invalidKeyData

    var errorDescription: String? {
        switch self {
        case .keychainFailure(let status):
            return "Keychain error (OSStatus \(status))"
        case .invalidSealedData:
            return "Sealed blob too short or malformed"
        case .sealFailed:
            return "AES-GCM encryption failed"
        case .invalidKeyData:
            return "Stored key data is invalid"
        }
    }
}

protocol KeychainCrypto: Sendable {
    func devicePublicKeySec1() -> Data
    func sign(data: Data) throws -> Data
    func seal(plaintext: Data) throws -> Data
    func open(sealed: Data) throws -> Data
}

/// iOS Secure Enclave / Keychain crypto provider matching `AndroidKeystoreManager`.
/// - `yadori_device_key`: Secure Enclave P-256 signing key (with Keychain P-256 fallback on Simulator).
///   Returns 65-byte uncompressed SEC1 (`0x04 || X || Y`) and 64-byte raw `r || s` ES256 signatures.
/// - `yadori_seal_key`: 256-bit `SymmetricKey` stored in Keychain (`ThisDeviceOnly`, non-synchronizable).
///   Seals using AES-256-GCM combined format (`12B nonce || ciphertext || 16B tag`).
final class IosKeychainCryptoManager: KeychainCrypto, @unchecked Sendable {
    static let service = "io.github.kurosiko.yadori.crypto"
    static let deviceKeyAccount = "yadori_device_key"
    static let deviceKeyKindAccount = "yadori_device_key_kind"
    static let sealKeyAccount = "yadori_seal_key"

    private let lock = NSLock()
    private let service: String
    private var deviceSigningKey: DeviceSigningKey
    private var sealKey: SymmetricKey

    private enum DeviceSigningKey {
        case secureEnclave(SecureEnclave.P256.Signing.PrivateKey)
        case software(P256.Signing.PrivateKey)

        var publicKeySec1: Data {
            switch self {
            case .secureEnclave(let key):
                return key.publicKey.x963Representation
            case .software(let key):
                return key.publicKey.x963Representation
            }
        }

        func sign(data: Data) throws -> Data {
            switch self {
            case .secureEnclave(let key):
                return try key.signature(for: data).rawRepresentation
            case .software(let key):
                return try key.signature(for: data).rawRepresentation
            }
        }
    }

    init(service: String = IosKeychainCryptoManager.service) throws {
        self.service = service
        self.deviceSigningKey = try Self.loadOrCreateDeviceKey(service: service)
        self.sealKey = try Self.loadOrCreateSealKey(service: service)
    }

    func devicePublicKeySec1() -> Data {
        lock.lock()
        defer { lock.unlock() }
        return deviceSigningKey.publicKeySec1
    }

    func sign(data: Data) throws -> Data {
        lock.lock()
        defer { lock.unlock() }
        return try deviceSigningKey.sign(data: data)
    }

    func seal(plaintext: Data) throws -> Data {
        lock.lock()
        let key = sealKey
        lock.unlock()
        let sealedBox = try AES.GCM.seal(plaintext, using: key)
        guard let combined = sealedBox.combined else {
            throw KeychainCryptoError.sealFailed
        }
        return combined
    }

    func open(sealed: Data) throws -> Data {
        // 12-byte GCM nonce + 16-byte authentication tag minimum
        guard sealed.count > 28 else {
            throw KeychainCryptoError.invalidSealedData
        }
        lock.lock()
        let key = sealKey
        lock.unlock()
        let sealedBox = try AES.GCM.SealedBox(combined: sealed)
        return try AES.GCM.open(sealedBox, using: key)
    }

    private static func loadOrCreateDeviceKey(service: String) throws -> DeviceSigningKey {
        if let existingData = try readKeychainData(service: service, account: deviceKeyAccount) {
            let kindData = try readKeychainData(service: service, account: deviceKeyKindAccount)
            let kind = kindData.flatMap { String(data: $0, encoding: .utf8) }
            if kind == "se" || (kind == nil && SecureEnclave.isAvailable) {
                if let seKey = try? SecureEnclave.P256.Signing.PrivateKey(dataRepresentation: existingData) {
                    return .secureEnclave(seKey)
                }
            }
            if let swKey = try? P256.Signing.PrivateKey(rawRepresentation: existingData) {
                return .software(swKey)
            }
            throw KeychainCryptoError.invalidKeyData
        }

        if SecureEnclave.isAvailable {
            if let seKey = try? SecureEnclave.P256.Signing.PrivateKey() {
                try saveKeychainData(seKey.dataRepresentation, service: service, account: deviceKeyAccount)
                try saveKeychainData(Data("se".utf8), service: service, account: deviceKeyKindAccount)
                return .secureEnclave(seKey)
            }
        }

        let swKey = P256.Signing.PrivateKey()
        try saveKeychainData(swKey.rawRepresentation, service: service, account: deviceKeyAccount)
        try saveKeychainData(Data("sw".utf8), service: service, account: deviceKeyKindAccount)
        return .software(swKey)
    }

    private static func loadOrCreateSealKey(service: String) throws -> SymmetricKey {
        if let existingData = try readKeychainData(service: service, account: sealKeyAccount) {
            guard existingData.count == 32 else {
                throw KeychainCryptoError.invalidKeyData
            }
            return SymmetricKey(data: existingData)
        }
        let key = SymmetricKey(size: .bits256)
        let raw = key.withUnsafeBytes { Data($0) }
        try saveKeychainData(raw, service: service, account: sealKeyAccount)
        return key
    }

    private static func baseQuery(service: String, account: String) -> [String: Any] {
        [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: account,
            kSecAttrSynchronizable as String: false,
        ]
    }

    private static func readKeychainData(service: String, account: String) throws -> Data? {
        var query = baseQuery(service: service, account: account)
        query[kSecReturnData as String] = true
        query[kSecMatchLimit as String] = kSecMatchLimitOne
        var item: CFTypeRef?
        let status = SecItemCopyMatching(query as CFDictionary, &item)
        if status == errSecItemNotFound {
            return nil
        }
        guard status == errSecSuccess else {
            throw KeychainCryptoError.keychainFailure(status)
        }
        guard let data = item as? Data else {
            throw KeychainCryptoError.invalidKeyData
        }
        return data
    }

    private static func saveKeychainData(_ data: Data, service: String, account: String) throws {
        let deleteQuery = baseQuery(service: service, account: account)
        SecItemDelete(deleteQuery as CFDictionary)

        var addQuery = deleteQuery
        addQuery[kSecValueData as String] = data
        addQuery[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
        let status = SecItemAdd(addQuery as CFDictionary, nil)
        guard status == errSecSuccess else {
            throw KeychainCryptoError.keychainFailure(status)
        }
    }
}

/// Deterministic in-memory crypto implementation for unit tests and Simulator tests without Keychain entitlements.
final class InMemoryKeychainCrypto: KeychainCrypto, @unchecked Sendable {
    private let signingKey = P256.Signing.PrivateKey()
    private let sealKey = SymmetricKey(size: .bits256)

    func devicePublicKeySec1() -> Data {
        signingKey.publicKey.x963Representation
    }

    func sign(data: Data) throws -> Data {
        try signingKey.signature(for: data).rawRepresentation
    }

    func seal(plaintext: Data) throws -> Data {
        let box = try AES.GCM.seal(plaintext, using: sealKey)
        guard let combined = box.combined else {
            throw KeychainCryptoError.sealFailed
        }
        return combined
    }

    func open(sealed: Data) throws -> Data {
        guard sealed.count > 28 else {
            throw KeychainCryptoError.invalidSealedData
        }
        let box = try AES.GCM.SealedBox(combined: sealed)
        return try AES.GCM.open(box, using: sealKey)
    }
}
