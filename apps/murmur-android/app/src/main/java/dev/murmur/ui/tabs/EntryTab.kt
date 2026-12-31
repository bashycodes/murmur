package dev.murmur.ui.tabs

import android.app.Activity
import android.app.AlertDialog
import android.text.TextUtils
import android.view.View
import android.view.ViewGroup
import android.view.accessibility.AccessibilityNodeInfo
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.LinearLayout
import dev.murmur.MurmurApp
import dev.murmur.R
import dev.murmur.core.DictEntry
import dev.murmur.data.DictionaryPages
import dev.murmur.data.DictionaryPages.Kind
import dev.murmur.ui.DevUi
import dev.murmur.ui.DictionaryActivity
import dev.murmur.ui.ShellTab
import dev.murmur.ui.TypeScale

/**
 * The Dictionary tab's list (AndroidDictionary.dc.html): an outlined search box pinned above the words, then the
 * snippets, and the "+" FAB at the bottom right (above the bottom nav) that opens the add page. Tapping an entry
 * opens its edit page ([DictionaryActivity]); long-press / the TalkBack "Delete" action deletes it (asks first).
 * The top bar's "Import or export" action keeps the shared JSON file reachable. Reloads on [onShow]
 * (the edit page and import return here).
 */
internal abstract class EntryTab(protected val activity: Activity, protected val ui: DevUi) : ShellTab {
    protected val app get() = MurmurApp.of(activity)
    override val title = DictionaryPages.title(Kind.WORDS)

    private var view: View? = null
    /** The scrolling column the rows go in (tests read it). */
    lateinit var content: LinearLayout; private set
    lateinit var search: EditText; private set
    lateinit var fab: View; private set
    private var query = ""

    override fun actions() = listOf(DevUi.TopAction(R.drawable.ic_scr_share, "Import or export") { transfer() })

    override fun createView(): View = view ?: build().also { view = it }

    override fun onShow() = fill()

    private fun build(): View = with(ui) {
        val col = LinearLayout(activity).apply { orientation = LinearLayout.VERTICAL }
        val searchBox = LinearLayout(activity).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(dp(16), dp(8), dp(16), 0)
        }
        search = searchBox.searchField("Search", query) { q -> query = q; fill() }.apply {
            contentDescription = DictionaryPages.searchLabel(Kind.WORDS)
        }
        col.addView(searchBox)
        val (scroll, inner) = scrollColumn(null, topDp = 4) {}
        // Room under the last row so the FAB never covers it.
        inner.setPadding(inner.paddingLeft, inner.paddingTop, inner.paddingRight, dp(96))
        content = inner
        col.addView(scroll, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, 0, 1f))
        val root = FrameLayout(activity)
        root.addView(col, FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT))
        fab = fab(R.drawable.ic_lw_plus, DictionaryPages.addLabel(Kind.WORDS)) { DictionaryActivity.edit(activity, Kind.WORDS, null) }
        root.addView(fab)
        root
    }

    /** Re-renders the list from the store (cheap: a small in-memory list). */
    fun fill(): Unit = with(ui) {
        if (view == null) createView()
        content.removeAllViews()
        val all = app.dictionary.all()
        val words = DictionaryPages.entries(all, Kind.WORDS, query)
        val snippets = DictionaryPages.entries(all, Kind.SNIPPETS, query)
        // With only snippets found, nothing stands under a heading for the words.
        above(content, heading = words.isNotEmpty() || snippets.isEmpty())
        if (words.isEmpty() && snippets.isEmpty()) {
            val e = DictionaryPages.empty(Kind.WORDS, query, all.size)
            content.card { emptyState(e.title, e.hint) }
        }
        if (words.isNotEmpty()) words(content, words)
        if (snippets.isNotEmpty()) {
            content.sectionLabel(DictionaryPages.title(Kind.SNIPPETS))
            for (e in snippets) content.addView(snippetCard(e), LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply { topMargin = dp(6); bottomMargin = dp(6) })
        }
        below(content, query)
    }

    /** Anything shown above the list (the learn-from-edits suggestions), which then gets a [heading] of its own. */
    protected open fun above(col: LinearLayout, heading: Boolean) {}

    /** Anything shown below the list (the server's team words, filtered by [query]). */
    protected open fun below(col: LinearLayout, query: String) {}

    /** The words, already filtered and sorted. */
    protected abstract fun words(col: LinearLayout, entries: List<DictEntry>)

    /** What you say, over the text it inserts (one line). */
    private fun snippetCard(e: DictEntry): View = with(ui) {
        val r = DictionaryPages.row(e)
        LinearLayout(activity).apply {
            orientation = LinearLayout.VERTICAL
            background = ripple(rounded(p.surface, 24), 24)
            setPadding(dp(20), dp(22), dp(20), dp(22))
            addView(tv(r.word, TypeScale.ROW, p.text).apply { maxLines = 2; ellipsize = TextUtils.TruncateAt.END })
            addView(tv(r.detail, TypeScale.ROW, t.ink2).apply { maxLines = 1; ellipsize = TextUtils.TruncateAt.END }, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply { topMargin = dp(2) })
            entry(e)
        }
    }

    /** Tap = edit; long-press and the TalkBack "Delete" action delete (after asking). */
    protected fun View.entry(e: DictEntry) {
        isClickable = true; isFocusable = true
        minimumHeight = ui.dp(58)
        contentDescription = DictionaryPages.row(e).description
        setOnClickListener { DictionaryActivity.edit(activity, if (e.isSnippet) Kind.SNIPPETS else Kind.WORDS, e.word) }
        setOnLongClickListener { confirmDelete(e); true }
        val deleteId = View.generateViewId()
        accessibilityDelegate = object : View.AccessibilityDelegate() {
            override fun onInitializeAccessibilityNodeInfo(host: View, info: AccessibilityNodeInfo) {
                super.onInitializeAccessibilityNodeInfo(host, info)
                info.addAction(AccessibilityNodeInfo.AccessibilityAction(deleteId, "Delete"))
            }
            override fun performAccessibilityAction(host: View, action: Int, args: android.os.Bundle?): Boolean {
                if (action == deleteId) { confirmDelete(e); return true }
                return super.performAccessibilityAction(host, action, args)
            }
        }
        if (this is ViewGroup) for (i in 0 until childCount) getChildAt(i).importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS
    }

    private fun confirmDelete(e: DictEntry) {
        ui.confirm("Delete “${e.word}”?", if (e.isSnippet) "The snippet and its text are removed." else "The word is removed from the dictionary.", "Delete", onYes = {
            app.dictionary.remove(e.word)
            ui.announce("Deleted ${e.word}")
            fill()
        })
    }

    /** Import / export the shared `[{word, replacement, isSnippet}]` file (the Windows app reads the same one). */
    private fun transfer() {
        AlertDialog.Builder(activity)
            .setTitle("Dictionary file")
            .setItems(arrayOf("Import JSON", "Export JSON")) { _, which -> DictionaryActivity.transfer(activity, import = which == 0) }
            .setNegativeButton("Cancel", null)
            .show()
    }
}
