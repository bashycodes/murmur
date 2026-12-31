package dev.murmur.data

import dev.murmur.data.SetupChecklist.Item

/**
 * D239: the short setup a fresh install opens with (ui/FirstRunActivity). What is stored is the way
 * so far, the current step last, so the setup comes back to its step whatever ended the app.
 * Nothing stored = no setup: an update, "Later" or Done.
 */
object FirstRun {
    /** `murmur_settings` key. Device-local ([Backup.DEVICE_LOCAL]): a restore neither brings nor ends a setup. */
    const val KEY = "first_run"

    /** [item]: the permission it is about. In order. */
    enum class Step(val item: Item? = null) {
        WELCOME, MODEL, ORGANIZATION,
        MIC(Item.MIC), OVERLAY(Item.OVERLAY), ACCESSIBILITY(Item.ACCESSIBILITY), BATTERY(Item.BATTERY), NOTIFICATIONS(Item.NOTIFICATIONS),
        TRY,
    }

    /** [fresh]: nothing of the person's is on this phone yet. Before any other step writes there. */
    fun mark(kv: KeyValue, fresh: Boolean) { if (fresh) save(kv, listOf(Step.WELCOME)) }

    fun load(kv: KeyValue): List<Step> =
        kv.getString(KEY).orEmpty().split(',').mapNotNull { n -> Step.entries.firstOrNull { it.name == n } }

    fun save(kv: KeyValue, way: List<Step>) = kv.edit { if (way.isEmpty()) remove(KEY) else putString(KEY, way.joinToString(",")) }

    /** The way an older version stored, in today's pages: the model is on the first one, and Android asks for the last two itself. */
    fun pages(way: List<Step>): List<Step> = way.map {
        when (it) { Step.MODEL -> Step.WELCOME; Step.BATTERY, Step.NOTIFICATIONS -> Step.TRY; else -> it }
    }.distinct()

    /** On from the current step: the next permission that is [missing], else Try it. */
    fun next(way: List<Step>, missing: Set<Item>): List<Step> {
        val to = Step.entries.first { it > way.last() && (it.item in missing || it == Step.TRY) }
        // The organization's page closes itself when it is done: Back has nothing to return to there.
        return way.filter { it != Step.ORGANIZATION } + to
    }

    /** One step back, past the permissions granted since. Empty = out of the setup. */
    fun back(way: List<Step>, missing: Set<Item>): List<Step> = way.dropLast(1).dropLastWhile { it.item != null && it.item !in missing }
}
