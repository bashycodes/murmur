package dev.murmur.data

/**
 * "What's new in Murmur 2.0" (D181): Settings page [SettingsPages.Page.WHATS_NEW], opened once by
 * itself after an upgrade from 1.x ([pending]; never on a fresh install's first run) and again
 * from Settings › About. Each row opens what it names.
 */
object WhatsNew {
    const val TITLE = "What's new in Murmur 2.0"

    /** `murmur_settings` flag: true = still to show. Device-local ([Backup.DEVICE_LOCAL]): a restore never brings it back. */
    const val PENDING = "whats_new_2"

    enum class Item(val title: String, val body: String) {
        ENGINES("Engines", "Set up each engine once: this phone, your server, your own AI server and OpenRouter."),
        FUNCTIONS("Functions", "One engine per function. Nothing moves to another engine without you, and a failure names the engine."),
        CAROUSEL("Carousel", "Choose what the bubble's wheel shows, and in what order."),
        PLUGINS("Plugins and Auto", "Plugins turn what you say into actions. Auto picks the plugin that fits."),
        ASSISTANT("Digital assistant", "Hold the side key to dictate or run Auto, even on the lock screen."),
    }

    /** Neither the assistant settings nor Default apps could be opened. */
    const val NO_ASSISTANT_SETTINGS = "Open Settings › Apps › Default apps › Digital assistant app to choose Murmur."

    const val KEPT = "Upgrading kept your setup: each function runs where it ran before."

    /**
     * Written once, when the store is first opened by 2.0 ([empty] = nothing stored yet, before any
     * other step writes): an install from 1.x has something stored and gets it shown; a fresh one doesn't.
     */
    fun mark(kv: KeyValue, empty: Boolean) {
        if (!kv.contains(PENDING)) kv.edit { putBoolean(PENDING, !empty) }
    }

    fun pending(kv: KeyValue) = kv.getBoolean(PENDING, false)

    fun seen(kv: KeyValue) = kv.edit { putBoolean(PENDING, false) }
}
