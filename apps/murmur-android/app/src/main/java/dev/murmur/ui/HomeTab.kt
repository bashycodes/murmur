package dev.murmur.ui

import android.annotation.SuppressLint
import android.app.Activity
import android.content.Context
import android.content.Intent
import android.os.Bundle
import android.os.Parcelable
import android.text.SpannableStringBuilder
import android.text.Spanned
import android.text.TextUtils
import android.text.format.DateFormat
import android.text.style.ForegroundColorSpan
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.view.accessibility.AccessibilityNodeInfo
import android.view.accessibility.AccessibilityNodeInfo.AccessibilityAction
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import android.widget.Toast
import dev.murmur.MurmurApp
import dev.murmur.R
import dev.murmur.core.CommitStatus
import dev.murmur.data.HistoryPages
import dev.murmur.data.HistoryRow
import dev.murmur.data.Retention
import dev.murmur.data.RetryLogic
import dev.murmur.data.ShellPages
import java.time.LocalDate
import java.time.ZoneId
import java.util.Date
import kotlin.concurrent.thread

/**
 * Home tab: every saved dictation as a card, grouped by day, read [PAGE] at a time while scrolling. A tap copies
 * the text (a failed one is tried again), the chevron opens the dictation ([HistoryActivity]). Above them at most
 * one problem and the update line ([HomeNotices]), and a search over all of them. Reloads on every [onShow].
 */
internal class HomeTab(private val activity: Activity, private val ui: DevUi) : ShellTab {
    private val app get() = MurmurApp.of(activity)
    override val title = ShellPages.APP_NAME

    /** A peach notice above the cards: a tap on the text runs [onClick] (null = it only says something), [button] runs [onButton]. */
    class Notice(
        val text: String, val lead: String = "", val button: String? = null, val onButton: () -> Unit = {},
        /** The button takes something back: it looks quieter. */
        val undo: Boolean = false, val onClick: (() -> Unit)? = null,
    ) {
        /** What the views are built from; the text alone can change in place. */
        val look get() = listOf(lead, button, undo, onClick != null)
    }

    private lateinit var scroll: ScrollView
    private lateinit var notices: LinearLayout
    private var shown: List<Pair<Notice, TextView>> = emptyList()
    private lateinit var list: CardList
    private lateinit var searchBox: View
    private lateinit var search: EditText
    private var query = ""
    private var view: View? = null
    /** The newest [load]; one before it is no longer read or drawn. */
    @Volatile private var loadSeq = 0
    /** [load] runs: [rows] are about to be others, so no page is added to them. */
    private var loading = false
    private val reading = Any()
    private val typed = Runnable { load(purge = false) }
    /** True once the first load has rendered (tests wait for it). */
    var loaded = false; private set

    override fun createView(): View = view ?: ui.scrollColumn(ui.t.bg) {
        notices = LinearLayout(activity).apply { orientation = LinearLayout.VERTICAL }.also { addView(it) }
        searchBox = searchBox().also { addView(it) }
        list = CardList(activity).also { addView(it) }
    }.first.also { v ->
        view = v; scroll = v
        v.setOnScrollChangeListener { _, _, _, _, _ -> loadMoreAtTheEnd() }
        RetryUi.watch(activity, v) { load() }
    }

    val problems = HomeNotices(activity, ui, ::setNotices)

    override fun actions() = listOf(DevUi.TopAction(R.drawable.ic_scr_snippet, "Notes") { activity.startActivity(Intent(activity, NotesActivity::class.java)) })

    override fun onShow() { load(); problems.start() }

    override fun onHide() = problems.stop()

    /** A5: a slim search field with a × that clears it. Hidden until there is something to search. */
    private fun searchBox(): View = with(ui) {
        lateinit var clear: View
        // Room for the × only while it is there: at the largest font the hint needs the whole width.
        fun EditText.pad() = setPaddingRelative(dp(16), dp(4), if (query.isBlank()) dp(8) else dp(52), dp(4))
        val holder = LinearLayout(activity)
        search = holder.searchField(SEARCH, query) { q -> query = q; search.pad(); clear.visibility = if (q.isBlank()) View.GONE else View.VISIBLE; scroll.removeCallbacks(typed); scroll.postDelayed(typed, TYPED_MS) }.apply {
            minHeight = dp(48); minimumHeight = dp(48)
            pad()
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

    // ---- notices ----

    fun setNotices(items: List<Notice>) {
        if (view == null) createView()
        // Only a text changed (a download's percent): the views stay, and with them TalkBack's place.
        if (items.map { it.look } == shown.map { (n, _) -> n.look }) {
            shown = items.zip(shown) { n, (old, tv) -> if (n.text != old.text) tv.text = ui.calloutText(n.text, n.lead); n to tv }
            return
        }
        notices.removeAllViews()
        shown = items.mapIndexed { i, n -> n to noticeView(n) { shown[i].first } }
    }

    /** [now]: the notice as it is when the tap comes. */
    private fun noticeView(n: Notice, now: () -> Notice): TextView = with(ui) {
        val text = tv(calloutText(n.text, n.lead), TypeScale.SUB, t.onPeach).apply {
            isFocusable = true
            minHeight = dp(48); gravity = Gravity.CENTER_VERTICAL
            setPadding(dp(16), dp(12), dp(16), dp(12))
            if (n.onClick != null) {
                foreground = ripple(null, 16)
                setOnClickListener { now().onClick?.invoke() }
                // runCatching: JVM unit tests run without packaged resources.
                val arrow = runCatching { activity.getDrawable(R.drawable.ic_lw_chevron)?.mutate()?.apply { setTint(t.onPeach) } }.getOrNull()
                setCompoundDrawablesRelativeWithIntrinsicBounds(null, null, arrow, null)
                compoundDrawablePadding = dp(12)
            }
        }
        val box = LinearLayout(activity).apply {
            orientation = LinearLayout.VERTICAL
            background = rounded(t.peach, 16)
            addView(text, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT))
            if (n.button != null) {
                val press = { now().onButton() }
                val b = if (n.undo) outlinedButton(n.button, onClick = press).apply { background = ripple(outlined(p.surface, 10), 10) } else filledButton(n.button, press)
                b.textSize = TypeScale.BUTTON
                b.setPadding(dp(16), 0, dp(16), 0)
                b.contentDescription = "${n.button}: ${n.lead.ifEmpty { n.text }}"
                addView(b, LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply { marginStart = dp(16); marginEnd = dp(16); bottomMargin = dp(14) })
            }
        }
        notices.addView(box, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply { topMargin = dp(4); bottomMargin = dp(8) })
        text
    }

    // ---- loading ----

    /** The loaded rows, those of them whose recording is kept (D35), and whether older ones follow. */
    private var rows: List<HistoryRow> = emptyList()
    private var audio: Set<Long> = emptySet()
    private var more = false
    private var loadingMore = false
    /** The search [rows] were found with. */
    private var rowsQuery = ""

    /** What a time is written with. */
    private data class Clock(val today: LocalDate, val zone: ZoneId, val hours24: Boolean)
    /** All that the list is drawn from, and all that one card is. */
    private data class Look(
        val rows: List<HistoryRow>, val audio: Set<Long>, val query: String, val retention: Retention, val retrying: Set<Long>, val clock: Clock,
    )
    private data class Card(val row: HistoryRow, val audio: Boolean, val retrying: Boolean, val route: DevUi.Route?, val clock: Clock)
    private var drawn: Look? = null
    /** The views in the list: a heading by its text, a card by its [Card]. */
    private var cards: Map<Any, View> = emptyMap()

    private fun look(retention: Retention) =
        Look(rows, audio, rowsQuery, retention, app.retrying.value, Clock(LocalDate.now(), ZoneId.systemDefault(), DateFormat.is24HourFormat(activity)))

    private fun page(q: String, before: HistoryRow?, limit: Int = PAGE) =
        if (q.isEmpty()) app.history.page(before, limit) else app.history.search(q, before, limit)

    private fun withAudio(found: List<HistoryRow>) = runCatching { app.history.withAudio(found.map { it.id }) }.getOrDefault(emptySet())

    private fun onUi(f: () -> Unit) = activity.runOnUiThread { if (!activity.isFinishing && !activity.isDestroyed) f() }

    /** As many rows as are shown now, so the page keeps its length. [purge]: drop rows past retention first; skipped when only the search changed. */
    private fun load(purge: Boolean = true) {
        val seq = ++loadSeq
        loading = true
        val q = query.trim()
        val count = if (q == rowsQuery) maxOf(PAGE, rows.size) else PAGE
        val until = place?.takeIf { q == rowsQuery || !loaded }?.at
        thread(name = "home-load") { synchronized(reading) {
            val retention = app.settings.load().retention
            if (purge) runCatching { app.history.purge(retention) }
            if (seq != loadSeq) return@thread
            val found = runCatching {
                var next = page(q, null, count)
                val all = ArrayList(next)
                var full = next.size >= count
                while (full && until != null && all.last().createdAt > until) {
                    next = page(q, all.last()); all += next; full = next.size >= PAGE
                }
                all to full
            }.getOrNull()
            val kept = withAudio(found?.first.orEmpty())
            onUi {
                if (seq != loadSeq) return@onUi
                loading = false
                if (loaded && q != rowsQuery) place = null
                loaded = true
                // Not readable now: the cards of before stay.
                if (found == null) return@onUi loadMoreAtTheEnd()
                rows = found.first; more = found.second; audio = kept; rowsQuery = q
                render(retention)
            }
        } }
    }

    private fun loadMoreAtTheEnd() {
        if (!more || loading || loadingMore || list.bottom - scroll.scrollY > 2 * scroll.height) return
        loadingMore = true
        val seq = loadSeq; val q = rowsQuery; val last = rows.last()
        thread(name = "home-more") {
            val next = runCatching { page(q, last) }.getOrNull()
            val kept = withAudio(next.orEmpty())
            onUi {
                loadingMore = false
                // Loaded again meanwhile: these rows may be in there.
                if (seq != loadSeq) return@onUi loadMoreAtTheEnd()
                if (next == null) return@onUi
                rows = rows + next; audio = audio + kept; more = next.size >= PAGE
                drawn = drawn?.let { look(it.retention) }
                cards()
                afterLayout()
            }
        }
    }

    // ---- cards ----

    private fun time(r: HistoryRow) = DateFormat.getTimeFormat(activity).format(Date(r.createdAt))

    /** The route most of the newest cards ran on. */
    private var usual: ShellPages.RouteKind? = null

    private fun render(retention: Retention): Unit = with(ui) {
        if (view == null) createView()
        val now = look(retention)
        // Nothing changed: the cards stay, and with them TalkBack's place.
        if (now == drawn) return@with loadMoreAtTheEnd()
        // New cards above, or a longer one: the card in view stays where it is.
        if (drawn?.query == rowsQuery && place == null) place = list.place()
        drawn = now
        searchBox.visibility = if (rows.isEmpty() && rowsQuery.isEmpty()) View.GONE else View.VISIBLE
        usual = ShellPages.usualRoute(rows.take(PAGE))
        cards()
        if (rows.isEmpty()) {
            val e = HistoryPages.empty(retention, rowsQuery, 1)
            if (rowsQuery.isEmpty()) list.card { emptyState(e.title, e.hint) }
            else list.addView(tv(e.title, TypeScale.SUB, p.muted).apply {
                gravity = Gravity.CENTER; setPadding(0, dp(24), 0, dp(24)); textDirection = View.TEXT_DIRECTION_FIRST_STRONG
            })
        }
        afterLayout()
    }

    /** The list as [drawn] has it; a card that still says the same stays, however long the list is. */
    // shortcut: cards are never recycled, a RecyclerView when someone scrolls through thousands.
    private fun cards(): Unit = with(ui) {
        val look = drawn ?: return
        val now = System.currentTimeMillis()
        val old = cards
        val new = LinkedHashMap<Any, View>()
        for (g in HistoryPages.groupByDay(rows, now)) {
            new[g.label] = old[g.label] ?: LinearLayout(activity).run { heading(g.label).also(::removeView) }
            for (r in g.rows) {
                // A4: the route tag only when it is not the usual one.
                val c = Card(r, r.id in look.audio, r.id in look.retrying, routeOf(ShellPages.route(r).takeIf { it != usual }), look.clock)
                new[c] = old[c] ?: card(c, now)
            }
        }
        cards = new
        val stay = new.values.toHashSet()
        for (i in list.childCount - 1 downTo 0) if (list.getChildAt(i) !in stay) list.removeViewAt(i)
        new.values.forEachIndexed { i, v ->
            if (list.getChildAt(i) === v) return@forEachIndexed
            if (v.parent != null) list.removeView(v)
            list.addView(v, i)
        }
    }

    /** Once the cards have their places: back to where the page was, and on to the next ones when the end is in view. */
    private fun afterLayout() {
        list.addOnLayoutChangeListener(object : View.OnLayoutChangeListener {
            override fun onLayoutChange(v: View, l: Int, t: Int, r: Int, b: Int, ol: Int, ot: Int, or: Int, ob: Int) {
                list.removeOnLayoutChangeListener(this)
                place?.let(list::scrollTo)
                place = null
                loadMoreAtTheEnd()
            }
        })
        list.requestLayout()
    }

    private fun card(c: Card, now: Long): View = with(ui) {
        val (r, audio, retrying, route) = c
        val text = HistoryPages.shown(r)
        val whenText = ShellPages.cardTime(r.createdAt, now, time(r))
        val flag = HistoryPages.flag(r)
        val canRetry = RetryLogic.canRetry(r, audio) && !retrying
        val failed = r.status == CommitStatus.ERROR.name && !HistoryPages.hasText(r)
        val open = { HistoryActivity.open(activity, r.id) }
        val retry = { RetryUi.start(activity, r.id) }
        val copy = { copy(HistoryPages.copyText(r)) }
        val (tapName, tap) = if (!failed) "Copy" to copy else if (canRetry) RetryLogic.RETRY_LABEL to retry else OPEN to open

        fun full() = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply { marginEnd = dp(12) }
        // One TalkBack stop, "text. 9:37am, Murmur server"; the chevron is its own.
        fun quiet(v: View) = v.apply { importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO }
        val meta = SpannableStringBuilder(whenText)
        if (retrying) meta.append(" · ").append(RETRYING)
        if (flag != null) meta.append(" · ").append(flag, ForegroundColorSpan(p.danger), Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
        LinearLayout(activity).apply {
            tag = r
            orientation = LinearLayout.VERTICAL
            background = rounded(p.surface, 24)
            foreground = ripple(null, 24)
            setPadding(dp(20), dp(14), dp(8), dp(4))
            layoutParams = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply { topMargin = dp(6); bottomMargin = dp(6) }
            addView(quiet(tv(text, TypeScale.ROW, p.text).apply { maxLines = MAX_LINES; ellipsize = TextUtils.TruncateAt.END }), full())
            if (failed && canRetry) addView(quiet(tv(TRY_AGAIN, TypeScale.ROW, p.muted)), full())
            addView(LinearLayout(activity).apply {
                gravity = Gravity.CENTER_VERTICAL
                addView(LinearLayout(activity).apply {
                    // One under the other when they would not fit beside each other.
                    val stacked = resources.configuration.fontScale > 1.3f || flag != null || retrying
                    orientation = if (stacked) LinearLayout.VERTICAL else LinearLayout.HORIZONTAL
                    setPadding(0, dp(8), 0, dp(8))
                    addView(quiet(tv(meta, 14f, p.muted)))
                    if (route != null) addView(quiet(routeTag(route)), LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply {
                        if (stacked) topMargin = dp(4) else marginStart = dp(8)
                    })
                }, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
                addView(iconButton(R.drawable.ic_lw_chevron, OPEN) { open() })
            }, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT))
            contentDescription = HistoryPages.cardDescription(text, whenText, route?.label, if (retrying) RETRYING else "", flag)
            isFocusable = true
            setOnClickListener { tap() }
            accessibilityDelegate = CardActions(tapName, listOfNotNull(
                ("Copy" to copy).takeIf { HistoryPages.copyText(r).isNotBlank() },
                (RetryLogic.RETRY_LABEL to retry).takeIf { canRetry },
                "Delete" to { delete(r) },
            ))
        }
    }

    /** What TalkBack offers on a card: the tap by its name, and [actions]. */
    private class CardActions(private val tap: String, private val actions: List<Pair<String, () -> Unit>>) : View.AccessibilityDelegate() {
        // Not View.generateViewId(): its small numbers can be one of Android's own actions (16 is the click).
        private val ids = actions.indices.map { 0x7e000001 + it }

        override fun onInitializeAccessibilityNodeInfo(host: View, info: AccessibilityNodeInfo) {
            super.onInitializeAccessibilityNodeInfo(host, info)
            info.addAction(AccessibilityAction(AccessibilityNodeInfo.ACTION_CLICK, tap))
            actions.forEachIndexed { i, a -> info.addAction(AccessibilityAction(ids[i], a.first)) }
        }

        override fun performAccessibilityAction(host: View, action: Int, args: Bundle?): Boolean {
            val a = actions.getOrNull(ids.indexOf(action)) ?: return super.performAccessibilityAction(host, action, args)
            a.second()
            return true
        }
    }

    /** A sensitive clip, removed again after a minute. */
    private fun copy(text: String) {
        if (text.isBlank()) { Toast.makeText(activity, NOTHING, Toast.LENGTH_SHORT).show(); return }
        app.clipboard.copy(text)
        Toast.makeText(activity, COPIED, Toast.LENGTH_SHORT).show()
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

    // ---- the place in the list ----

    /** The card at the top of the screen, by its time, and how far it is scrolled past. */
    private class Place(val at: Long, val past: Int)

    /** Where the page goes once the cards are drawn; null = it stays. */
    private var place: Place? = null

    /**
     * The cards. They load after Android has brought the scroll position back, so the place in them and the search
     * are saved here; one shell has one of these, so its id is unique.
     */
    @SuppressLint("ViewConstructor")
    private inner class CardList(c: Context) : LinearLayout(c) {
        init { id = android.R.id.list; orientation = VERTICAL }

        /** Null at the top: new dictations show there. */
        fun place(): Place? {
            if (scroll.scrollY == 0) return null
            val v = (0 until childCount).map(::getChildAt).firstOrNull { it.tag is HistoryRow && top + it.bottom > scroll.scrollY } ?: return null
            return Place((v.tag as HistoryRow).createdAt, scroll.scrollY - top - v.top)
        }

        fun scrollTo(p: Place) {
            val v = (0 until childCount).map(::getChildAt).firstOrNull { (it.tag as? HistoryRow)?.let { r -> r.createdAt <= p.at } == true } ?: return
            scroll.scrollTo(0, top + v.top + p.past)
        }

        override fun onSaveInstanceState(): Parcelable = Bundle().apply {
            putParcelable("super", super.onSaveInstanceState())
            putString("query", query)
            (place ?: place())?.let { putLong("at", it.at); putInt("past", it.past) }
        }

        @Suppress("DEPRECATION")
        override fun onRestoreInstanceState(state: Parcelable?) {
            val b = state as? Bundle ?: return super.onRestoreInstanceState(state)
            super.onRestoreInstanceState(b.getParcelable("super"))
            b.getString("query")?.ifEmpty { null }?.let(search::setText)
            if (b.containsKey("at")) place = Place(b.getLong("at"), b.getInt("past"))
        }
    }

    companion object {
        /** Cards read at once. */
        const val PAGE = 100
        const val MAX_LINES = 6
        /** A search starts when nothing was typed for this long: each one reads every row. */
        const val TYPED_MS = 150L
        /** A5: the search field's hint and TalkBack label, and its clear button. */
        const val SEARCH = "Search dictations"
        const val CLEAR = "Clear search"
        /** A card's one icon (its name for TalkBack), and a failed card's second line. */
        const val OPEN = "Open dictation"
        const val TRY_AGAIN = "Tap to try again."
        const val RETRYING = "Retrying…"
        const val COPIED = "Copied (cleared after 1 minute)"
        /** Tapping a card without text: "(no speech)". */
        const val NOTHING = "Nothing to copy"
    }
}
