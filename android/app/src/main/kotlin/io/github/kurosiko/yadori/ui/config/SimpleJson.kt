package io.github.kurosiko.yadori.ui.config

/**
 * Zero-dependency pure-Kotlin JSON AST, parser, and serializer.
 * Avoids `org.json` Android stubs in JVM unit tests (`unitTests.isReturnDefaultValues = true`).
 */
sealed interface JsonValue {
    data class Obj(val entries: Map<String, JsonValue>) : JsonValue
    data class Arr(val items: List<JsonValue>) : JsonValue
    data class Str(val value: String) : JsonValue
    data class Num(val raw: String, val value: Double) : JsonValue {
        val isIntegerLiteral: Boolean
            get() = !raw.contains('.') && !raw.contains('e') && !raw.contains('E')
    }
    data class Bool(val value: Boolean) : JsonValue
    data object Null : JsonValue
}

object SimpleJson {
    fun parse(input: String): Result<JsonValue> = runCatching {
        val parser = Parser(input)
        val value = parser.parseValue()
        parser.skipWhitespace()
        if (!parser.isAtEnd()) {
            throw IllegalArgumentException("Unexpected trailing character at index ${parser.index}")
        }
        value
    }

    fun stringify(value: JsonValue): String {
        val sb = StringBuilder()
        writeValue(value, sb)
        return sb.toString()
    }

    private fun writeValue(value: JsonValue, sb: StringBuilder) {
        when (value) {
            is JsonValue.Obj -> {
                sb.append('{')
                var first = true
                for ((k, v) in value.entries) {
                    if (!first) sb.append(',')
                    first = false
                    writeString(k, sb)
                    sb.append(':')
                    writeValue(v, sb)
                }
                sb.append('}')
            }
            is JsonValue.Arr -> {
                sb.append('[')
                value.items.forEachIndexed { idx, item ->
                    if (idx > 0) sb.append(',')
                    writeValue(item, sb)
                }
                sb.append(']')
            }
            is JsonValue.Str -> writeString(value.value, sb)
            is JsonValue.Num -> sb.append(value.raw)
            is JsonValue.Bool -> sb.append(if (value.value) "true" else "false")
            JsonValue.Null -> sb.append("null")
        }
    }

    private fun writeString(value: String, sb: StringBuilder) {
        sb.append('"')
        for (ch in value) {
            when (ch) {
                '"' -> sb.append("\\\"")
                '\\' -> sb.append("\\\\")
                '\b' -> sb.append("\\b")
                '\u000C' -> sb.append("\\f")
                '\n' -> sb.append("\\n")
                '\r' -> sb.append("\\r")
                '\t' -> sb.append("\\t")
                else -> {
                    if (ch.code < 0x20) {
                        sb.append("\\u")
                        sb.append(ch.code.toString(16).padStart(4, '0'))
                    } else {
                        sb.append(ch)
                    }
                }
            }
        }
        sb.append('"')
    }

    private class Parser(private val src: String) {
        var index: Int = 0
            private set

        fun isAtEnd(): Boolean = index >= src.length

        fun skipWhitespace() {
            while (index < src.length) {
                when (src[index]) {
                    ' ', '\t', '\r', '\n' -> index++
                    else -> return
                }
            }
        }

        fun parseValue(): JsonValue {
            skipWhitespace()
            if (isAtEnd()) throw IllegalArgumentException("Unexpected end of JSON input")
            return when (src[index]) {
                '{' -> parseObject()
                '[' -> parseArray()
                '"' -> JsonValue.Str(parseString())
                't' -> parseLiteral("true", JsonValue.Bool(true))
                'f' -> parseLiteral("false", JsonValue.Bool(false))
                'n' -> parseLiteral("null", JsonValue.Null)
                '-', in '0'..'9' -> parseNumber()
                else -> throw IllegalArgumentException("Unexpected character '${src[index]}' at index $index")
            }
        }

        private fun parseObject(): JsonValue.Obj {
            expect('{')
            skipWhitespace()
            val map = LinkedHashMap<String, JsonValue>()
            if (peek('}')) {
                index++
                return JsonValue.Obj(map)
            }
            while (true) {
                skipWhitespace()
                if (!peek('"')) throw IllegalArgumentException("Expected string key at index $index")
                val key = parseString()
                skipWhitespace()
                expect(':')
                val value = parseValue()
                map[key] = value
                skipWhitespace()
                if (peek('}')) {
                    index++
                    return JsonValue.Obj(map)
                }
                expect(',')
            }
        }

        private fun parseArray(): JsonValue.Arr {
            expect('[')
            skipWhitespace()
            val list = ArrayList<JsonValue>()
            if (peek(']')) {
                index++
                return JsonValue.Arr(list)
            }
            while (true) {
                list.add(parseValue())
                skipWhitespace()
                if (peek(']')) {
                    index++
                    return JsonValue.Arr(list)
                }
                expect(',')
            }
        }

        private fun parseString(): String {
            expect('"')
            val sb = StringBuilder()
            while (index < src.length) {
                val ch = src[index++]
                when (ch) {
                    '"' -> return sb.toString()
                    '\\' -> {
                        if (index >= src.length) throw IllegalArgumentException("Unterminated escape sequence")
                        val esc = src[index++]
                        when (esc) {
                            '"' -> sb.append('"')
                            '\\' -> sb.append('\\')
                            '/' -> sb.append('/')
                            'b' -> sb.append('\b')
                            'f' -> sb.append('\u000C')
                            'n' -> sb.append('\n')
                            'r' -> sb.append('\r')
                            't' -> sb.append('\t')
                            'u' -> {
                                if (index + 4 > src.length) {
                                    throw IllegalArgumentException("Incomplete unicode escape at index $index")
                                }
                                val hex = src.substring(index, index + 4)
                                index += 4
                                val code = hex.toIntOrNull(16)
                                    ?: throw IllegalArgumentException("Invalid unicode escape '\\u$hex'")
                                sb.append(code.toChar())
                            }
                            else -> throw IllegalArgumentException("Invalid escape '\\$esc'")
                        }
                    }
                    else -> {
                        if (ch.code < 0x20) {
                            throw IllegalArgumentException("Unescaped control character in string at index ${index - 1}")
                        }
                        sb.append(ch)
                    }
                }
            }
            throw IllegalArgumentException("Unterminated JSON string")
        }

        private fun parseLiteral(literal: String, result: JsonValue): JsonValue {
            if (!src.startsWith(literal, startIndex = index)) {
                throw IllegalArgumentException("Expected '$literal' at index $index")
            }
            index += literal.length
            return result
        }

        private fun parseNumber(): JsonValue.Num {
            val start = index
            if (peek('-')) index++
            if (isAtEnd()) throw IllegalArgumentException("Incomplete number at index $index")
            if (peek('0')) {
                index++
            } else if (src[index] in '1'..'9') {
                while (!isAtEnd() && src[index] in '0'..'9') index++
            } else {
                throw IllegalArgumentException("Invalid number at index $index")
            }
            if (!isAtEnd() && peek('.')) {
                index++
                if (isAtEnd() || src[index] !in '0'..'9') {
                    throw IllegalArgumentException("Invalid fractional number at index $index")
                }
                while (!isAtEnd() && src[index] in '0'..'9') index++
            }
            if (!isAtEnd() && (peek('e') || peek('E'))) {
                index++
                if (!isAtEnd() && (peek('+') || peek('-'))) index++
                if (isAtEnd() || src[index] !in '0'..'9') {
                    throw IllegalArgumentException("Invalid exponent at index $index")
                }
                while (!isAtEnd() && src[index] in '0'..'9') index++
            }
            val raw = src.substring(start, index)
            val parsed = raw.toDoubleOrNull()
                ?: throw IllegalArgumentException("Invalid number '$raw'")
            return JsonValue.Num(raw = raw, value = parsed)
        }

        private fun peek(ch: Char): Boolean = index < src.length && src[index] == ch

        private fun expect(ch: Char) {
            if (index >= src.length || src[index] != ch) {
                throw IllegalArgumentException("Expected '$ch' at index $index")
            }
            index++
        }
    }
}
