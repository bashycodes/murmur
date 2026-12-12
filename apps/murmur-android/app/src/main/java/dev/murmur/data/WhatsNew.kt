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
        ENGINES("Engines", "Set up each engine once"),
        FUNCTIONS("Functions", "Pick one engine per function"),
        CAROUSEL("Carousel", "Choose what the bubble's wheel shows"),
        PLUGINS("Plugins and Auto", "Turn what you say into actions"),
        ASSISTANT("Digital assistant", "Hold the side key to dictate"),
    }

    /** Neither the assistant settings nor Default apps could be opened. */
    const val NO_ASSISTANT_SETTINGS = "Choose Murmur in Settings › Apps › Default apps."

    const val KEPT = "Your setup was kept."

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
