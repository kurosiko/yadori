import Foundation

struct DebugLogEntry: Identifiable, Equatable, Sendable {
    let id: Int64
    let timestampMs: Int64
    let tag: String
    let level: String
    let message: String
}

/// Thread-safe in-memory ring buffer for debug diagnostics (parity with `DebugLogBuffer.kt`).
/// Security invariant: callers must never pass secrets, tokens, grant JWS, or tool arguments.
final class DebugLogBuffer: @unchecked Sendable {
    static let maxEntries = 2_000
    static let maxMessageChars = 1_024

    private let lock = NSLock()
    private let limit: Int
    private let clock: () -> Int64
    private var buffer: [DebugLogEntry] = []
    private var nextId: Int64 = 1
    private var observers: [UUID: ([DebugLogEntry]) -> Void] = [:]

    init(
        maxEntries: Int = DebugLogBuffer.maxEntries,
        clock: @escaping () -> Int64 = { Int64(Date().timeIntervalSince1970 * 1000) }
    ) {
        precondition(maxEntries > 0, "maxEntries must be positive")
        self.limit = maxEntries
        self.clock = clock
    }

    var entries: [DebugLogEntry] {
        lock.lock()
        defer { lock.unlock() }
        return buffer
    }

    @discardableResult
    func addObserver(_ handler: @escaping ([DebugLogEntry]) -> Void) -> UUID {
        let token = UUID()
        lock.lock()
        observers[token] = handler
        let snapshot = buffer
        lock.unlock()
        handler(snapshot)
        return token
    }

    func removeObserver(_ token: UUID) {
        lock.lock()
        observers.removeValue(forKey: token)
        lock.unlock()
    }

    func append(tag: String, level: String, message: String) {
        let safeMessage: String
        if message.count > Self.maxMessageChars {
            safeMessage = String(message.prefix(Self.maxMessageChars)) + "..."
        } else {
            safeMessage = message
        }

        let entry = DebugLogEntry(
            id: 0,
            timestampMs: clock(),
            tag: tag,
            level: level,
            message: safeMessage
        )

        lock.lock()
        let assigned = DebugLogEntry(
            id: nextId,
            timestampMs: entry.timestampMs,
            tag: entry.tag,
            level: entry.level,
            message: entry.message
        )
        nextId += 1
        buffer.append(assigned)
        if buffer.count > limit {
            buffer.removeFirst(buffer.count - limit)
        }
        let snapshot = buffer
        let currentObservers = Array(observers.values)
        lock.unlock()

        for observer in currentObservers {
            observer(snapshot)
        }
    }

    func clear() {
        lock.lock()
        buffer.removeAll(keepingCapacity: false)
        let currentObservers = Array(observers.values)
        lock.unlock()

        for observer in currentObservers {
            observer([])
        }
    }
}
