import Foundation

enum ConfigFieldKind: Equatable, Sendable {
    case text(format: String?)
    case integer
    case number
    case booleanToggle
    case enumChoice(options: [JsonValue])
}

struct ConfigFieldSpec: Identifiable, Equatable, Sendable {
    /// Dot-separated path: `base_url` or `auth.issuer`.
    let path: String
    let key: String
    let groupKey: String?
    let groupTitle: String?
    let groupRequired: Bool
    let title: String
    let description: String?
    let required: Bool
    let kind: ConfigFieldKind

    var id: String { path }
}

struct ConfigValidationError: Error, LocalizedError {
    let message: String
    var errorDescription: String? { message }
}

struct ConfigFormModel: Equatable, Sendable {
    let fields: [ConfigFieldSpec]
    let requiredGroups: Set<String>
    let initialValues: [String: String]

    var isEmpty: Bool { fields.isEmpty }

    /// Validates field values against §7.1 `config_schema` rules and serializes to JSON.
    func validateAndSerialize(_ values: [String: String]) -> Result<String, Error> {
        if fields.isEmpty {
            return .success("{}")
        }
        var errors: [String] = []
        var topLevel: [String: JsonValue] = [:]
        var nested: [String: [String: JsonValue]] = [:]

        for field in fields {
            let raw = (values[field.path] ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
            if raw.isEmpty {
                if field.groupKey == nil && field.required {
                    errors.append("Missing required field '\(field.title)'")
                }
                continue
            }
            guard let parsed = parseFieldValue(field, raw: raw, errors: &errors) else {
                continue
            }
            if let groupKey = field.groupKey {
                var childMap = nested[groupKey] ?? [:]
                childMap[field.key] = parsed
                nested[groupKey] = childMap
            } else {
                topLevel[field.key] = parsed
            }
        }

        var groupKeys: [String] = []
        for field in fields {
            if let g = field.groupKey, !groupKeys.contains(g) {
                groupKeys.append(g)
            }
        }
        for groupKey in groupKeys {
            let groupFields = fields.filter { $0.groupKey == groupKey }
            guard let childMap = nested[groupKey], !childMap.isEmpty else {
                if requiredGroups.contains(groupKey) {
                    let label = groupFields.first?.groupTitle ?? groupKey
                    errors.append("Missing required section '\(label)'")
                }
                continue
            }
            for field in groupFields where field.required && childMap[field.key] == nil {
                errors.append("Missing required field '\(field.title)'")
            }
            topLevel[groupKey] = .obj(childMap)
        }

        if !errors.isEmpty {
            return .failure(ConfigValidationError(message: errors.joined(separator: "\n")))
        }
        return .success(SimpleJson.stringify(.obj(topLevel)))
    }

    private func parseFieldValue(
        _ field: ConfigFieldSpec,
        raw: String,
        errors: inout [String]
    ) -> JsonValue? {
        switch field.kind {
        case .enumChoice(let options):
            guard let matched = options.first(where: { enumOptionKey($0) == raw }) else {
                errors.append("Field '\(field.title)' must match an allowed option")
                return nil
            }
            return matched
        case .text(let format):
            switch format {
            case "uri":
                if !isValidHttpUri(raw) {
                    errors.append("Field '\(field.title)' must be an http(s) URI")
                    return nil
                }
            case "email":
                if !isValidEmail(raw) {
                    errors.append("Field '\(field.title)' must be a valid email")
                    return nil
                }
            default:
                break
            }
            return .str(raw)
        case .integer:
            guard let asInt = Int64(raw) else {
                errors.append("Field '\(field.title)' must be an integer")
                return nil
            }
            return .num(raw: String(asInt), value: Double(asInt))
        case .number:
            if case .success(let value) = SimpleJson.parse(raw),
               case .num = value {
                return value
            }
            errors.append("Field '\(field.title)' must be a number")
            return nil
        case .booleanToggle:
            switch raw.lowercased() {
            case "true": return .bool(true)
            case "false": return .bool(false)
            default:
                errors.append("Field '\(field.title)' must be true or false")
                return nil
            }
        }
    }
}

enum ConfigSchemaParser {
    static func parse(schemaJson: String?, currentConfigJson: String) -> Result<ConfigFormModel, Error> {
        guard let schemaJson, !schemaJson.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else {
            return .success(ConfigFormModel(fields: [], requiredGroups: [], initialValues: [:]))
        }
        let schemaVal: JsonValue
        switch SimpleJson.parse(schemaJson) {
        case .success(let v): schemaVal = v
        case .failure(let err): return .failure(err)
        }
        guard case .obj(let schemaObj) = schemaVal else {
            return .failure(ConfigValidationError(message: "config_schema must be a JSON object"))
        }
        guard case .obj(let propsObj)? = schemaObj["properties"] else {
            return .failure(ConfigValidationError(message: "config_schema missing properties object"))
        }
        let requiredTop = extractRequired(schemaObj)

        var currentObj: [String: JsonValue] = [:]
        if !currentConfigJson.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
           case .success(.obj(let parsed)) = SimpleJson.parse(currentConfigJson) {
            currentObj = parsed
        }

        var fields: [ConfigFieldSpec] = []
        var requiredGroups: Set<String> = []
        var initialValues: [String: String] = [:]

        for key in propsObj.keys.sorted() {
            guard case .obj(let propObj)? = propsObj[key] else { continue }
            let isRequired = requiredTop.contains(key)
            let title: String
            if case .str(let t)? = propObj["title"] {
                title = t
            } else {
                title = key
            }
            let description: String?
            if case .str(let d)? = propObj["description"] {
                description = d
            } else {
                description = nil
            }
            let typeStr: String?
            if case .str(let t)? = propObj["type"] {
                typeStr = t
            } else {
                typeStr = nil
            }

            if typeStr == "object" && propObj["enum"] == nil {
                guard case .obj(let childProps)? = propObj["properties"] else { continue }
                let childRequired = extractRequired(propObj)
                if isRequired {
                    requiredGroups.insert(key)
                }
                let nestedCurrent: [String: JsonValue]
                if case .obj(let n)? = currentObj[key] {
                    nestedCurrent = n
                } else {
                    nestedCurrent = [:]
                }
                for childKey in childProps.keys.sorted() {
                    guard case .obj(let childObj)? = childProps[childKey],
                          let kind = parseFieldKind(childObj) else {
                        continue
                    }
                    let path = "\(key).\(childKey)"
                    let childTitle: String
                    if case .str(let t)? = childObj["title"] {
                        childTitle = t
                    } else {
                        childTitle = childKey
                    }
                    let childDesc: String?
                    if case .str(let d)? = childObj["description"] {
                        childDesc = d
                    } else {
                        childDesc = nil
                    }
                    fields.append(
                        ConfigFieldSpec(
                            path: path,
                            key: childKey,
                            groupKey: key,
                            groupTitle: title,
                            groupRequired: isRequired,
                            title: childTitle,
                            description: childDesc,
                            required: childRequired.contains(childKey),
                            kind: kind
                        )
                    )
                    if let existing = nestedCurrent[childKey] {
                        initialValues[path] = jsonValueToFormString(existing, kind: kind)
                    }
                }
            } else {
                guard let kind = parseFieldKind(propObj) else { continue }
                fields.append(
                    ConfigFieldSpec(
                        path: key,
                        key: key,
                        groupKey: nil,
                        groupTitle: nil,
                        groupRequired: false,
                        title: title,
                        description: description,
                        required: isRequired,
                        kind: kind
                    )
                )
                if let existing = currentObj[key] {
                    initialValues[key] = jsonValueToFormString(existing, kind: kind)
                }
            }
        }

        return .success(
            ConfigFormModel(
                fields: fields,
                requiredGroups: requiredGroups,
                initialValues: initialValues
            )
        )
    }

    private static func extractRequired(_ obj: [String: JsonValue]) -> Set<String> {
        guard case .arr(let items)? = obj["required"] else { return [] }
        return Set(items.compactMap { item in
            if case .str(let s) = item { return s }
            return nil
        })
    }

    private static func parseFieldKind(_ obj: [String: JsonValue]) -> ConfigFieldKind? {
        if case .arr(let enumItems)? = obj["enum"] {
            return .enumChoice(options: enumItems)
        }
        guard case .str(let typeStr)? = obj["type"] else { return nil }
        switch typeStr {
        case "string":
            if case .str(let fmt)? = obj["format"] {
                return .text(format: fmt)
            }
            return .text(format: nil)
        case "integer":
            return .integer
        case "number":
            return .number
        case "boolean":
            return .booleanToggle
        default:
            return nil
        }
    }

    private static func jsonValueToFormString(_ value: JsonValue, kind: ConfigFieldKind) -> String {
        if case .enumChoice = kind {
            return enumOptionKey(value)
        }
        switch value {
        case .str(let s): return s
        case .num(let raw, _): return raw
        case .bool(let b): return b ? "true" : "false"
        default: return ""
        }
    }
}

func enumOptionKey(_ value: JsonValue) -> String {
    switch value {
    case .str(let s): return s
    case .num(let raw, _): return raw
    case .bool(let b): return b ? "true" : "false"
    case .null: return "null"
    default: return SimpleJson.stringify(value)
    }
}

func isValidHttpUri(_ value: String) -> Bool {
    let rest: Substring
    if value.hasPrefix("https://") {
        rest = value.dropFirst("https://".count)
    } else if value.hasPrefix("http://") {
        rest = value.dropFirst("http://".count)
    } else {
        return false
    }
    if value.rangeOfCharacter(from: .whitespacesAndNewlines) != nil {
        return false
    }
    let authority = rest.split(omittingEmptySubsequences: false, whereSeparator: { $0 == "/" || $0 == "?" || $0 == "#" }).first ?? ""
    return !authority.isEmpty
}

func isValidEmail(_ value: String) -> Bool {
    if value.rangeOfCharacter(from: .whitespacesAndNewlines) != nil {
        return false
    }
    let parts = value.split(separator: "@", omittingEmptySubsequences: false)
    guard parts.count == 2 else { return false }
    let local = parts[0]
    let domain = parts[1]
    return !local.isEmpty && !domain.isEmpty && domain.contains(".")
}
