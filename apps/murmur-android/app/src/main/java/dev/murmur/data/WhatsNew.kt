package dev.murmur.data

/** The mark an upgrade from 1.x leaves (D181). Nothing is shown for it any more; phones have it stored, so its name stays taken. */
object WhatsNew {
    /** `murmur_settings` flag: true = upgraded from 1.x. Device-local ([Backup.DEVICE_LOCAL]): a restore never brings it back. */
    const val PENDING = "whats_new_2"

    /**
     * Written once, when the store is first opened by 2.0 ([empty] = nothing stored yet, before any
     * other step writes): an install from 1.x has something stored; a fresh one doesn't.
     */
    fun mark(kv: KeyValue, empty: Boolean) {
        if (!kv.contains(PENDING)) kv.edit { putBoolean(PENDING, !empty) }
    }

    fun pending(kv: KeyValue) = kv.getBoolean(PENDING, false)

    fun seen(kv: KeyValue) = kv.edit { putBoolean(PENDING, false) }
}
