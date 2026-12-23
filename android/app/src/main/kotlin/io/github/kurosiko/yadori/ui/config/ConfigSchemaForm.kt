package io.github.kurosiko.yadori.ui.config

sealed class ConfigFieldKind {
    data class Text(val format: String? = null) : ConfigFieldKind()
    data object Integer : ConfigFieldKind()
    data object Number : ConfigFieldKind()
    data object BooleanToggle : ConfigFieldKind()
    data class EnumChoice(val options: List<JsonValue>) : ConfigFieldKind()
}

data class ConfigFieldSpec(
    /** Dot-separated path: `base_url` or `auth.issuer`. */
    val path: String,
    val key: String,
    val groupKey: String? = null,
    val groupTitle: String? = null,
    val groupRequired: Boolean = false,
    val title: String,
    val description: String? = null,
    val required: Boolean,
    val kind: ConfigFieldKind,
)

data class ConfigFormModel(
    val fields: List<ConfigFieldSpec>,
    val requiredGroups: Set<String>,
    val initialValues: Map<String, String>,
) {
    val isEmpty: Boolean get() = fields.isEmpty()

    /**
     * Validates field values against the parsed §7.1 `config_schema` rules and produces JSON.
     * Matches `crates/yadori-manifest/src/validate.rs`.
     */
    fun validateAndSerialize(values: Map<String, String>): Result<String> {
        if (fields.isEmpty()) {
            return Result.success("{}")
        }
        val errors = mutableListOf<String>()
        val topLevel = LinkedHashMap<String, JsonValue>()
        val nested = LinkedHashMap<String, LinkedHashMap<String, JsonValue>>()

        for (field in fields) {
            val raw = values[field.path]?.trim().orEmpty()
            val isPresent = when (field.kind) {
                ConfigFieldKind.BooleanToggle -> raw.isNotEmpty()
                else -> raw.isNotEmpty()
            }
            if (!isPresent) {
                if (field.groupKey == null && field.required) {
                    errors.add("Missing required field '${field.title}'")
                }
                continue
            }

            val parsed = parseFieldValue(field, raw, errors) ?: continue
            if (field.groupKey == null) {
                topLevel[field.key] = parsed
            } else {
                val childMap = nested.getOrPut(field.groupKey) { LinkedHashMap() }
                childMap[field.key] = parsed
            }
        }

        val groupedFields = fields.filter { it.groupKey != null }.groupBy { it.groupKey!! }
        for ((groupKey, groupFields) in groupedFields) {
            val childMap = nested[groupKey]
            val groupIsRequired = requiredGroups.contains(groupKey)
            if (childMap == null || childMap.isEmpty()) {
                if (groupIsRequired) {
                    val label = groupFields.firstOrNull()?.groupTitle ?: groupKey
                    errors.add("Missing required section '$label'")
                }
                continue
            }
            for (field in groupFields) {
                if (field.required && !childMap.containsKey(field.key)) {
                    errors.add("Missing required field '${field.title}'")
                }
            }
            topLevel[groupKey] = JsonValue.Obj(childMap)
        }

        if (errors.isNotEmpty()) {
            return Result.failure(IllegalArgumentException(errors.joinToString("\n")))
        }
        return Result.success(SimpleJson.stringify(JsonValue.Obj(topLevel)))
    }

    private fun parseFieldValue(
        field: ConfigFieldSpec,
        raw: String,
        errors: MutableList<String>,
    ): JsonValue? {
        return when (val kind = field.kind) {
            is ConfigFieldKind.EnumChoice -> {
                val matched = kind.options.firstOrNull { enumOptionKey(it) == raw }
                if (matched == null) {
                    errors.add("Field '${field.title}' must match an allowed option")
                    null
                } else {
                    matched
                }
            }
            is ConfigFieldKind.Text -> {
                when (kind.format) {
                    "uri" -> {
                        if (!isValidHttpUri(raw)) {
                            errors.add("Field '${field.title}' must be an http(s) URI")
                            return null
                        }
                    }
                    "email" -> {
                        if (!isValidEmail(raw)) {
                            errors.add("Field '${field.title}' must be a valid email")
                            return null
                        }
                    }
                }
                JsonValue.Str(raw)
            }
            ConfigFieldKind.Integer -> {
                val asLong = raw.toLongOrNull()
                if (asLong == null) {
                    errors.add("Field '${field.title}' must be an integer")
                    null
                } else {
                    JsonValue.Num(raw = asLong.toString(), value = asLong.toDouble())
                }
            }
            ConfigFieldKind.Number -> {
                val parsed = SimpleJson.parse(raw).getOrNull() as? JsonValue.Num
                if (parsed == null) {
                    errors.add("Field '${field.title}' must be a number")
                    null
                } else {
                    parsed
                }
            }
            ConfigFieldKind.BooleanToggle -> {
                when (raw.lowercase()) {
                    "true" -> JsonValue.Bool(true)
                    "false" -> JsonValue.Bool(false)
                    else -> {
                        errors.add("Field '${field.title}' must be true or false")
                        null
                    }
                }
            }
        }
    }
}

object ConfigSchemaParser {
    fun parse(schemaJson: String?, currentConfigJson: String): Result<ConfigFormModel> = runCatching {
        if (schemaJson.isNullOrBlank()) {
            return@runCatching ConfigFormModel(
                fields = emptyList(),
                requiredGroups = emptySet(),
                initialValues = emptyMap(),
            )
        }
        val schemaObj = SimpleJson.parse(schemaJson).getOrThrow() as? JsonValue.Obj
            ?: throw IllegalArgumentException("config_schema must be a JSON object")
        val propsObj = schemaObj.entries["properties"] as? JsonValue.Obj
            ?: throw IllegalArgumentException("config_schema missing properties object")
        val requiredTop = extractRequired(schemaObj)

        val currentObj = if (currentConfigJson.isBlank()) {
            JsonValue.Obj(emptyMap())
        } else {
            SimpleJson.parse(currentConfigJson).getOrNull() as? JsonValue.Obj
                ?: JsonValue.Obj(emptyMap())
        }

        val fields = mutableListOf<ConfigFieldSpec>()
        val requiredGroups = mutableSetOf<String>()
        val initialValues = LinkedHashMap<String, String>()

        for ((key, rawProp) in propsObj.entries) {
            val propObj = rawProp as? JsonValue.Obj ?: continue
            val isRequired = requiredTop.contains(key)
            val title = (propObj.entries["title"] as? JsonValue.Str)?.value ?: key
            val description = (propObj.entries["description"] as? JsonValue.Str)?.value
            val typeStr = (propObj.entries["type"] as? JsonValue.Str)?.value

            if (typeStr == "object" && propObj.entries["enum"] == null) {
                val childProps = propObj.entries["properties"] as? JsonValue.Obj ?: continue
                val childRequired = extractRequired(propObj)
                if (isRequired) requiredGroups.add(key)
                val nestedCurrent = currentObj.entries[key] as? JsonValue.Obj
                for ((childKey, rawChild) in childProps.entries) {
                    val childObj = rawChild as? JsonValue.Obj ?: continue
                    val kind = parseFieldKind(childObj) ?: continue
                    val path = "$key.$childKey"
                    val childTitle = (childObj.entries["title"] as? JsonValue.Str)?.value ?: childKey
                    val childDesc = (childObj.entries["description"] as? JsonValue.Str)?.value
                    fields.add(
                        ConfigFieldSpec(
                            path = path,
                            key = childKey,
                            groupKey = key,
                            groupTitle = title,
                            groupRequired = isRequired,
                            title = childTitle,
                            description = childDesc,
                            required = childRequired.contains(childKey),
                            kind = kind,
                        ),
                    )
                    nestedCurrent?.entries?.get(childKey)?.let { existing ->
                        initialValues[path] = jsonValueToFormString(existing, kind)
                    }
                }
            } else {
                val kind = parseFieldKind(propObj) ?: continue
                fields.add(
                    ConfigFieldSpec(
                        path = key,
                        key = key,
                        title = title,
                        description = description,
                        required = isRequired,
                        kind = kind,
                    ),
                )
                currentObj.entries[key]?.let { existing ->
                    initialValues[key] = jsonValueToFormString(existing, kind)
                }
            }
        }

        ConfigFormModel(
            fields = fields,
            requiredGroups = requiredGroups,
            initialValues = initialValues,
        )
    }

    private fun extractRequired(obj: JsonValue.Obj): Set<String> {
        val arr = obj.entries["required"] as? JsonValue.Arr ?: return emptySet()
        return arr.items.mapNotNull { (it as? JsonValue.Str)?.value }.toSet()
    }

    private fun parseFieldKind(obj: JsonValue.Obj): ConfigFieldKind? {
        val enumArr = obj.entries["enum"] as? JsonValue.Arr
        if (enumArr != null) {
            return ConfigFieldKind.EnumChoice(enumArr.items)
        }
        return when ((obj.entries["type"] as? JsonValue.Str)?.value) {
            "string" -> ConfigFieldKind.Text(format = (obj.entries["format"] as? JsonValue.Str)?.value)
            "integer" -> ConfigFieldKind.Integer
            "number" -> ConfigFieldKind.Number
            "boolean" -> ConfigFieldKind.BooleanToggle
            else -> null
        }
    }

    private fun jsonValueToFormString(value: JsonValue, kind: ConfigFieldKind): String = when {
        kind is ConfigFieldKind.EnumChoice -> enumOptionKey(value)
        value is JsonValue.Str -> value.value
        value is JsonValue.Num -> value.raw
        value is JsonValue.Bool -> value.value.toString()
        else -> ""
    }
}

fun enumOptionKey(value: JsonValue): String = when (value) {
    is JsonValue.Str -> value.value
    is JsonValue.Num -> value.raw
    is JsonValue.Bool -> value.value.toString()
    JsonValue.Null -> "null"
    else -> SimpleJson.stringify(value)
}

fun isValidHttpUri(value: String): Boolean {
    val rest = when {
        value.startsWith("https://") -> value.removePrefix("https://")
        value.startsWith("http://") -> value.removePrefix("http://")
        else -> return false
    }
    if (value.any { it.isWhitespace() }) return false
    val authority = rest.split('/', '?', '#').firstOrNull().orEmpty()
    return authority.isNotEmpty()
}

fun isValidEmail(value: String): Boolean {
    if (value.any { it.isWhitespace() }) return false
    val parts = value.split('@')
    if (parts.size != 2) return false
    val local = parts[0]
    val domain = parts[1]
    return local.isNotEmpty() && domain.isNotEmpty() && domain.contains('.')
}
