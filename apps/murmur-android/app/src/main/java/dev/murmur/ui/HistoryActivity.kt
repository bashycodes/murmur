package dev.murmur.ui

import android.app.Activity
import android.content.Context
import android.content.Intent
import android.os.Bundle
import android.text.format.DateFormat
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.widget.ImageButton
import android.widget.LinearLayout
import android.widget.Toast
import dev.murmur.EngineHolder
import dev.murmur.MurmurApp
import dev.murmur.R
import dev.murmur.data.FunctionStatus
import dev.murmur.data.HistoryPages
import dev.murmur.data.HistoryRow
import dev.murmur.data.HistoryVersion
import dev.murmur.data.RetryLogic
import dev.murmur.ui.RetryUi.versionPills
import dev.murmur.data.HistoryView
import dev.murmur.data.Retention
import dev.murmur.data.SettingsPages
import dev.murmur.data.SettingsSummary
import dev.murmur.data.ShellPages
import dev.murmur.learn.HistoryCorrection
import dev.murmur.learn.Suggestion
import java.util.Date
import kotlin.concurrent.thread

/**
 * Local history (never leaves the device), one activity instance per page; the design's top bar
 * with back (no artboard of its own: it follows AndroidHome.dc.html's dictation cards):
 *   list    retention row (→ Settings → History), raw-transcript switch, search once the list is
 *           long, dictations grouped by day ([HistoryPages]) as cards: the text, time · app, route
 *           tag, outcome badge, version pills once retried, Copy and ⋮ (Open details, Retry with
 *           current settings while the recording is kept (D35), Delete); tapping a card opens its
 *           details, except a dictation that never reached its field ("Not inserted — tap to
 *           copy"), which copies; Clear all in the top bar
 *   detail  a one-line summary (what happened, how long), full text (+ raw transcript when it
 *           differs), Copy, Retry, earlier versions, what a plugin run did (D180: plugin, Auto's
 *           pick, AI engine, each step's outcome, time and fields), then folded "Technical details":
 *           when / app / result / per-stage timings (the device latency checklist in INSTALL.md
 *           reads them), how it was made (D131: models, level, style, language; rows not recorded
 *           are left out), Delete
 * [dev.murmur.data.HistoryStore] calls: purge on open, recent, delete, clear.
 */
class HistoryActivity : Activity() {
    private val app get() = MurmurApp.of(this)
    private lateinit var ui: DevUi
    private var rows: List<HistoryRow> = emptyList()
    private var loaded = false
    private var query = ""
    private var raw = false
    private var detailId: Long? = null
    private var clearButton: ImageButton? = null
    /** D35: rows whose recording is kept, and the versions of retried rows (from the last load). */
    private var audio: Set<Long> = emptySet()
    private var versions: Map<Long, List<HistoryVersion>> = emptyMap()
    private val watch = RetryUi.Watch(this) { load() }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        ui = DevUi(this)
        detailId = intent.getLongExtra(EXTRA_ID, -1).takeIf { it >= 0 }
        if (detailId != null) title = DETAIL_TITLE
    }

    override fun onResume() {
        super.onResume()
        load()
        watch.resume()
    }

    override fun onPause() {
        super.onPause()
        watch.pause()
    }

    private fun load() {
        thread(name = "history-load") {
            val retention = app.settings.load().retention
            app.history.purge(retention)
            val r = app.history.recent()
            val ids = r.map { it.id }
            val a = runCatching { app.history.withAudio(ids) }.getOrDefault(emptySet())
            val v = runCatching { app.history.versionsFor(ids) }.getOrDefault(emptyMap())
            runOnUiThread {
                if (isFinishing || isDestroyed) return@runOnUiThread
                rows = r; loaded = true; audio = a; versions = v
                val id = detailId
                if (id == null) renderList(retention) else r.firstOrNull { it.id == id }?.let(::renderDetail) ?: finish()
                clearButton?.let { it.isEnabled = rows.isNotEmpty(); it.alpha = if (rows.isNotEmpty()) 1f else 0.4f }
            }
        }
    }

    private fun time(r: HistoryRow) = time(r.createdAt)
    private fun time(ms: Long) = DateFormat.getTimeFormat(this).format(Date(ms))

    /** Sensitive clip, removed again after a minute. */
    private fun copy(text: String) {
        if (text.isBlank()) { Toast.makeText(this, HomeTab.NOTHING, Toast.LENGTH_SHORT).show(); return }
        app.clipboard.copy(text)
        Toast.makeText(this, "Copied (cleared after 1 minute)", Toast.LENGTH_SHORT).show()
        ui.announce("Copied")
    }

    private fun delete(r: HistoryRow, then: () -> Unit) {
        ui.confirm("Delete this dictation?", "It is removed from this phone.", "Delete", onYes = {
            thread { app.history.delete(r.id); runOnUiThread { rows = rows.filterNot { it.id == r.id }; ui.announce("Deleted"); then() } }
        })
    }

    // =====================================================================================
    // List
    // =====================================================================================

    private var groups: LinearLayout? = null

    private fun renderList(retention: Retention): Unit = with(ui) {
        rebuild(t.bg) {
            clearButton = topBar(
                LIST_TITLE, DevUi.TopNav.BACK, { finish() },
                actions = listOf(DevUi.TopAction(R.drawable.ic_lw_delete, CLEAR_ALL) { clearAll() }),
            ).actions.first()
            sectionLabel("STATUS")
            card {
                navRow(R.drawable.ic_set_history, "Keep dictations", SettingsSummary.history(retention)) {
                    SettingsActivity.open(this@HistoryActivity, SettingsPages.Page.HISTORY)
                }
                infoRow("Saved", HistoryPages.summary(rows.size, FunctionStatus.recordingsKept(app.settings.load(), app.dev.keepDebugAudio)))
            }
            card {
                toggleRow("Show the raw transcript", "What the speech engine heard, before cleanup and formatting", raw).onChange { on -> raw = on; fillGroups(retention) }
            }
            if (rows.size >= HistoryPages.SEARCH_FROM) searchField("Search transcripts", query) { q -> query = q; fillGroups(retention) }
            groups = LinearLayout(context).apply { orientation = LinearLayout.VERTICAL }.also { addView(it) }
        }
        fillGroups(retention)
    }

    private fun fillGroups(retention: Retention): Unit = with(ui) {
        val box = groups ?: return@with
        box.removeAllViews()
        val shown = HistoryView.filter(rows, query)
        if (shown.isEmpty()) {
            val e = HistoryPages.empty(retention, query, rows.size)
            box.card { emptyState(e.title, e.hint) }
            return@with
        }
        val now = System.currentTimeMillis()
        for (g in HistoryPages.groupByDay(shown, now)) {
            box.heading(g.label)
            for (r in g.rows) box.addView(dictationCard(r, now, retention))
        }
    }

    /**
     * AndroidHome.dc.html's dictation card: the text, "time · app" with the route tag and the
     * outcome badge, the not-inserted flag, then Copy and ⋮ (Open details, Delete). The text
     * block is one touch target and one TalkBack stop (with Copy / Delete as custom actions).
     */
    private fun dictationCard(r: HistoryRow, now: Long, retention: Retention): View = with(ui) {
        val text = HistoryPages.cardText(r, raw)
        val meta = HistoryPages.meta(r, ShellPages.cardTime(r.createdAt, now, time(r)))
        val route = routeOf(ShellPages.route(r))
        val outcome = HistoryView.label(r)
        val flag = HistoryPages.flag(r)
        val recover = HistoryPages.notInserted(r)
        val details = { open(this@HistoryActivity, r.id) }
        val remove = { delete(r) { fillGroups(retention) } }
        val card = itemCard()
        val textView = tv(text, TypeScale.ROW, p.text).apply { maxLines = 6; ellipsize = android.text.TextUtils.TruncateAt.END }
        val body = LinearLayout(this@HistoryActivity).apply {
            orientation = LinearLayout.VERTICAL
            minimumHeight = dp(48)
            background = ripple(null, 12)
            isClickable = true; isFocusable = true
            addView(textView)
            addView(LinearLayout(context).apply {
                orientation = LinearLayout.HORIZONTAL; gravity = Gravity.CENTER_VERTICAL
                addView(tv(meta, 14f, p.muted).apply { maxLines = 1; ellipsize = android.text.TextUtils.TruncateAt.END },
                    LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f).apply { marginEnd = dp(8) })
                if (route != null) addView(routeTag(route), LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply { marginEnd = dp(6) })
                addView(badge(outcome))
            }, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply { topMargin = dp(10) })
            if (flag != null) addView(tv(flag, 14f, p.danger, TypeScale.W_MEDIUM).apply { setPadding(0, dp(6), 0, 0) })
            for (i in 0 until childCount) getChildAt(i).importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS
            contentDescription = HistoryPages.cardDescription(text, meta, route?.label, outcome, flag)
            setOnClickListener { if (recover) copy(HistoryPages.copyText(r)) else details() }
            customActions(this, listOf(
                if (recover) "Open details" to details else "Copy" to { copy(HistoryPages.copyText(r)) },
                "Delete" to remove,
            ))
        }
        card.addView(body)
        // The raw-transcript view shows what the engine heard; versions are about the shown text.
        if (!raw) versionPills(versions[r.id].orEmpty(), textView, text) { shown ->
            body.contentDescription = HistoryPages.cardDescription(shown, meta, route?.label, outcome, flag)
        }?.let { card.addView(it, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply { topMargin = dp(10) }) }
        val whenText = ShellPages.cardTime(r.createdAt, now, time(r))
        val more = RetryLogic.menu(r, r.id in audio).filter { it != RetryLogic.MenuItem.RETRY || r.id !in app.retrying.value }.map {
            it.label to when (it) {
                RetryLogic.MenuItem.DETAILS -> details
                RetryLogic.MenuItem.RETRY -> { { RetryUi.start(this@HistoryActivity, r.id) } }
                RetryLogic.MenuItem.DELETE -> remove
            }
        }
        card.addView(cardActions(
            copyPill("Copy dictation from $whenText") { copy(HistoryPages.copyText(r)) },
            moreButton("More actions for dictation from $whenText", more),
        ))
        card
    }

    // =====================================================================================
    // Detail
    // =====================================================================================

    private fun renderDetail(r: HistoryRow): Unit = with(ui) {
        rebuild {
            topBar(DETAIL_TITLE, DevUi.TopNav.BACK, { finish() })
            val trace = dev.murmur.data.PluginTrace.parse(r.pluginTrace)
            note(HistoryPages.summary(r, trace), p.text, 17f)
            if (HistoryPages.notInserted(r)) {
                banner().show(
                    listOfNotNull("Not inserted. Copy it and paste it yourself.", HistoryPages.reason(r)).joinToString(" "),
                    Tone.WARN,
                )
            }
            if (r.isCommand) {
                // Command Mode: what was said, what it acted on, what came back.
                sectionLabel("INSTRUCTION")
                card { selectableText(HistoryView.text(r, raw = true)) }
                sectionLabel(if (r.commandOriginal != null) "ORIGINAL SELECTION" else "ORIGINAL")
                card { selectableText(r.commandOriginal ?: "(nothing selected: written at the cursor)", 14f, p.muted) }
                sectionLabel(if (r.inserted) "RESULT (REPLACED THE SELECTION)" else "RESULT")
                card { selectableText(HistoryView.text(r, raw = false)) }
            } else if (r.transformed != null) {
                // D90: what was typed (the translation), then the dictation it came from.
                sectionLabel((r.transform ?: "Transform").uppercase() + if (r.inserted) " (INSERTED)" else "")
                card { selectableText(r.transformed) }
                sectionLabel("DICTATION")
                card { selectableText(HistoryView.text(r, raw = false), 14f, p.muted) }
            } else {
                sectionLabel(if (r.inserted) "INSERTED TEXT" else "TEXT")
                card { selectableText(HistoryView.text(r, raw = false)) }
            }
            if (!r.isCommand && HistoryView.hasRawVariant(r)) {
                sectionLabel("RAW TRANSCRIPT")
                card { selectableText(HistoryView.text(r, raw = true), 14f, p.muted) }
            }
            action("Copy", DevUi.Style.PRIMARY) { copy(HistoryPages.copyText(r)) }
            if (!r.isCommand && HistoryPages.hasText(r)) action(CORRECT) { correct(r) }
            if (HistoryPages.notInserted(r)) action(REINSERT) { offerInsert(r) }
            if (RetryLogic.canRetry(r, r.id in audio)) {
                if (r.id in app.retrying.value) note("Retrying with your current settings…")
                else action(RetryLogic.RETRY_LABEL) { RetryUi.start(this@HistoryActivity, r.id) }
            }
            val earlier = versions[r.id].orEmpty().dropLast(1)
            if (earlier.isNotEmpty()) {
                sectionLabel("EARLIER VERSIONS")
                card {
                    for (v in earlier.asReversed()) {
                        infoRow(if (v.n == 0) "Version 0 (original)" else "Version ${v.n}", time(v.createdAt))
                        selectableText(v.shown, 14f, p.muted)
                    }
                }
            }
            trace?.let { t ->
                sectionLabel(PLUGIN_RUN)
                card { for ((k, v) in HistoryPages.pluginRun(t)) infoRow(k, v) }
            }
            // A15: the rest stays folded; most visits only need the summary above.
            card {
                expandRow(null, TECHNICAL, "") {
                    infoRow("When", DateFormat.getLongDateFormat(this@HistoryActivity).format(Date(r.createdAt)) + ", " + time(r))
                    infoRow("App", HistoryPages.app(r))
                    infoRow("Result", listOfNotNull(HistoryPages.badge(r), dev.murmur.data.LlmOutcome.label(r.cleanupReason, r.llmMs)).joinToString(" · "))
                    if (!HistoryPages.pluginRan(r)) infoRow("Inserted", if (r.inserted) "Yes" else "No")
                    HistoryPages.timings(r).takeIf { it.isNotEmpty() }?.let { infoRow("Timings", it) }
                    for ((k, v) in HistoryPages.details(r)) infoRow(k, v)
                }
            }
            action("Delete dictation", DevUi.Style.DANGER) { delete(r) { finish() } }
        }
    }

    /**
     * D68 "Correct the text": edit the dictation's text. The correction is kept as the next
     * version (like a retry); learn-from-edits turns the changed words into Dictionary
     * suggestions, and a word changed to a capitalised name is offered for the dictionary now.
     */
    private fun correct(r: HistoryRow) {
        val before = HistoryView.text(r, raw = false)
        val edit = android.widget.EditText(this).apply {
            setText(before); isSingleLine = false; minLines = 3; setSelection(text.length)
            contentDescription = CORRECT_TITLE
        }
        val box = android.widget.FrameLayout(this).apply { setPadding(ui.dp(20), ui.dp(8), ui.dp(20), 0); addView(edit) }
        android.app.AlertDialog.Builder(this)
            .setTitle(CORRECT_TITLE)
            .setView(box)
            .setNegativeButton("Cancel", null)
            .setPositiveButton("Save") { _, _ -> saveCorrection(r, before, edit.text.toString().trim()) }
            .show()
    }

    private fun saveCorrection(r: HistoryRow, before: String, after: String) {
        thread(name = "history-correct") {
            val saved = runCatching { app.history.applyCorrection(r.id, after) }
            val old = saved.getOrNull()
            var names = emptyList<Suggestion>()
            var learned = false
            if (old != null) {
                // The core runs learn-from-edits; without a loaded engine the words are not learned (said below).
                val core = (app.engine.state.value as? EngineHolder.State.Ready)?.core
                if (core != null) {
                    learned = true
                    app.suggestions.update { cur ->
                        val l = HistoryCorrection.learn(
                            before, after, cur, app.dictationDictionary(), r.appId.orEmpty(), System.currentTimeMillis(), core::learnEdit,
                        )
                        names = l.names
                        l.next
                    }
                }
                app.historyRevision.value = app.historyRevision.value + 1
            }
            val error = saved.exceptionOrNull()
            val (message, warn) = correctionMessage(error, saved = old != null, learned = learned)
            runOnUiThread {
                if (isFinishing || isDestroyed) return@runOnUiThread
                if (warn) Toast.makeText(this, message, Toast.LENGTH_LONG).show()
                ui.announce(message)
                load()
                offerNames(names)
            }
        }
    }

    /** D68: offer each name in turn; Back leaves the rest under Dictionary → Suggestions. */
    private fun offerNames(names: List<Suggestion>) {
        val s = names.firstOrNull() ?: return
        SuggestionDialog.offerName(this, s) {
            if (it.isNotEmpty()) ui.announce(it)
            offerNames(names.drop(1))
        }
    }

    /**
     * "Insert with the bubble": this page has no field to type into, so the text cannot go in
     * from here. It arms the bubble's ✓ insert instead (same path as a not-inserted dictation:
     * the field focused when ✓ is tapped, never a protected one); the user goes back to the app,
     * taps the field and then ✓. Needs the running service (the bubble lives there).
     */
    private fun offerInsert(r: HistoryRow) {
        if (!dev.murmur.service.MurmurService.running) {
            Toast.makeText(this, REINSERT_NEEDS_SERVICE, Toast.LENGTH_LONG).show()
            return
        }
        startService(
            Intent(this, dev.murmur.service.MurmurService::class.java)
                .setAction(dev.murmur.service.MurmurService.ACTION_OFFER_INSERT)
                .putExtra(dev.murmur.service.MurmurService.EXTRA_HISTORY_ID, r.id),
        )
    }

    // ---- top bar ----

    private fun clearAll() {
        if (loaded && rows.isEmpty()) return
        ui.confirm("Delete all history?", "Every saved dictation is deleted from this phone.", "Delete all", onYes = {
            thread { app.history.clear(); runOnUiThread { ui.announce("History cleared"); load() } }
        })
    }

    companion object {
        const val EXTRA_ID = "id"
        const val REINSERT = "Insert with the bubble"
        /** D68: the detail page's correction action and its dialog's title. */
        const val CORRECT = "Correct the text"
        const val CORRECT_TITLE = "Correct this dictation"
        const val CORRECT_FAILED = "Couldn't save the correction"
        const val CORRECT_SAVED = "Correction saved"
        const val CORRECT_UNCHANGED = "Nothing changed"

        /**
         * D68: what a saved correction tells the user, and whether it also needs a toast (a failed
         * save, or words not learned because the engine isn't Ready) beyond the TalkBack line.
         */
        fun correctionMessage(error: Throwable?, saved: Boolean, learned: Boolean): Pair<String, Boolean> = when {
            error != null -> (CORRECT_FAILED + (error.message?.let { ": $it" } ?: "")) to true
            !saved -> CORRECT_UNCHANGED to false
            !learned -> CORRECT_NOT_LEARNED to true
            else -> CORRECT_SAVED to false
        }
        const val CORRECT_NOT_LEARNED = "Correction saved. Words not learned: engine not loaded."
        const val REINSERT_NEEDS_SERVICE = "Turn on the bubble first (menu → Start / show bubble), then try again"
        const val LIST_TITLE = "History"
        const val DETAIL_TITLE = "Dictation"
        /** D180: the detail page's section for what a plugin run did. */
        const val PLUGIN_RUN = "PLUGIN RUN"
        /** A15: the detail page's folded section with when, app, timings and models. */
        const val TECHNICAL = "Technical details"
        /** The top bar's Clear all button (TalkBack label). */
        const val CLEAR_ALL = "Clear all history"

        fun detailIntent(c: Context, id: Long): Intent = Intent(c, HistoryActivity::class.java).putExtra(EXTRA_ID, id)

        fun open(c: Context, id: Long) = c.startActivity(detailIntent(c, id))
    }
}
