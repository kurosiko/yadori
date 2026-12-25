import Foundation

/// Zero-dependency pure-Swift JSON AST, parser, and serializer (parity with `SimpleJson.kt`).
enum JsonValue: Equatable, Sendable {
    case obj([String: JsonValue])
    case arr([JsonValue])
    case str(String)
    case num(raw: String, value: Double)
    case bool(Bool)
    case null

    var isIntegerLiteral: Bool {
        if case .num(let raw, _) = self {
            return !raw.contains(".") && !raw.contains("e") && !raw.contains("E")
        }
        return false
    }
}

enum SimpleJsonError: Error, LocalizedError {
    case invalid(String)

    var errorDescription: String? {
        switch self {
        case .invalid(let msg): return msg
        }
    }
}

enum SimpleJson {
    static func parse(_ input: String) -> Result<JsonValue, Error> {
        do {
            var parser = Parser(input)
            let value = try parser.parseValue()
            parser.skipWhitespace()
            guard parser.isAtEnd else {
                throw SimpleJsonError.invalid("Unexpected trailing character at index \(parser.index)")
            }
            return .success(value)
        } catch {
            return .failure(error)
        }
    }

    static func stringify(_ value: JsonValue) -> String {
        var out = ""
        writeValue(value, into: &out)
        return out
    }

    private static func writeValue(_ value: JsonValue, into out: inout String) {
        switch value {
        case .obj(let dict):
            out.append("{")
            var first = true
            for key in dict.keys.sorted() {
                guard let val = dict[key] else { continue }
                if !first { out.append(",") }
                first = false
                writeString(key, into: &out)
                out.append(":")
                writeValue(val, into: &out)
            }
            out.append("}")
        case .arr(let items):
            out.append("[")
            for (idx, item) in items.enumerated() {
                if idx > 0 { out.append(",") }
                writeValue(item, into: &out)
            }
            out.append("]")
        case .str(let s):
            writeString(s, into: &out)
        case .num(let raw, _):
            out.append(raw)
        case .bool(let b):
            out.append(b ? "true" : "false")
        case .null:
            out.append("null")
        }
    }

    private static func writeString(_ value: String, into out: inout String) {
        out.append("\"")
        for scalar in value.unicodeScalars {
            switch scalar.value {
            case 0x22: out.append("\\\"")
            case 0x5C: out.append("\\\\")
            case 0x08: out.append("\\b")
            case 0x0C: out.append("\\f")
            case 0x0A: out.append("\\n")
            case 0x0D: out.append("\\r")
            case 0x09: out.append("\\t")
            case 0x00..<0x20:
                out.append(String(format: "\\u%04x", scalar.value))
            default:
                out.unicodeScalars.append(scalar)
            }
        }
        out.append("\"")
    }

    private struct Parser {
        private let scalars: [Unicode.Scalar]
        var index: Int = 0

        init(_ src: String) {
            self.scalars = Array(src.unicodeScalars)
        }

        var isAtEnd: Bool { index >= scalars.count }

        mutating func skipWhitespace() {
            while index < scalars.count {
                switch scalars[index].value {
                case 0x20, 0x09, 0x0D, 0x0A:
                    index += 1
                default:
                    return
                }
            }
        }

        mutating func parseValue() throws -> JsonValue {
            skipWhitespace()
            guard !isAtEnd else {
                throw SimpleJsonError.invalid("Unexpected end of JSON input")
            }
            switch scalars[index] {
            case "{": return try parseObject()
            case "[": return try parseArray()
            case "\"": return .str(try parseString())
            case "t": return try parseLiteral("true", result: .bool(true))
            case "f": return try parseLiteral("false", result: .bool(false))
            case "n": return try parseLiteral("null", result: .null)
            case "-", "0"..."9": return try parseNumber()
            default:
                throw SimpleJsonError.invalid("Unexpected character '\(scalars[index])' at index \(index)")
            }
        }

        private mutating func parseObject() throws -> JsonValue {
            try expect("{")
            skipWhitespace()
            var map: [String: JsonValue] = [:]
            if peek("}") {
                index += 1
                return .obj(map)
            }
            while true {
                skipWhitespace()
                guard peek("\"") else {
                    throw SimpleJsonError.invalid("Expected string key at index \(index)")
                }
                let key = try parseString()
                skipWhitespace()
                try expect(":")
                let value = try parseValue()
                map[key] = value
                skipWhitespace()
                if peek("}") {
                    index += 1
                    return .obj(map)
                }
                try expect(",")
            }
        }

        private mutating func parseArray() throws -> JsonValue {
            try expect("[")
            skipWhitespace()
            var list: [JsonValue] = []
            if peek("]") {
                index += 1
                return .arr(list)
            }
            while true {
                list.append(try parseValue())
                skipWhitespace()
                if peek("]") {
                    index += 1
                    return .arr(list)
                }
                try expect(",")
            }
        }

        private mutating func parseString() throws -> String {
            try expect("\"")
            var out = ""
            while index < scalars.count {
                let s = scalars[index]
                index += 1
                if s == "\"" {
                    return out
                } else if s == "\\" {
                    guard index < scalars.count else {
                        throw SimpleJsonError.invalid("Unterminated escape sequence")
                    }
                    let esc = scalars[index]
                    index += 1
                    switch esc {
                    case "\"": out.append("\"")
                    case "\\": out.append("\\")
                    case "/": out.append("/")
                    case "b": out.unicodeScalars.append(Unicode.Scalar(0x08)!)
                    case "f": out.unicodeScalars.append(Unicode.Scalar(0x0C)!)
                    case "n": out.append("\n")
                    case "r": out.append("\r")
                    case "t": out.append("\t")
                    case "u":
                        let code = try readHex4()
                        if (0xD800...0xDBFF).contains(code) {
                            // High surrogate: expect \uXXXX low surrogate
                            guard index + 2 <= scalars.count,
                                  scalars[index] == "\\",
                                  scalars[index + 1] == "u" else {
                                throw SimpleJsonError.invalid("Unpaired UTF-16 high surrogate")
                            }
                            index += 2
                            let low = try readHex4()
                            guard (0xDC00...0xDFFF).contains(low) else {
                                throw SimpleJsonError.invalid("Invalid UTF-16 low surrogate")
                            }
                            let combined = 0x10000 + ((code - 0xD800) << 10) + (low - 0xDC00)
                            guard let scalar = Unicode.Scalar(combined) else {
                                throw SimpleJsonError.invalid("Invalid unicode scalar")
                            }
                            out.unicodeScalars.append(scalar)
                        } else if let scalar = Unicode.Scalar(code) {
                            out.unicodeScalars.append(scalar)
                        } else {
                            throw SimpleJsonError.invalid("Invalid unicode escape")
                        }
                    default:
                        throw SimpleJsonError.invalid("Invalid escape '\\\(esc)'")
                    }
                } else {
                    if s.value < 0x20 {
                        throw SimpleJsonError.invalid("Unescaped control character in string at index \(index - 1)")
                    }
                    out.unicodeScalars.append(s)
                }
            }
            throw SimpleJsonError.invalid("Unterminated JSON string")
        }

        private mutating func readHex4() throws -> UInt32 {
            guard index + 4 <= scalars.count else {
                throw SimpleJsonError.invalid("Incomplete unicode escape at index \(index)")
            }
            var hex = ""
            for i in 0..<4 {
                hex.unicodeScalars.append(scalars[index + i])
            }
            index += 4
            guard let code = UInt32(hex, radix: 16) else {
                throw SimpleJsonError.invalid("Invalid unicode escape '\\u\(hex)'")
            }
            return code
        }

        private mutating func parseLiteral(_ literal: String, result: JsonValue) throws -> JsonValue {
            let litScalars = Array(literal.unicodeScalars)
            guard index + litScalars.count <= scalars.count else {
                throw SimpleJsonError.invalid("Expected '\(literal)' at index \(index)")
            }
            for i in 0..<litScalars.count where scalars[index + i] != litScalars[i] {
                throw SimpleJsonError.invalid("Expected '\(literal)' at index \(index)")
            }
            index += litScalars.count
            return result
        }

        private mutating func parseNumber() throws -> JsonValue {
            let start = index
            if peek("-") { index += 1 }
            guard !isAtEnd else {
                throw SimpleJsonError.invalid("Incomplete number at index \(index)")
            }
            if peek("0") {
                index += 1
            } else if isDigit(scalars[index]) {
                while !isAtEnd && isDigit(scalars[index]) { index += 1 }
            } else {
                throw SimpleJsonError.invalid("Invalid number at index \(index)")
            }
            if !isAtEnd && peek(".") {
                index += 1
                guard !isAtEnd && isDigit(scalars[index]) else {
                    throw SimpleJsonError.invalid("Invalid fractional number at index \(index)")
                }
                while !isAtEnd && isDigit(scalars[index]) { index += 1 }
            }
            if !isAtEnd && (peek("e") || peek("E")) {
                index += 1
                if !isAtEnd && (peek("+") || peek("-")) { index += 1 }
                guard !isAtEnd && isDigit(scalars[index]) else {
                    throw SimpleJsonError.invalid("Invalid exponent at index \(index)")
                }
                while !isAtEnd && isDigit(scalars[index]) { index += 1 }
            }
            var raw = ""
            for i in start..<index {
                raw.unicodeScalars.append(scalars[i])
            }
            guard let parsed = Double(raw) else {
                throw SimpleJsonError.invalid("Invalid number '\(raw)'")
            }
            return .num(raw: raw, value: parsed)
        }

        private func isDigit(_ s: Unicode.Scalar) -> Bool {
            s.value >= 0x30 && s.value <= 0x39
        }

        private func peek(_ ch: Unicode.Scalar) -> Bool {
            index < scalars.count && scalars[index] == ch
        }

        private mutating func expect(_ ch: Unicode.Scalar) throws {
            guard index < scalars.count && scalars[index] == ch else {
                throw SimpleJsonError.invalid("Expected '\(ch)' at index \(index)")
            }
            index += 1
        }
    }
}
