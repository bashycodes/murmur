package dev.murmur.ui.tabs

import android.app.Activity
import android.text.TextUtils
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.PopupMenu
import android.widget.ScrollView
import dev.murmur.MurmurApp
import dev.murmur.R
import dev.murmur.core.DictEntry
import dev.murmur.data.DictionaryPages
import dev.murmur.data.DictionaryPages.Kind
import dev.murmur.data.ShellPages.Tab
import dev.murmur.learn.Suggestion
import dev.murmur.learn.Suggestions
import dev.murmur.ui.DevUi
import dev.murmur.ui.DictionaryActivity
import dev.murmur.ui.MainActivity
import dev.murmur.ui.PluginEditorActivity
import dev.murmur.ui.SettingsActivity
import dev.murmur.ui.ShellTab
import dev.murmur.ui.SuggestionDialog
import dev.murmur.ui.TypeScale
import dev.murmur.ui.confirmDelete
import dev.murmur.ui.customActions
import dev.murmur.ui.inEnglish

/**
 * Dictionary tab: the words learned from edits that wait for a yes, a search box once the list is long, the
 * person's own entries (words, fixes and snippets in one list), the server's team words (read-only: admins edit
 * them in Users & keys, and a personal entry wins on the same word), and the switch for learning. A tap on an
 * entry opens [DictionaryActivity]; a long press or TalkBack's "Delete" deletes it after asking.
 */
internal class DictionaryTab(private val activity: Activity, private val ui: DevUi) : ShellTab {
    private val app get() = MurmurApp.of(activity)
    override val title = Tab.DICTIONARY.label

    private var view: View? = null
    private lateinit var suggested: LinearLayout
    private lateinit var list: LinearLayout
    lateinit var search: EditText; private set
    lateinit var fab: View; private set
    private var query = ""

    /** A team refresh landed: redraw while the tab shows. */
    private val teamChanged: () -> Unit = { activity.runOnUiThread { if (!activity.isDestroyed) fill() } }

    override fun actions() = listOf(DevUi.TopAction(R.drawable.ic_lw_more, PluginEditorActivity.MORE) { menu() })

    override fun createView(): View = view ?: build().also { view = it }

    override fun onShow() {
        app.team.addListener(teamChanged)
        fill()
    }

    override fun onHide() {
        app.team.removeListener(teamChanged)
        dismissed = emptyList()
    }

    private fun column() = LinearLayout(activity).apply { orientation = LinearLayout.VERTICAL }

    private fun build(): View = with(ui) {
        lateinit var scroll: ScrollView
        val (s, col) = scrollColumn {
            suggested = column().also(::addView)
            search = searchField("Search") { q -> query = q; fill() }.apply {
                contentDescription = "Search dictionary"
                // Under a long list of suggestions the keyboard would cover it.
                setOnFocusChangeListener { v, on -> if (on) v.post { scroll.smoothScrollTo(0, v.top) } }
            }
            list = column().also(::addView)
        }
        scroll = s
        // Room under the last row so the FAB never covers it.
        col.setPadding(col.paddingLeft, col.paddingTop, col.paddingRight, dp(96))
        fab = fab(R.drawable.ic_lw_plus, "Add") { DictionaryActivity.edit(activity, Kind.WORDS, null) }
        FrameLayout(activity).apply {
            addView(scroll, FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT))
            addView(fab)
        }
    }

    /** Draws everything but the search box again (cheap: a small in-memory list). */
    private fun fill(): Unit = with(ui) {
        createView()
        suggested.removeAllViews()
        list.removeAllViews()
        val all = app.dictionary.all()
        // Empty without a server: the store drops the list when the server goes.
        val team = app.team.entries
        val searching = query.isNotBlank()
        search.visibility = if (searching || all.size + team.size >= DictionaryPages.SEARCH_FROM) View.VISIBLE else View.GONE
        val own = DictionaryPages.entries(all, query)
        val shared = DictionaryPages.entries(team, query)
        val suggesting = !searching && suggested.suggestions()

        if (own.isNotEmpty() || !searching) {
            if (suggesting || shared.isNotEmpty()) list.sectionLabel(YOURS)
            if (own.isEmpty()) list.line(EMPTY)
            else list.card {
                for (e in own) {
                    val row = entryRow(e) { DictionaryActivity.edit(activity, if (e.isSnippet) Kind.SNIPPETS else Kind.WORDS, e.word) }
                    customActions(row, listOf("Delete" to { delete(e) }))
                }
            }
        }
        if (searching && own.isEmpty() && shared.isEmpty()) list.line(DictionaryPages.noMatch(inEnglish(query.trim())))
        if (shared.isNotEmpty()) {
            list.sectionLabel(TEAM)
            list.card { for (e in shared) entryRow(e, null) }
        }
        list.card {
            toggleRow(LEARN, "", app.settings.load().learnFromEdits)
                .onChange { on -> SettingsActivity.applyAndSay(activity) { copy(learnFromEdits = on) } }
        }
    }

    /** One sentence in place of the list. */
    private fun LinearLayout.line(text: String): Unit = with(ui) {
        card {
            addView(tv(text, TypeScale.ROW, p.muted).apply { gravity = Gravity.CENTER; setPadding(dp(20), dp(28), dp(20), dp(28)) })
        }
    }

    /** What is said or spelled, and what it becomes: at the row's end, or under it at a large font, where the title would break inside a word. */
    private fun LinearLayout.entryRow(e: DictEntry, onClick: (() -> Unit)?): View = with(ui) {
        val r = DictionaryPages.row(e)
        val under = activity.resources.configuration.fontScale > 1.3f
        val becomes = if (r.heard != null) "becomes ${inEnglish(DictionaryPages.flat(r.word))}" else r.detail
        val row = navRow(null, e.word, if (under) becomes else "", chevron = false) { onClick?.invoke() }
        // A Hebrew entry reads right to left, and still starts where the others start.
        row.title.textAlignment = View.TEXT_ALIGNMENT_VIEW_START
        val value = if (under) row.subtitle.apply { textAlignment = View.TEXT_ALIGNMENT_VIEW_START } else tv(becomes, TypeScale.SUB, p.muted).apply {
            maxWidth = dp(160); textAlignment = View.TEXT_ALIGNMENT_VIEW_END
            if (becomes.isNotEmpty()) (row.view as LinearLayout).addView(this)
        }
        if (e.isSnippet) { value.maxLines = 1; value.ellipsize = TextUtils.TruncateAt.END }
        row.view.apply {
            setPadding(dp(20), dp(14), dp(20), dp(14))
            contentDescription = r.description
            if (onClick == null) { isClickable = false; background = null }
        }
    }

    // ---- suggestions: nothing is added without a yes ----

    /** False when none wait. */
    private fun LinearLayout.suggestions(): Boolean = with(ui) {
        // Only hidden: a word the team has today may be gone from its list tomorrow.
        val pending = app.suggestions.load().pruneKnown(app.dictationDictionary()).ranked()
        if (dismissed.isNotEmpty()) addView(LinearLayout(activity).apply {
            orientation = LinearLayout.HORIZONTAL; gravity = Gravity.CENTER_VERTICAL
            setPadding(dp(4), dp(12), 0, dp(8))
            addView(tv(DISMISSED, TypeScale.ROW, p.text), LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
            addView(chip("Undo") { undoDismissAll() })
        })
        if (pending.isEmpty()) return false
        addView(LinearLayout(activity).apply {
            orientation = LinearLayout.HORIZONTAL // both texts on one line
            sectionLabel(SUGGESTED).layoutParams = LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f)
            if (pending.size > 1) addView(chip("Dismiss all") { dismissAll(pending.map { it.word }) }.apply { background = ripple(null, 24); setPadding(dp(8), 0, dp(4), 0) })
        })
        card { for (s in pending) suggestionRow(s) }
        true
    }

    private fun LinearLayout.suggestionRow(s: Suggestion): Unit = with(ui) {
        addView(LinearLayout(activity).apply {
            orientation = LinearLayout.HORIZONTAL; gravity = Gravity.CENTER_VERTICAL
            minimumHeight = dp(DevUi.ROW_MIN_DP)
            setPadding(dp(20), dp(4), dp(8), dp(4))
            addView(tv(s.word).apply { textAlignment = View.TEXT_ALIGNMENT_VIEW_START }, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
            addView(iconButton(R.drawable.ic_lw_check, "Add ${s.word}") { done(SuggestionDialog.add(app, s.word)) })
            addView(iconButton(R.drawable.ic_lw_close, "Dismiss ${s.word}") { done(SuggestionDialog.dismiss(app, s.word)) })
        })
    }

    /** What "Dismiss all" took: its Undo stays until the tab is left. */
    private var dismissed = emptyList<Suggestion>()

    /** [shown]: a word learned since the list was drawn stays, nobody has seen it. */
    private fun dismissAll(shown: List<String>) {
        app.suggestions.update { now ->
            dismissed += now.pending.filter { it.word in shown }
            shown.fold(now) { s, word -> s.dismiss(word) }
        }
        done(DISMISSED)
    }

    /** Into the list as it is now: a dictation may have added to it since. */
    private fun undoDismissAll() {
        app.suggestions.update { now ->
            val words = dismissed.map { it.word.lowercase() }.toSet()
            Suggestions((now.pending + dismissed).distinctBy { it.word.lowercase() }.take(Suggestions.MAX_PENDING), now.dismissed - words)
        }
        dismissed = emptyList()
        done("Suggestions restored")
    }

    private fun done(announcement: String) {
        ui.announce(announcement)
        fill()
    }

    private fun delete(e: DictEntry) {
        ui.confirmDelete(e) {
            app.dictionary.remove(e.word)
            done("Deleted ${e.word}")
        }
    }

    /** Import / export the shared `[{word, replacement, isSnippet}]` file (the Windows app reads the same one). */
    private fun menu() {
        PopupMenu(activity, (activity as MainActivity).frame.topBar!!.actions.single()).apply {
            for (label in listOf(IMPORT, EXPORT)) menu.add(label)
            setOnMenuItemClickListener { DictionaryActivity.transfer(activity, import = it.title == IMPORT); true }
        }.show()
    }

    companion object {
        const val IMPORT = "Import"
        const val EXPORT = "Export"
        const val SUGGESTED = "Suggested"
        const val YOURS = "Yours"
        const val TEAM = "From your team"
        const val LEARN = "Learn from my edits"
        const val EMPTY = "Add names and words Murmur gets wrong."
        const val DISMISSED = "Suggestions dismissed"
    }
}
