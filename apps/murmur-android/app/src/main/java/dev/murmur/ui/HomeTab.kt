package dev.murmur.ui

import android.app.Activity
import android.content.Intent
import android.text.format.DateFormat
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.view.accessibility.AccessibilityNodeInfo
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.PopupMenu
import android.widget.TextView
import android.widget.Toast
import dev.murmur.MurmurApp
import dev.murmur.R
import dev.murmur.data.HistoryPages
import dev.murmur.data.HistoryRow
import dev.murmur.data.HistoryVersion
import dev.murmur.data.HistoryView
import dev.murmur.data.RetryLogic
import dev.murmur.ui.RetryUi.versionPills
import dev.murmur.data.ShellPages
import java.util.Date
import kotlin.concurrent.thread

/**
 * Home tab (AndroidHome.dc.html): recent dictations as cards grouped by day ("Today",
 * "Yesterday", …): the text, then the time, a route tag only when it is not the usual route, and ⋮
 * (Open details → HistoryActivity detail, Retry with current settings while the recording is kept
 * (D35), Delete); tapping the card copies. "Older dictations" at the end opens History. A retried
 * card shows numbered version pills (0 = the original; view only). Above the cards, problem
 * notices (setup missing, engine down) that open where they are fixed, then a slim search field
 * (A5) that filters all saved dictations like History does. Reloads on every [onShow].
 */
internal class HomeTab(private val activity: Activity, private val ui: DevUi) : ShellTab {
    private val app get() = MurmurApp.of(activity)
    override val title = ShellPages.APP_NAME

    /** A peach notice above the cards; tapping it runs [onClick]. With [button], that chip under it runs [onButton]. */
    class Notice(val lead: String, val text: String, val button: String? = null, val onButton: () -> Unit = {}, val onClick: (() -> Unit)?)

    private lateinit var notices: LinearLayout
    private var shown: List<Pair<Notice, TextView>> = emptyList()
    private lateinit var list: LinearLayout
    private lateinit var searchBox: View
    private lateinit var search: EditText
    private var query = ""
    private var view: View? = null
    private var loadSeq = 0
    /** True once the first load has rendered (tests wait for it). */
    var loaded = false; private set

    override fun createView(): View = view ?: ui.scrollColumn(ui.t.bg) {
        notices = LinearLayout(activity).apply { orientation = LinearLayout.VERTICAL }.also { addView(it) }
        searchBox = searchBox().also { addView(it) }
        list = LinearLayout(activity).apply { orientation = LinearLayout.VERTICAL }.also { addView(it) }
    }.first.also { v -> view = v; RetryUi.watch(activity, v) { load() } }

    val problems = HomeNotices(activity, ui, ::setNotices)

    override fun actions() = listOf(DevUi.TopAction(R.drawable.ic_scr_snippet, "Notes") { activity.startActivity(Intent(activity, NotesActivity::class.java)) })

    override fun onShow() { load(); problems.start() }

    override fun onHide() = problems.stop()

    /** A5: History's search field, slimmer, with a × that clears it. Hidden until there is something to search. */
    private fun searchBox(): View = with(ui) {
        lateinit var clear: View
        val holder = LinearLayout(activity)
        search = holder.searchField(SEARCH, query) { q -> query = q; clear.visibility = if (q.isBlank()) View.GONE else View.VISIBLE; load(purge = false) }.apply {
            minHeight = dp(48); minimumHeight = dp(48)
            setPaddingRelative(dp(16), dp(4), dp(52), dp(4))
            // Hebrew queries type and read right to left.
            textDirection = View.TEXT_DIRECTION_FIRST_STRONG
        }
        holder.removeView(search)
        clear = iconButton(R.drawable.ic_lw_close, CLEAR, p.muted) { search.setText("") }.apply { visibility = View.GONE }
        FrameLayout(activity).apply {
            visibility = View.GONE
            addView(search, FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT))
            addView(clear, FrameLayout.LayoutParams(dp(48), dp(48), Gravity.END or Gravity.CENTER_VERTICAL))
            layoutParams = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply { topMargin = dp(4); bottomMargin = dp(8) }
        }
    }

    fun setNotices(items: List<Notice>): Unit = with(ui) {
        if (view == null) createView()
        // Only a text changed (a download's percent): the views stay, and with them TalkBack's place.
        if (items.isNotEmpty() && items.map { it.lead to it.button } == shown.map { (n, _) -> n.lead to n.button }) {
            shown = items.zip(shown) { n, (old, tv) -> if (n.text != old.text) tv.text = calloutText(n.text, n.lead); n to tv }
            return@with
        }
        notices.removeAllViews()
        shown = items.mapIndexed { i, n ->
            val tv = notices.callout(n.text, n.lead.ifEmpty { null }).apply {
                isFocusable = true
                minHeight = dp(48)
                if (n.onClick != null) { foreground = ripple(null, 16); setOnClickListener { shown[i].first.onClick?.invoke() } }
            }
            if (n.button != null) notices.chipRow(chip(n.button) { shown[i].first.onButton() }.apply { contentDescription = "${n.button}: ${n.lead}" })
            n to tv
        }
    }

    /** [purge]: drop rows past retention first; skipped when only the search query changed. */
    private fun load(purge: Boolean = true) {
        val seq = ++loadSeq
        thread(name = "home-load") {
            val retention = app.settings.load().retention
            val q = query
            // A search covers what History lists, not just Home's recent rows; Home still draws at most HOME_LIMIT.
            val found = runCatching {
                if (purge) app.history.purge(retention)
                if (q.isBlank()) app.history.recent(ShellPages.HOME_LIMIT) else HistoryView.filter(app.history.recent(), q)
            }.getOrDefault(emptyList())
            val capped = q.isNotBlank() && found.size > ShellPages.HOME_LIMIT
            val rows = found.take(ShellPages.HOME_LIMIT)
            val ids = rows.map { it.id }
            val audio = runCatching { app.history.withAudio(ids) }.getOrDefault(emptySet())
            val versions = runCatching { app.history.versionsFor(ids) }.getOrDefault(emptyMap())
            activity.runOnUiThread {
                if (activity.isFinishing || activity.isDestroyed || seq != loadSeq) return@runOnUiThread
                this.audio = audio; this.versions = versions
                render(rows, retention, q, capped)
            }
        }
    }

    /** D35: rows whose recording is kept, and the versions of retried rows (from the last load). */
    private var audio: Set<Long> = emptySet()
    private var versions: Map<Long, List<HistoryVersion>> = emptyMap()

    private fun time(r: HistoryRow) = DateFormat.getTimeFormat(activity).format(Date(r.createdAt))

    private fun render(rows: List<HistoryRow>, retention: dev.murmur.data.Retention, q: String, capped: Boolean): Unit = with(ui) {
        if (view == null) createView()
        list.removeAllViews()
        loaded = true
        val searching = q.isNotBlank()
        searchBox.visibility = if (rows.isEmpty() && !searching) View.GONE else View.VISIBLE
        if (rows.isEmpty() && searching) {
            list.addView(tv(HistoryPages.empty(retention, q, 1).title, TypeScale.SUB, p.muted).apply {
                gravity = Gravity.CENTER; setPadding(0, dp(24), 0, dp(24)); textDirection = View.TEXT_DIRECTION_FIRST_STRONG
            })
            return@with
        }
        if (rows.isEmpty()) {
            val e = HistoryPages.empty(retention, "", 0)
            list.card { emptyState(e.title, e.hint) }
            return@with
        }
        val now = System.currentTimeMillis()
        val usual = ShellPages.usualRoute(rows)
        for (g in HistoryPages.groupByDay(rows, now)) {
            list.heading(g.label)
            for (r in g.rows) list.historyCard(r, now, usual)
        }
        // A5: the rest live in History; a search covers them unless its results were cut at HOME_LIMIT.
        if (!searching || capped) list.navRow(null, OLDER) { activity.startActivity(Intent(activity, HistoryActivity::class.java)) }
    }

    private fun route(r: HistoryRow): DevUi.Route? = when (ShellPages.route(r)) {
        ShellPages.RouteKind.PHONE -> DevUi.Route.PHONE
        ShellPages.RouteKind.SERVER -> DevUi.Route.SERVER
        ShellPages.RouteKind.CLOUD -> DevUi.Route.CLOUD
        null -> null
    }

    private fun LinearLayout.historyCard(r: HistoryRow, now: Long, usual: ShellPages.RouteKind?): Unit = with(ui) {
        val text = ShellPages.cardText(r)
        val whenText = ShellPages.cardTime(r.createdAt, now, time(r))
        // A4: the route tag only when it is not the usual one.
        val rt = route(r)?.takeIf { ShellPages.route(r) != usual }
        val notInserted = HistoryPages.notInserted(r)
        val meta = listOfNotNull(whenText, rt?.label, if (notInserted) "Not inserted" else null).joinToString(", ")
        val textView = tv(text, TypeScale.ROW, p.text).apply { importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO }
        fun quiet(v: View) = v.apply { importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO }
        fun gap() = LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply { marginStart = dp(8) }
        lateinit var more: View
        more = iconButton(R.drawable.ic_lw_more, "More actions for dictation from $whenText") { menu(r, more) }
        // A4: tapping the card copies; one TalkBack stop "text. 9:37am, Murmur server" with the click read as "Copy", ⋮ its own stop.
        val card = LinearLayout(activity).apply {
            orientation = LinearLayout.VERTICAL
            background = rounded(p.surface, 24)
            foreground = ripple(null, 24)
            setPadding(dp(20), dp(14), dp(8), dp(4))
            isClickable = true; isFocusable = true
            contentDescription = "$text. $meta"
            setOnClickListener { copy(HistoryPages.copyText(r)) }
            accessibilityDelegate = object : View.AccessibilityDelegate() {
                override fun onInitializeAccessibilityNodeInfo(host: View, info: AccessibilityNodeInfo) {
                    super.onInitializeAccessibilityNodeInfo(host, info)
                    info.addAction(AccessibilityNodeInfo.AccessibilityAction(AccessibilityNodeInfo.ACTION_CLICK, "Copy"))
                }
            }
            addView(textView, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply { marginEnd = dp(12) })
            addView(LinearLayout(activity).apply {
                orientation = LinearLayout.HORIZONTAL; gravity = Gravity.CENTER_VERTICAL
                addView(quiet(tv(whenText, 14f, p.muted)))
                if (r.id in app.retrying.value) addView(quiet(tv("Retrying…", 14f, p.muted, TypeScale.W_MEDIUM)), gap())
                if (rt != null) addView(quiet(routeTag(rt)), gap())
                if (notInserted) addView(quiet(tv("Not inserted", 14f, p.danger, TypeScale.W_MEDIUM)), gap())
                addView(View(activity), LinearLayout.LayoutParams(0, 1, 1f))
                addView(more)
            }, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT))
        }
        versionPills(versions[r.id].orEmpty(), textView, text) { shown -> card.contentDescription = "$shown. $meta" }?.let {
            card.addView(it, 1, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply { topMargin = dp(10) })
        }
        addView(card, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply { topMargin = dp(6); bottomMargin = dp(6) })
    }

    private fun menu(r: HistoryRow, anchor: View) {
        val items = RetryLogic.menu(r, r.id in audio)
        PopupMenu(activity, anchor).apply {
            items.forEachIndexed { i, item ->
                menu.add(0, item.ordinal, i, item.label).isEnabled = item != RetryLogic.MenuItem.RETRY || r.id !in app.retrying.value
            }
            setOnMenuItemClickListener {
                when (RetryLogic.MenuItem.entries[it.itemId]) {
                    RetryLogic.MenuItem.DETAILS -> HistoryActivity.open(activity, r.id)
                    RetryLogic.MenuItem.RETRY -> RetryUi.start(activity, r.id)
                    RetryLogic.MenuItem.DELETE -> delete(r)
                }
                true
            }
        }.show()
    }

    companion object {
        /** A5: the row that ends the Home list and opens History. */
        const val OLDER = "Older dictations"
        /** A5: the search field's hint and TalkBack label, and its clear button. */
        const val SEARCH = "Search dictations"
        const val CLEAR = "Clear search"
        /** Tapping a card without text: "(no speech)" or a failed dictation. */
        const val NOTHING = "Nothing to copy"
    }

    /** A sensitive clip, removed again after a minute (same as History). */
    private fun copy(text: String) {
        if (text.isBlank()) { Toast.makeText(activity, NOTHING, Toast.LENGTH_SHORT).show(); return }
        app.clipboard.copy(text)
        Toast.makeText(activity, "Copied (cleared after 1 minute)", Toast.LENGTH_SHORT).show()
        ui.announce("Copied")
    }

    private fun delete(r: HistoryRow) {
        ui.confirm("Delete this dictation?", "It is removed from this phone.", "Delete", onYes = {
            thread(name = "home-delete") {
                app.history.delete(r.id)
                activity.runOnUiThread { ui.announce("Deleted"); load() }
            }
        })
    }
}
