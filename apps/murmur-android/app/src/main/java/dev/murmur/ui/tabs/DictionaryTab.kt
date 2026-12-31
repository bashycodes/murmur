package dev.murmur.ui.tabs

import android.app.Activity
import android.text.TextUtils
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.widget.LinearLayout
import dev.murmur.R
import dev.murmur.core.DictEntry
import dev.murmur.data.DictionaryPages
import dev.murmur.data.DictionaryPages.Kind
import dev.murmur.learn.Suggestion
import dev.murmur.learn.Suggestions
import dev.murmur.ui.DevUi
import dev.murmur.ui.SettingsActivity
import dev.murmur.ui.SuggestionDialog
import dev.murmur.ui.TypeScale

/**
 * Dictionary tab (AndroidDictionary.dc.html): one card of words, "heard →" in grey before a word
 * that replaces what the engine hears. Above it, while any wait, the learn-from-my-edits
 * suggestions (✓ Add / ✕ Dismiss, or Dismiss all; nothing is added without Add). No "learned"
 * marker: entries carry no such flag. Below it, with a server that has one, the team dictionary: read-only (admins
 * edit it in Users & keys); a personal entry wins on the same word. Last, the switch for the suggestions.
 */
internal class DictionaryTab(activity: Activity, ui: DevUi) : EntryTab(activity, ui) {
    /** A team refresh landed: redraw while the tab shows. */
    private val teamChanged: () -> Unit = { activity.runOnUiThread { if (!activity.isDestroyed) fill() } }

    override fun onShow() {
        app.team.addListener(teamChanged)
        super.onShow()
    }

    override fun onHide() {
        app.team.removeListener(teamChanged)
        endUndo()
        super.onHide()
    }

    override fun below(col: LinearLayout, query: String): Unit = with(ui) {
        team(col, query)
        col.card {
            toggleRow(LEARN, "Suggest words you correct after dictating", app.settings.load().learnFromEdits)
                .onChange { on -> SettingsActivity.applyAndSay(activity) { copy(learnFromEdits = on) } }
        }
    }

    private fun team(col: LinearLayout, query: String): Unit = with(ui) {
        // Empty without a server: the store drops the list when the server goes (Server page save, Settings).
        val team = app.team.entries
        if (team.isEmpty()) return@with
        col.sectionLabel(TEAM_LABEL)
        col.note(TEAM_NOTE)
        val shown = DictionaryPages.entries(team, Kind.WORDS, query)
        if (shown.isEmpty()) { col.card { emptyState("Nothing matches “${query.trim()}”", "Search looks at both the word and what it becomes.") }; return@with }
        col.card {
            for (e in shown) addView(wordRow(e).apply {
                isFocusable = true; contentDescription = DictionaryPages.row(e).description
                for (i in 0 until childCount) getChildAt(i).importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS
            })
        }
    }

    override fun above(col: LinearLayout, heading: Boolean): Unit = with(ui) {
        if (beforeDismissAll != null) col.addView(LinearLayout(activity).apply {
            orientation = LinearLayout.HORIZONTAL; gravity = Gravity.CENTER_VERTICAL
            setPadding(dp(4), dp(12), 0, 0)
            addView(tv(DISMISSED, TypeScale.ROW, p.text), LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
            addView(chip("Undo") { undoDismissAll() })
        })
        val pending = app.suggestions.update { it.pruneKnown(app.dictationDictionary()) }.ranked()
        if (pending.isEmpty()) return@with
        col.addView(LinearLayout(activity).apply {
            orientation = LinearLayout.HORIZONTAL; gravity = Gravity.CENTER_VERTICAL
            sectionLabel("Suggestions").layoutParams = LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f)
            if (pending.size > 1) addView(chip("Dismiss all") { dismissAll() })
        })
        col.card {
            for (s in pending) {
                val buttons = LinearLayout(activity).apply {
                    orientation = LinearLayout.HORIZONTAL
                    addView(iconButton(R.drawable.ic_lw_check, "Add ${s.word}") { addSuggestion(s.word, false) })
                    addView(iconButton(R.drawable.ic_lw_close, "Dismiss ${s.word}", t.ink2) { dismissSuggestion(s.word) })
                }
                listRow(
                    s.word, Suggestions.subtitle(s), trailing = buttons,
                    actions = listOf("Add" to { addSuggestion(s.word, false) }, "Dismiss" to { dismissSuggestion(s.word) }),
                ) { suggestionDialog(s) }
            }
        }
        if (heading) col.sectionLabel("Words")
    }

    override fun words(col: LinearLayout, entries: List<DictEntry>): Unit = with(ui) {
        col.card { for (e in entries) addView(wordRow(e).apply { background = ripple(null); entry(e) }) }
    }

    /** "heard →" in grey, then the word. */
    private fun wordRow(e: DictEntry): LinearLayout = with(ui) {
        val r = DictionaryPages.row(e)
        LinearLayout(activity).apply {
            orientation = LinearLayout.HORIZONTAL; gravity = Gravity.CENTER_VERTICAL
            setPadding(dp(20), dp(8), dp(20), dp(8))
            minimumHeight = dp(58)
            if (r.heard != null) addView(tv("${r.heard} →", TypeScale.ROW, t.ink2).apply { maxLines = 1; ellipsize = TextUtils.TruncateAt.MIDDLE }, LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply { marginEnd = dp(10) })
            addView(tv(r.word, TypeScale.ROW, p.text).apply { maxLines = 2; ellipsize = TextUtils.TruncateAt.END }, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
        }
    }

    private fun suggestionDialog(s: Suggestion) = SuggestionDialog.show(
        activity, s, "Add “${s.word}”?",
        "You changed “${s.heard}” to “${s.word}”.",
    ) { done(it) }

    private fun addSuggestion(word: String, asFix: Boolean) = done(SuggestionDialog.add(app, word, asFix))

    private fun dismissSuggestion(word: String) = done(SuggestionDialog.dismiss(app, word))

    /** The suggestions before "Dismiss all", while its Undo shows. */
    private var beforeDismissAll: Suggestions? = null
    private val undoTimeout = Runnable { endUndo(); if (!activity.isDestroyed) fill() }

    private fun dismissAll() {
        val before = app.suggestions.load()
        app.suggestions.update { it.dismissAll() }
        beforeDismissAll = before
        activity.window.decorView.run { removeCallbacks(undoTimeout); postDelayed(undoTimeout, UNDO_MS) }
        done(DISMISSED)
    }

    private fun undoDismissAll() {
        val before = beforeDismissAll ?: return
        app.suggestions.update { before }
        endUndo()
        done("Suggestions restored")
    }

    private fun endUndo() {
        beforeDismissAll = null
        activity.window.decorView.removeCallbacks(undoTimeout)
    }

    private fun done(announcement: String) {
        ui.announce(announcement)
        fill()
    }

    companion object {
        const val LEARN = "Learn from my edits"
        const val TEAM_LABEL = "Team"
        const val TEAM_NOTE = "From the Murmur server. Your own entries win."
        const val DISMISSED = "Suggestions dismissed"
        const val UNDO_MS = 6_000L
    }
}
