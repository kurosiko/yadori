package io.github.kurosiko.yadori.core

import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

data class DebugLogEntry(
    val id: Long,
    val timestampMs: Long,
    val tag: String,
    val level: String,
    val message: String,
)

/**
 * Thread-safe in-memory ring buffer for debug-only diagnostics (§4.2).
 * Security invariant: callers must never pass secrets, tokens, grant JWS, or tool arguments.
 */
class DebugLogBuffer(
    private val maxEntries: Int = MAX_ENTRIES,
    private val clock: () -> Long = System::currentTimeMillis,
) {
    init {
        require(maxEntries > 0) { "maxEntries must be positive" }
    }

    private val lock = Any()
    private val buffer = ArrayDeque<DebugLogEntry>()
    private var nextId = 1L

    private val _entries = MutableStateFlow<List<DebugLogEntry>>(emptyList())
    val entries: StateFlow<List<DebugLogEntry>> = _entries.asStateFlow()

    fun append(tag: String, level: String, message: String) {
        val safeMessage = if (message.length > MAX_MESSAGE_CHARS) {
            message.take(MAX_MESSAGE_CHARS) + "..."
        } else {
            message
        }
        val snapshot = synchronized(lock) {
            buffer.addLast(
                DebugLogEntry(
                    id = nextId++,
                    timestampMs = clock(),
                    tag = tag,
                    level = level,
                    message = safeMessage,
                ),
            )
            while (buffer.size > maxEntries) {
                buffer.removeFirst()
            }
            buffer.toList()
        }
        _entries.value = snapshot
    }

    fun clear() {
        synchronized(lock) {
            buffer.clear()
        }
        _entries.value = emptyList()
    }

    companion object {
        const val MAX_ENTRIES = 2_000
        private const val MAX_MESSAGE_CHARS = 1_024
    }
}
