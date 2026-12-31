package dev.murmur.data

/**
 * D168: what the bubble's Carousel (the mode wheel, D154) shows and in what order (Settings → Carousel).
 * Items are keys: the built-in modes ([BUILT_IN]) and one [plugin] key per plugin. When an item can show is
 * not stored here: Read aloud needs a selection (D160), Command Mode and Translate a text field.
 */
data class Carousel(
    /** The user's order, which the wheel always uses; items not in it follow (built-ins in [BUILT_IN] order, then new plugins at the end). */
    val order: List<String> = emptyList(),
    /** Items kept off the wheel. A new plugin shows; Copy last starts hidden (it was never on the wheel). */
    val hidden: Set<String> = setOf(COPY_LAST),
) {
    /**
     * Every item the Carousel page lists, in order, for these plugins (the ones that are on); Auto with 2 or more
     * it can pick (D170: [routable], the plugins that aren't selected-text ones, D187).
     */
    fun keys(pluginIds: List<String>, routable: Int = pluginIds.size): List<String> {
        val all = BUILT_IN + pluginIds.map(::plugin) + listOfNotNull(AUTO.takeIf { routable >= Plugins.AUTO_MIN })
        val known = order.filter { it in all }.distinct()
        return known + all.filterNot { it in known }
    }

    fun shows(key: String) = key !in hidden

    /**
     * D170: the first time Auto is listed, the whole list stored with it last (D168: new items go last), so plugins
     * added later follow it; null = nothing to store.
     */
    fun withAutoPlaced(pluginIds: List<String>, routable: Int = pluginIds.size): Carousel? =
        keys(pluginIds, routable).takeIf { AUTO in it && AUTO !in order }?.let { copy(order = it) }

    fun withShown(key: String, on: Boolean) = copy(hidden = if (on) hidden - key else hidden + key)

    /** [key] swapped with its neighbour ([dir] -1 = up, +1 = down) in the listed [keys]; the whole list is stored. */
    fun moved(keys: List<String>, key: String, dir: Int): Carousel {
        val i = keys.indexOf(key)
        val j = i + dir
        if (i < 0 || j !in keys.indices) return this
        return copy(order = keys.toMutableList().apply { this[i] = keys[j]; this[j] = key })
    }

    /** The shown items, in the list's order: what the wheel offers. With every item switched off, Copy last. */
    fun wheel(pluginIds: List<String>, routable: Int = pluginIds.size): List<String> =
        keys(pluginIds, routable).filter(::shows).ifEmpty { listOf(COPY_LAST) }

    companion object {
        const val READ_ALOUD = "read_aloud"
        const val COMMAND = "command"
        const val TRANSLATE = "translate"
        const val COPY_LAST = "copy_last"
        const val PLUGIN = "plugin:"
        /** D170: Auto picks the plugin after the dictation; shown by default, listed only with 2+ plugins. */
        const val AUTO = PLUGIN + Plugins.AUTO
        val BUILT_IN = listOf(READ_ALOUD, COMMAND, TRANSLATE, COPY_LAST)

        fun plugin(id: String) = PLUGIN + id

        /**
         * The wheel as the settings it replaces left it: Command Mode "Off" ([commandButton] "off") and a
         * Translate button switched off hide theirs; "When text is selected" / "Always" and an unset Translate
         * button show them. Command Mode then shows in any text field, selection or not (as "Always" did).
         * The order freezes the D154 most-used order of that moment ([usage]: plugin id → starts), so nothing
         * moves on upgrade: built-ins first, then used plugins, then the rest in list order.
         */
        fun migrate(commandButton: String?, translateButton: Boolean?, usage: Map<String, Int> = emptyMap()) = Carousel(
            // shortcut: plugins with equal non-zero counts keep the usage map's order, not the plugin list's (list order isn't known here); rare.
            order = if (usage.isEmpty()) emptyList() else BUILT_IN + usage.filterValues { it > 0 }.entries.sortedByDescending { it.value }.map { plugin(it.key) },
            hidden = setOfNotNull(COPY_LAST, COMMAND.takeIf { commandButton == "off" }, TRANSLATE.takeIf { translateButton == false }),
        )
    }
}
