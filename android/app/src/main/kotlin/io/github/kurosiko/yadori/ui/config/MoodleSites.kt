package io.github.kurosiko.yadori.ui.config

/** Maps Modile's legacy flat first site and its nested sites to stable credential slots. */
internal data class MoodleSlot(val number: Int) {
    val id = if (number == 1) "primary" else "site_$number"
    private val prefix = if (number == 1) "" else "$id."
    val url = prefix + "base_url"
    val alias = if (number == 1) "site_label" else prefix + "alias"
    val service = prefix + "service"
    val fields = listOf(url, alias, service)
    private val secretPrefix = if (number == 1) "moodle_" else "${id}_moodle_"
    val token = secretPrefix + "token"
    val username = secretPrefix + "username"
    val password = secretPrefix + "password"
    val secrets = listOf(token, username, password)

    fun matches(selector: String) = selector.equals(id, true) || selector.equals("site_$number", true)

    fun authenticated(keys: Set<String>) = token in keys || (username in keys && password in keys)
}

internal class MoodleSites(val form: ConfigFormModel) {
    val values = form.initialValues
    val active = slots.filter { slot -> slot.fields.any { !values[it].isNullOrBlank() } }
    val next = slots.firstOrNull { it !in active }
    private val selector = values["default_site"].orEmpty().trim()
    val default = if (selector.isEmpty()) active.firstOrNull() else active.find {
        it.matches(selector) || selector.equals(values[it.alias]?.trim(), true)
    }

    fun aliasTaken(slot: MoodleSlot, name: String) = name.isNotBlank() && slots.any {
        it != slot && (it.matches(name) || name.equals(values[it.alias]?.trim(), true))
    }

    fun remove(slot: MoodleSlot): Result<String> {
        val edited = values - slot.fields.toSet()
        return form.validateAndSerialize(if (default == slot) edited - "default_site" else edited)
    }

    fun update(slot: MoodleSlot, url: String, name: String, service: String, makeDefault: Boolean): Result<String> {
        val edited = values.toMutableMap()
        edited[slot.url] = url
        edited[slot.alias] = name
        edited[slot.service] = service
        // Pin a renamed default (or a default preceding a newly filled gap) to its stable slot.
        val target = if (makeDefault) slot else default
        if (target != null) edited["default_site"] = target.id
        return form.validateAndSerialize(edited)
    }

    companion object {
        val slots = (1..4).map(::MoodleSlot)

        // Fall back to the schema form for other plugins, older single-site or future layouts.
        fun from(id: String, schema: String?, config: String, secrets: Set<String>): MoodleSites? {
            if (id != "modile" || secrets != slots.flatMap { it.secrets }.toSet()) return null
            val form = ConfigSchemaParser.parse(schema, config).getOrNull() ?: return null
            if (form.fields.any { it.kind !is ConfigFieldKind.Text }) return null
            if (form.fields.map { it.path }.toSet() != slots.flatMap { it.fields }.toSet() + "default_site") return null
            return MoodleSites(form)
        }
    }
}
