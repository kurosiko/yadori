import Foundation

/// App preference storage with URL validation matching Android `AppPreferences`.
final class AppPreferences: @unchecked Sendable {
    static let fallbackRelayURL = "https://yadori.kurosiko.com"

    private let defaults: UserDefaults
    let defaultRelayUrl: String

    init(
        defaults: UserDefaults = .standard,
        defaultRelayUrl: String? = nil
    ) {
        self.defaults = defaults
        let infoUrl = Bundle.main.object(forInfoDictionaryKey: "YadoriDefaultRelayURL") as? String
        let resolved = defaultRelayUrl ?? infoUrl ?? Self.fallbackRelayURL
        self.defaultRelayUrl = Self.normalizeRelayUrl(resolved)
    }

    var relayUrl: String {
        get {
            guard let stored = defaults.string(forKey: Self.keyRelayUrl) else {
                return defaultRelayUrl
            }
            return stored
        }
        set {
            defaults.set(Self.normalizeRelayUrl(newValue), forKey: Self.keyRelayUrl)
        }
    }

    var hasCustomRelayUrl: Bool {
        defaults.object(forKey: Self.keyRelayUrl) != nil
    }

    func resetRelayUrlToDefault() {
        defaults.removeObject(forKey: Self.keyRelayUrl)
    }

    var recordFrames: Bool {
        get { defaults.bool(forKey: Self.keyRecordFrames) }
        set { defaults.set(newValue, forKey: Self.keyRecordFrames) }
    }

    var apnsToken: String? {
        get { defaults.string(forKey: Self.keyApnsToken) }
        set {
            if let value = newValue, !value.isEmpty {
                defaults.set(value, forKey: Self.keyApnsToken)
            } else {
                defaults.removeObject(forKey: Self.keyApnsToken)
            }
        }
    }

    var apnsSandbox: Bool {
        get {
            if defaults.object(forKey: Self.keyApnsSandbox) == nil {
                #if DEBUG
                return true
                #else
                return false
                #endif
            }
            return defaults.bool(forKey: Self.keyApnsSandbox)
        }
        set { defaults.set(newValue, forKey: Self.keyApnsSandbox) }
    }

    var keepScreenAwake: Bool {
        get { defaults.bool(forKey: Self.keyKeepScreenAwake) }
        set { defaults.set(newValue, forKey: Self.keyKeepScreenAwake) }
    }

    var autoConnectOnLaunch: Bool {
        get {
            if defaults.object(forKey: Self.keyAutoConnectOnLaunch) == nil {
                return true
            }
            return defaults.bool(forKey: Self.keyAutoConnectOnLaunch)
        }
        set { defaults.set(newValue, forKey: Self.keyAutoConnectOnLaunch) }
    }

    var requireBiometricsForConsent: Bool {
        get { defaults.bool(forKey: Self.keyRequireBiometricsForConsent) }
        set { defaults.set(newValue, forKey: Self.keyRequireBiometricsForConsent) }
    }

    static func normalizeRelayUrl(_ raw: String) -> String {
        var trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        while trimmed.hasSuffix("/") {
            trimmed.removeLast()
        }
        return trimmed
    }

    static func isValidRelayUrl(_ raw: String) -> Bool {
        let normalized = normalizeRelayUrl(raw)
        if normalized.isEmpty {
            return false
        }
        if normalized.rangeOfCharacter(from: .whitespacesAndNewlines) != nil {
            return false
        }
        guard let components = URLComponents(string: normalized),
              let scheme = components.scheme?.lowercased(),
              let host = components.host?.lowercased(),
              !host.isEmpty else {
            return false
        }
        if components.user != nil || components.password != nil {
            return false
        }
        if components.query != nil || components.fragment != nil {
            return false
        }
        // Reject dangling '?' or '#' that URLComponents leaves as empty strings.
        if normalized.contains("?") || normalized.contains("#") {
            return false
        }
        switch scheme {
        case "https":
            return true
        case "http":
            return host == "127.0.0.1" || host == "localhost" || host == "::1" || host == "[::1]"
        default:
            return false
        }
    }

    private static let keyRelayUrl = "relay_url"
    private static let keyRecordFrames = "record_frames"
    private static let keyApnsToken = "apns_token"
    private static let keyApnsSandbox = "apns_sandbox"
    private static let keyKeepScreenAwake = "keep_screen_awake"
    private static let keyAutoConnectOnLaunch = "auto_connect_on_launch"
    private static let keyRequireBiometricsForConsent = "require_biometrics_for_consent"
}
