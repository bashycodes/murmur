package dev.murmur.ui

import android.app.Activity
import android.content.Context
import android.content.Intent
import android.os.Bundle
import android.text.Editable
import android.text.InputType
import android.text.TextWatcher
import android.text.format.DateFormat
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.view.WindowInsets
import android.view.WindowManager
import android.view.accessibility.AccessibilityNodeInfo
import android.widget.Button
import android.widget.EditText
import android.widget.LinearLayout
import android.widget.Toast
import dev.murmur.EngineHolder
import dev.murmur.MurmurApp
import dev.murmur.R
import dev.murmur.data.AppStyles
import dev.murmur.data.HistoryPages
import dev.murmur.data.HistoryRow
import dev.murmur.data.HistoryVersion
import dev.murmur.data.HistoryView
import dev.murmur.data.PluginTrace
import dev.murmur.data.RetryLogic
import dev.murmur.data.ShellPages
import dev.murmur.data.WritingStyle
import dev.murmur.learn.HistoryCorrection
import dev.murmur.learn.Suggestion
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import java.util.Date
import kotlin.concurrent.thread

/**
 * One saved dictation, by its row id ([detailIntent]): the text (a tap or Edit changes it, D68), Copy and Retry (D35), the
 * app's writing style, then what was heard, the earlier versions, what a plugin run did (D180) and how it was made
 * (D131; the device latency checklist in INSTALL.md reads the timings). A translated row (D90) shows the
 * translation; what was said is below it, and only that can be corrected. Without an id it opens Home, which lists them.
 */
class HistoryActivity : Activity() {
    private val app get() = MurmurApp.of(this)
    private lateinit var ui: DevUi
    private val id get() = intent.getLongExtra(EXTRA_ID, -1)
    private val watch = RetryUi.Watch(this) { load() }

    private var row: HistoryRow? = null
    /** D35: its recording is kept. */
    private var audio = false
    private var versions: List<HistoryVersion> = emptyList()

    /** The text while it is edited; null = it is not. */
    private var draft: String? = null
    private var saving = false
    private var open: Set<String> = setOf(SAID, PLUGIN_RUN)
    private val sections = LinkedHashMap<String, DevUi.Expander>()
    /** Where the page goes once it is drawn; null = it stays. */
    private var scrollTo: Int? = null

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        ui = DevUi(this)
        title = DETAIL_TITLE
        if (id < 0) { startActivity(MainActivity.intent(this, ShellPages.Tab.HOME)); finish(); return }
        @Suppress("DEPRECATION") window.setSoftInputMode(WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE)
        savedInstanceState?.let {
            draft = it.getString(STATE_DRAFT)
            open = it.getStringArray(STATE_OPEN).orEmpty().toSet()
            scrollTo = it.getInt(STATE_SCROLL)
        }
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        outState.putString(STATE_DRAFT, draft)
        outState.putStringArray(STATE_OPEN, openNow().toTypedArray())
        outState.putInt(STATE_SCROLL, scrollTo ?: ui.currentScroll()?.scrollY ?: 0)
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
        if (id < 0) return
        thread(name = "history-load") {
            runCatching { app.history.purge(app.settings.load().retention) }
            val found = runCatching { Triple(app.history.row(id), app.history.hasAudio(id), app.history.versions(id)) }
            runOnUiThread {
                if (isFinishing || isDestroyed) return@runOnUiThread
                val (r, a, v) = found.getOrElse { if (row == null) finish(); return@runOnUiThread }
                if (r == null) return@runOnUiThread finish()
                val first = row == null
                row = r; audio = a; versions = v
                // A change being typed is not drawn over.
                if (first || draft == null) render(r)
            }
        }
    }

    // ---- the page ----

    /** "9:04 PM" stays on one line: Android's own space there, a plain or a narrow one, may break. */
    private fun time(ms: Long) = DateFormat.getTimeFormat(this).format(Date(ms)).replace(Regex("[ \u202f]"), "\u00a0")

    private fun openNow() = if (sections.isEmpty()) open else sections.filterValues { it.expanded }.keys + (open - sections.keys)

    private fun titleOf(r: HistoryRow, appName: String?): String {
        val day = Instant.ofEpochMilli(r.createdAt).atZone(ZoneId.systemDefault()).toLocalDate()
        return listOfNotNull("${HistoryPages.dayLabel(day, LocalDate.now())} ${time(r.createdAt)}", appName).joinToString(", ")
    }

    private fun editable(r: HistoryRow) = !r.isCommand && HistoryPages.hasText(r)

    private fun render(r: HistoryRow): Unit = with(ui) {
        val to = scrollTo ?: currentScroll()?.scrollY ?: 0
        scrollTo = null
        open = openNow(); sections.clear()
        val appName = r.appId?.ifBlank { null }?.let { InstalledApps(this@HistoryActivity).label(it) }
        val translated = r.transformed != null
        val said = HistoryView.text(r, raw = false).trim()
        val col = screen(header = {
            topBar(titleOf(r, appName), DevUi.TopNav.BACK, { leave() }, listOf(DevUi.TopAction(R.drawable.ic_lw_delete, "Delete") { delete(r) }))
        }) {
            card {
                if (!editable(r) || translated) selectableText(HistoryPages.shown(r))
                else if (draft != null) editor()
                else editableText(said)
            }
            HistoryPages.notTyped(r)?.let { note(it) }
            if (draft != null && !translated) buttons(save(r), cancel(r)) else if (draft == null) textButtons(r)
            if (appName != null && !r.isCommand) card { styleRow(r.appId!!, appName) }
            card {
                if (translated) section(SAID) {
                    if (draft == null) copyable(said, "Copy what you said") { editableText(said) }
                    else { editor(); buttons(save(r), cancel(r), inCard = true) }
                }
                HistoryPages.heard(r)?.let { t -> section(HEARD) { copyable(t, "Copy what was heard") } }
                if (r.isCommand) r.commandOriginal?.ifBlank { null }?.let { t -> section(SELECTED) { copyable(t, "Copy the selected text") } }
                val earlier = versions.dropLast(1)
                if (earlier.isNotEmpty()) section(VERSIONS) { for (v in earlier.asReversed()) version(r, v) }
                val trace = PluginTrace.parse(r.pluginTrace)
                if (trace != null) section(PLUGIN_RUN) {
                    addView(tv(HistoryPages.summary(r, trace), TypeScale.SUB, p.text).apply { setPadding(dp(20), dp(4), dp(20), dp(8)) })
                    for ((k, v) in HistoryPages.pluginRun(trace)) infoRow(k, v)
                }
                section(TECHNICAL) { details(r, trace) }
            }
        }
        (col.parent as View).let { s -> if (to > 0) s.post { s.scrollTo(0, to) } }
    }

    private fun LinearLayout.section(name: String, build: LinearLayout.() -> Unit) = with(ui) {
        item { sections[name] = expandRow(null, name, "", name in open, build) }
    }

    private fun LinearLayout.details(r: HistoryRow, trace: PluginTrace?) = with(ui) {
        infoRow("When", DateFormat.getLongDateFormat(this@HistoryActivity).format(Date(r.createdAt)) + ", " + time(r.createdAt))
        infoRow("App", HistoryPages.app(r))
        if (trace == null) infoRow("Result", HistoryPages.summary(r, null))
        if (!HistoryPages.pluginRan(r) && HistoryPages.notTyped(r) == null) infoRow("Inserted", if (HistoryPages.wasInserted(r)) "Yes" else listOfNotNull("No", HistoryPages.reason(r)).joinToString(". "))
        HistoryPages.timings(r).ifEmpty { null }?.let { infoRow("Timings", it) }
        for ((k, v) in HistoryPages.details(r)) infoRow(k, v)
    }

    private fun LinearLayout.styleRow(pkg: String, label: String) = with(ui) {
        fun now() = app.settings.load().let { WritingStyle.name(it.styles.forCategory(AppStyles.groupOf(pkg, it.appBuckets).coreName)) }
        lateinit var style: DevUi.ValueRow
        style = valueRow(null, "Style in $label", now()) { AppStyleDialog.show(this@HistoryActivity, ui, pkg, label) { style.set(now()) } }
    }

    /** [text], muted, with a copy icon; [view] puts the text itself. */
    private fun LinearLayout.copyable(
        text: String, copyName: String, view: LinearLayout.() -> Unit = { with(ui) { selectableText(text, color = p.muted).setPadding(dp(20), dp(8), 0, dp(12)) } },
    ) = with(ui) {
        addView(LinearLayout(context).apply {
            gravity = Gravity.CENTER_VERTICAL
            setPadding(0, 0, dp(8), 0)
            addView(LinearLayout(context).apply { orientation = LinearLayout.VERTICAL; view() }, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
            addView(iconButton(R.drawable.ic_lw_copy, copyName) { copy(text) })
        })
    }

    private fun LinearLayout.version(r: HistoryRow, v: HistoryVersion) = with(ui) {
        val name = listOfNotNull(if (v.n == 0) "Original" else null, ShellPages.cardTime(v.createdAt, System.currentTimeMillis(), time(v.createdAt))).joinToString(", ")
        addView(tv(name, TypeScale.META, p.muted).apply { setPadding(dp(20), dp(8), dp(20), 0) })
        if (v.text.isBlank()) return@with addView(tv(v.shown, TypeScale.ROW, p.muted).apply { setPadding(dp(20), dp(8), dp(20), dp(12)) })
        copyable(v.text.trim(), "Copy the version from $name")
        // The same text again would be no new version.
        if (v.text.trim() != r.finalText.trim()) addView(chip(USE_THIS) { use(v) }.apply { contentDescription = "$USE_THIS: $name" },
            LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply { marginStart = dp(20); marginEnd = dp(20); bottomMargin = dp(8) })
    }

    // ---- buttons ----

    private fun LinearLayout.textButtons(r: HistoryRow) = with(ui) {
        val text = HistoryPages.copyText(r)
        val retrying = r.id in app.retrying.value
        val canRetry = RetryLogic.canRetry(r, audio)
        val retry = { RetryUi.start(this@HistoryActivity, r.id) }
        val all = listOfNotNull(
            if (text.isBlank()) null else filledButton("Copy") { copy(text) },
            if (!editable(r)) null else quieter(EDIT) { edit(r) },
            if (!canRetry || retrying) null else if (text.isBlank()) filledButton(RetryLogic.RETRY_LABEL, retry) else quieter(RetryLogic.RETRY_LABEL, retry),
        )
        if (all.isNotEmpty()) buttons(*all.toTypedArray())
        if (retrying) note(RetryUi.STARTED) else if (all.isEmpty()) note(RetryLogic.GONE)
    }

    private fun quieter(text: String, onClick: () -> Unit) = with(ui) { outlinedButton(text, onClick = onClick).apply { background = ripple(outlined(p.surface, 10), 10) } }

    private fun save(r: HistoryRow) = ui.filledButton("Save") { save(r, draft.orEmpty().trim()) }

    // [row]: a retry or "Use this" can have changed it while [r] was edited.
    private fun cancel(r: HistoryRow) = quieter("Cancel") { stopEditing(); render(row ?: r) }

    /** Side by side under a card and as wide as it is; [inCard]: under a text in it. */
    private fun LinearLayout.buttons(vararg all: Button, inCard: Boolean = false) = with(ui) {
        for (b in all) { b.textSize = TypeScale.BUTTON; b.minHeight = dp(52); b.minimumHeight = dp(52) }
        val row = chipRow(*all)
        if (!inCard) {
            row.setPadding(0, dp(4), 0, dp(8))
            (row.layoutParams as LinearLayout.LayoutParams).apply { marginStart = -dp(4); marginEnd = -dp(4) }
        }
    }

    /** Sensitive clip, removed again after a minute. */
    private fun copy(text: String) {
        app.clipboard.copy(text)
        Toast.makeText(this, HomeTab.COPIED, Toast.LENGTH_SHORT).show()
        ui.announce("Copied")
    }

    private fun delete(r: HistoryRow) {
        ui.confirm("Delete this dictation?", "It is removed from this phone.", "Delete", onYes = {
            thread {
                val gone = runCatching { app.history.delete(r.id) }.isSuccess
                runOnUiThread { if (gone) { ui.announce("Deleted"); finish() } else Toast.makeText(this, "Couldn't delete it.", Toast.LENGTH_LONG).show() }
            }
        })
    }

    // ---- correcting the text (D68) ----

    private fun edit(r: HistoryRow) {
        draft = HistoryView.text(r, raw = false).trim()
        // A translation's field is in this section.
        sections[SAID]?.expanded = true
        render(r)
    }

    private fun LinearLayout.editableText(text: String) = with(ui) {
        addView(tv(text, TypeScale.ROW, p.text).apply {
            setPadding(dp(20), dp(14), dp(20), dp(16))
            minHeight = dp(48)
            background = ripple(null, 24)
            setOnClickListener { row?.let(::edit) }
            accessibilityDelegate = object : View.AccessibilityDelegate() {
                override fun onInitializeAccessibilityNodeInfo(host: View, info: AccessibilityNodeInfo) {
                    super.onInitializeAccessibilityNodeInfo(host, info)
                    info.addAction(AccessibilityNodeInfo.AccessibilityAction(AccessibilityNodeInfo.ACTION_CLICK, EDIT))
                }
            }
        }, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT))
    }

    private fun LinearLayout.editor() = with(ui) {
        addView(EditText(context).apply {
            inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_MULTI_LINE or InputType.TYPE_TEXT_FLAG_CAP_SENTENCES
            setText(draft); setSelection(text.length)
            textSize = TypeScale.ROW; setTextColor(p.text); sans()
            textDirection = View.TEXT_DIRECTION_FIRST_STRONG
            background = null
            setPadding(dp(20), dp(14), dp(20), dp(16))
            minHeight = dp(48); minimumHeight = dp(48)
            contentDescription = EDITOR
            addTextChangedListener(object : TextWatcher {
                override fun beforeTextChanged(s: CharSequence?, a: Int, b: Int, c: Int) = Unit
                override fun onTextChanged(s: CharSequence?, a: Int, b: Int, c: Int) = Unit
                override fun afterTextChanged(s: Editable?) { draft = s?.toString().orEmpty() }
            })
            post { requestFocus(); windowInsetsController?.show(WindowInsets.Type.ime()) }
        })
    }

    private fun stopEditing() {
        draft = null
        window.insetsController?.hide(WindowInsets.Type.ime())
    }

    /**
     * Kept as the next version (like a retry). Learn-from-edits turns the changed words into Dictionary
     * suggestions, and a word changed to a new name is offered for the dictionary now.
     */
    private fun save(r: HistoryRow, after: String) {
        if (saving) return
        val before = HistoryView.text(r, raw = false).trim()
        if (after.isEmpty() || after == before) { stopEditing(); render(row ?: r); ui.announce(CORRECT_UNCHANGED); return }
        saving = true
        thread(name = "history-correct") {
            val saved = runCatching { app.history.applyCorrection(r.id, after) }
            var names = emptyList<Suggestion>()
            var learned = false
            // The core runs learn-from-edits; without a loaded engine the words are not learned (said below).
            val core = (app.engine.state.value as? EngineHolder.State.Ready)?.core
            if (saved.getOrNull() != null && core != null) {
                learned = true
                app.suggestions.update { cur ->
                    val l = HistoryCorrection.learn(
                        before, after, cur, app.dictationDictionary(), r.appId.orEmpty(), System.currentTimeMillis(), core::learnEdit,
                    )
                    names = l.names
                    l.next
                }
            }
            if (saved.getOrNull() != null) app.historyRevision.value += 1
            val (message, warn) = correctionMessage(saved.exceptionOrNull(), saved = saved.getOrNull() != null, learned = learned)
            runOnUiThread {
                saving = false
                if (isFinishing || isDestroyed) return@runOnUiThread
                if (warn) Toast.makeText(this, message, Toast.LENGTH_LONG).show()
                ui.announce(message)
                // Not saved: the change stays in the field.
                if (saved.isFailure) return@runOnUiThread
                stopEditing()
                load()
                offerNames(names)
            }
        }
    }

    /** An earlier version becomes the newest one. Its words were learned when they were written, if at all. */
    private fun use(v: HistoryVersion) {
        thread(name = "history-use") {
            val saved = runCatching { app.history.applyCorrection(id, v.text) }
            if (saved.getOrNull() != null) app.historyRevision.value += 1
            runOnUiThread {
                if (isFinishing || isDestroyed) return@runOnUiThread
                val (message, warn) = correctionMessage(saved.exceptionOrNull(), saved = saved.getOrNull() != null, learned = true)
                if (warn) Toast.makeText(this, message, Toast.LENGTH_LONG).show()
                ui.announce(message)
                if (saved.isSuccess) scrollTo = 0
                load()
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

    @Deprecated("Deprecated in Java")
    override fun onBackPressed() = leave()

    private fun leave() {
        val changed = draft?.let { d -> row?.let { d.trim() != HistoryView.text(it, raw = false).trim() } } ?: false
        if (changed) ui.confirmDiscard() else finish()
    }

    companion object {
        const val EXTRA_ID = "id"
        const val DETAIL_TITLE = "Dictation"

        /** The page's sections. */
        const val SAID = "What you said"
        const val HEARD = "What was heard"
        const val SELECTED = "Selected text"
        const val VERSIONS = "Earlier versions"
        const val PLUGIN_RUN = "Plugin run"
        const val TECHNICAL = "Details"

        const val EDIT = "Edit"
        const val USE_THIS = "Use this"
        /** The text field's name for TalkBack. */
        const val EDITOR = "Dictation text"
        const val DISCARD = "Discard your change?"

        const val CORRECT_FAILED = "Couldn't save the correction"
        const val CORRECT_SAVED = "Correction saved"
        const val CORRECT_UNCHANGED = "Nothing changed"
        const val CORRECT_NOT_LEARNED = "Correction saved. Words not learned: engine not loaded."

        private const val STATE_DRAFT = "draft"
        private const val STATE_OPEN = "open"
        private const val STATE_SCROLL = "scroll"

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

        fun detailIntent(c: Context, id: Long): Intent = Intent(c, HistoryActivity::class.java).putExtra(EXTRA_ID, id)

        fun open(c: Context, id: Long) = c.startActivity(detailIntent(c, id))
    }
}
