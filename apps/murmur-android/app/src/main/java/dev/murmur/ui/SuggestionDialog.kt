package dev.murmur.ui

import android.app.Activity
import android.app.AlertDialog
import dev.murmur.MurmurApp
import dev.murmur.core.DictEntry
import dev.murmur.learn.Suggestion

/**
 * A learned word's dialog: D68's question after a corrected dictation ([offerName]: Add / Not now). Back (or a tap
 * outside) leaves the suggestion pending under Dictionary → Suggestions.
 * `onDone` gets the TalkBack announcement once the stores are updated.
 */
object SuggestionDialog {
    /** D68: what [offerName] asks. */
    fun offerTitle(s: Suggestion) = "Add “${s.word}” to Dictionary?"
    const val NOT_NOW = "Not now"

    /** D68: offer a corrected name; Not now leaves it pending in the Dictionary's suggestions. */
    fun offerName(activity: Activity, s: Suggestion, onDone: (String) -> Unit): AlertDialog =
        AlertDialog.Builder(activity)
            .setTitle(offerTitle(s))
            .setPositiveButton("Add") { _, _ -> onDone(add(MurmurApp.of(activity), s.word)) }
            .setNegativeButton(NOT_NOW) { _, _ -> onDone("") }
            .show()

    /** Accept [word] from the pending suggestions into the dictionary; returns the announcement. */
    fun add(app: MurmurApp, word: String): String {
        var entry: DictEntry? = null
        app.suggestions.update { cur -> cur.accept(word).let { (next, e) -> entry = e; next } }
        return entry?.let { app.dictionary.upsert(it); "Added ${it.replacement ?: it.word}" }.orEmpty()
    }

    /** Never suggest [word] again; returns the announcement. */
    fun dismiss(app: MurmurApp, word: String): String {
        app.suggestions.update { it.dismiss(word) }
        return "Dismissed $word"
    }
}
