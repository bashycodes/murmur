package dev.murmur.data

/**
 * D168: what the bubble's Carousel (the mode wheel, D154) shows and in what order (Settings → Carousel).
 * Items are keys: the built-in modes ([BUILT_IN]) and one [plugin] key per plugin. When an item can show is
 * not stored here: Read aloud needs a selection (D160), Command Mode and Translate a text field.
 */
data class Carousel(
    /** The user's order; items not in it follow, built-ins first ([BUILT_IN] order), then plugins in list order. */
    val order: List<String> = emptyList(),
    /** Items kept off the wheel. A new plugin shows; Copy last starts hidden (it was never on the wheel). */
    val hidden: Set<String> = setOf(COPY_LAST),
    /** True ("Most used first", D154): the shown built-ins in order, then the plugins most-started first. False: exactly [order]. */
    val mostUsed: Boolean = true,
) {
    /** Every item the Carousel page lists, in order, for these plugins (the ones that are on). */
    fun keys(pluginIds: List<String>): List<String> {
        val all = BUILT_IN + pluginIds.map(::plugin)
        val known = order.filter { it in all }.distinct()
        return known + all.filterNot { it in known }
    }

    fun shows(key: String) = key !in hidden

    fun withShown(key: String, on: Boolean) = copy(hidden = if (on) hidden - key else hidden + key)

    /** [key] swapped with its neighbour ([dir] -1 = up, +1 = down) in the listed [keys]; the whole list is stored. */
    fun moved(keys: List<String>, key: String, dir: Int): Carousel {
        val i = keys.indexOf(key)
        val j = i + dir
        if (i < 0 || j !in keys.indices) return this
        return copy(order = keys.toMutableList().apply { this[i] = keys[j]; this[j] = key })
    }

    /** The shown items in wheel order; [usage] = plugin id → starts on this phone (ties keep list order). */
    fun wheel(pluginIds: List<String>, usage: Map<String, Int>): List<String> {
        val shown = keys(pluginIds).filter(::shows)
        if (!mostUsed) return shown
        val (plugins, modes) = shown.partition { it.startsWith(PLUGIN) }
        return modes + plugins.sortedByDescending { usage[it.removePrefix(PLUGIN)] ?: 0 }
    }

    companion object {
        const val READ_ALOUD = "read_aloud"
        const val COMMAND = "command"
        const val TRANSLATE = "translate"
        const val COPY_LAST = "copy_last"
        const val PLUGIN = "plugin:"
        val BUILT_IN = listOf(READ_ALOUD, COMMAND, TRANSLATE, COPY_LAST)

        fun plugin(id: String) = PLUGIN + id

        /**
         * The wheel as the settings it replaces left it: Command Mode "Off" ([commandButton] "off") and a
         * Translate button switched off hide theirs; "When text is selected" / "Always" and an unset Translate
         * button show them. Command Mode then shows in any text field, selection or not (as "Always" did).
         */
        fun migrate(commandButton: String?, translateButton: Boolean?) = Carousel(
            hidden = setOfNotNull(COPY_LAST, COMMAND.takeIf { commandButton == "off" }, TRANSLATE.takeIf { translateButton == false }),
        )
    }
}
