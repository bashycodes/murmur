package dev.murmur.ui

import android.app.Activity
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Intent
import android.os.Bundle
import android.text.TextUtils
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.view.WindowInsets
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.ScrollView
import dev.murmur.EngineHolder
import dev.murmur.MurmurApp
import dev.murmur.R
import dev.murmur.core.CommitStatus
import dev.murmur.data.HistoryRow
import dev.murmur.data.PluginOutcome
import dev.murmur.data.PluginRow
import dev.murmur.data.PluginSend
import dev.murmur.data.PluginTrace
import dev.murmur.data.Plugins
import dev.murmur.debug.InsertOutcome
import dev.murmur.service.MurmurService
import dev.murmur.session.DictationController
import kotlin.concurrent.thread
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeoutOrNull

/**
 * The share target (docs/proposals/android-plugins.md, Share target; slice 9): text shared from any
 * app (`ACTION_SEND` `text/plain`, `EXTRA_TEXT` only) goes to a webhook or card plugin, with no
 * speech and no cleanup (`text` = `raw` = the shared text, `app` = ""). A bottom sheet over the
 * sharing app: the text's first lines and length, the plugins (the Plugins list's coloured tiles), then Sending… → Sent (closes after
 * [CLOSE_MS]) / the card's text with Copy / the error with Send again and Copy. A new webhook host
 * gets the privacy sheet first.
 *
 * A direct-share target (a plugin's shortcut in the share sheet's top row, [PluginShortcuts]) opens
 * with that plugin picked but waits for one tap: this activity is exported, so any app could start
 * it with a shortcut id and text of its choosing. A removed or changed plugin falls back to the list.
 * The text selection menu (D163, `ACTION_PROCESS_TEXT` `text/plain`, labelled "Murmur") opens the same
 * sheet with Read aloud first (the bubble reads it, as the mode wheel's Read aloud) and the same plugins;
 * for apps that don't let accessibility read their selection. Nothing goes back to the app, except a
 * selected-text paste plugin's answer (D187) to an editable selection: `setResult` with `EXTRA_PROCESS_TEXT`, which
 * the app puts in place of the selection; in a read-only one it shows in the card.
 * A share offers Read aloud too (D183), for apps whose selection menu leaves out "Murmur" but has Share.
 *
 * The shared text is never logged.
 */
class PluginShareActivity : Activity() {
    private val app get() = MurmurApp.of(this)
    private lateinit var ui: DevUi
    private lateinit var sheet: LinearLayout
    private var rows: List<PluginRow> = emptyList()
    private var shortcut: String? = null
    /** Opened from a text selection menu (titled "Selected text"). */
    private var selection = false
    /** D187: the selection menu's app takes a replacement (`EXTRA_PROCESS_TEXT_READONLY` not set). */
    private var editable = false
    /** History row of the first send, marked sent when Send again goes through. */
    private var historyId: Long? = null
    /** The privacy sheet now open: a second fast tap must not open another. */
    private var asking: android.app.Dialog? = null

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        ui = DevUi(this)
        sheet = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            isClickable = true // a tap on the sheet is not a tap outside it
            filterTouchesWhenObscured = true // its taps send text out: none through another app's overlay
            val r = ui.dp(28).toFloat()
            background = android.graphics.drawable.GradientDrawable().apply { setColor(ui.t.bgSettings); cornerRadii = floatArrayOf(r, r, r, r, 0f, 0f, 0f, 0f) }
            setPadding(ui.dp(16), ui.dp(20), ui.dp(16), ui.dp(16))
            setOnApplyWindowInsetsListener { v, i ->
                val bars = i.getInsets(WindowInsets.Type.systemBars())
                (v.layoutParams as FrameLayout.LayoutParams).topMargin = bars.top
                v.setPadding(ui.dp(16), ui.dp(20), ui.dp(16), ui.dp(16) + bars.bottom); i
            }
        }
        setContentView(FrameLayout(this).apply {
            setBackgroundColor(SCRIM)
            setOnClickListener { finish() }
            addView(sheet, FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT, Gravity.BOTTOM))
        })
        rows = Plugins.rows(app.settings.voiceActions).getOrNull().orEmpty()
        shortcut = runCatching { intent.getStringExtra(Intent.EXTRA_SHORTCUT_ID) }.getOrNull()
        selection = intent.action == Intent.ACTION_PROCESS_TEXT
        editable = selection && !intent.getBooleanExtra(Intent.EXTRA_PROCESS_TEXT_READONLY, false)
        show(start(shared(intent), rows, shortcut))
    }

    private fun show(s: Sheet): Unit = with(ui) {
        sheet.removeAllViews()
        sheet.apply {
            when (s) {
                is Sheet.Pick -> {
                    title(s.picked?.name ?: if (selection) SELECTION else SHARED)
                    preview(s.text)
                    val list = s.picked?.let { listOf(it) } ?: s.plugins
                    // The list scrolls when it is taller than the screen; the buttons under it stay.
                    addView(ScrollView(context).apply {
                        addView(LinearLayout(context).apply {
                            orientation = LinearLayout.VERTICAL
                            card {
                                if (s.picked == null) row(R.drawable.ic_lw_read_aloud, READ_ALOUD, "The bubble reads it to you") { readAloud(s.text) }
                                for (r in list) row(r) { pick(s.text, r) }
                            }
                        })
                    }, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
                    if (s.picked != null) buttons("Other plugin" to { show(s.copy(picked = null)) }, "Send to ${s.picked.name}" to { pick(s.text, s.picked) })
                    else buttons("Cancel" to { finish() })
                }
                Sheet.Empty -> { title(NOTHING); note("The app shared no text."); buttons("Close" to { finish() }) }
                is Sheet.TooLong -> {
                    title(TOO_LONG)
                    note("This text has ${"%,d".format(s.chars)} characters. Nothing was sent.")
                    buttons("Cancel" to { finish() }, SEND_FIRST to { show(start(first(s.text), rows, shortcut)) })
                }
                is Sheet.Running -> { title(s.name); note(s.note); if (s.waits) buttons("Cancel" to { finish() }) }
                is Sheet.ByVoice -> { title(s.name); note(BY_VOICE); buttons("Close" to { finish() }) }
                is Sheet.Sent -> {
                    title("✓ ${s.message}")
                    sheet.postDelayed({ finish() }, CLOSE_MS)
                }
                is Sheet.Shown -> {
                    title(s.name)
                    // Long answers scroll inside the text (selectable text moves with the finger).
                    card { selectableText(s.text, TypeScale.SUB).apply { maxLines = 12 } }
                    buttons("Close" to { finish() }, "Copy" to { copy(s.text) })
                }
                is Sheet.Failed -> {
                    title(s.send.name)
                    note(s.message, p.danger)
                    buttons("Close" to { finish() }, "Copy" to { copy(s.send.text) }, "Send again" to { go(s.send, again = true) })
                }
            }
        }
        sheet.requestApplyInsets()
        announce((sheet.getChildAt(0) as? android.widget.TextView)?.text ?: "")
    }

    private fun LinearLayout.title(text: String) = addView(ui.tv(text, TypeScale.HEADING, ui.p.text, TypeScale.W_BOLD).apply {
        isAccessibilityHeading = true; setPadding(ui.dp(4), 0, ui.dp(4), ui.dp(8))
    })

    /** A plugin as the Plugins list shows it: its coloured tile, name and what it does; one touch target. */
    private fun LinearLayout.row(r: PluginRow, onClick: () -> Unit) = row(PluginsActivity.glyph(ui, r), r.name, Plugins.subtitle(r), onClick)

    private fun LinearLayout.row(icon: Int, name: String, does: String, onClick: () -> Unit) = row(
        android.widget.FrameLayout(context).apply {
            background = ui.rounded(ui.p.accent, 12)
            addView(ui.icon(icon, ui.p.onAccent, 20), FrameLayout.LayoutParams(ui.dp(20), ui.dp(20), Gravity.CENTER))
        }, name, does, onClick,
    )

    private fun LinearLayout.row(glyph: View, name: String, does: String, onClick: () -> Unit) = with(ui) {
        addView(LinearLayout(context).apply {
            orientation = LinearLayout.HORIZONTAL; gravity = Gravity.CENTER_VERTICAL
            setPadding(dp(20), dp(14), dp(16), dp(14))
            minimumHeight = dp(72)
            background = ripple(null); isClickable = true; isFocusable = true
            setOnClickListener { onClick() }
            contentDescription = "$name, $does"
            addView(glyph, LinearLayout.LayoutParams(dp(40), dp(40)).apply { marginEnd = dp(14) })
            addView(LinearLayout(context).apply {
                orientation = LinearLayout.VERTICAL
                importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS
                addView(tv(name, TypeScale.ROW, p.text, TypeScale.W_MEDIUM).apply { maxLines = 1; ellipsize = TextUtils.TruncateAt.END })
                addView(tv(does, TypeScale.SUB, p.muted).apply { maxLines = 2; ellipsize = TextUtils.TruncateAt.END; setPadding(0, dp(3), 0, 0) })
            }, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
        })
    }

    /** The first lines of the shared text and its length. */
    private fun LinearLayout.preview(text: String) = with(ui) {
        addView(tv(text, TypeScale.SUB, p.text).apply { maxLines = 3; ellipsize = TextUtils.TruncateAt.END; setPadding(dp(4), 0, dp(4), dp(2)) })
        addView(tv("${"%,d".format(text.codePointCount(0, text.length))} characters", TypeScale.META, p.muted).apply { setPadding(dp(4), 0, dp(4), dp(8)) })
    }

    /** The sheet's buttons, right-aligned; the last one is the main action. */
    private fun LinearLayout.buttons(vararg bs: Pair<String, () -> Unit>) = addView(LinearLayout(context).apply {
        orientation = LinearLayout.HORIZONTAL; gravity = Gravity.END
        bs.forEachIndexed { i, (label, act) ->
            val b = if (i == bs.lastIndex && bs.size > 1) ui.filledButton(label, act) else ui.outlinedButton(label, onClick = act)
            b.setPadding(ui.dp(18), b.paddingTop, ui.dp(18), b.paddingBottom)
            addView(b, LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply { if (i > 0) marginStart = ui.dp(8) })
        }
    }, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply { topMargin = ui.dp(8) })

    /** Read aloud on the bubble (its Speaking card has pause and stop); a stopped service is started first, as a plugin shortcut does. */
    private fun readAloud(text: String) {
        for (i in reads(this, text, MurmurService.running)) {
            runCatching { if (i.action == MurmurService.ACTION_SHOW) startForegroundService(i) else startService(i) }
        }
        finish()
    }

    /** The first send to a new webhook host asks first (the privacy sheet); then the tap is the confirmation. */
    private fun pick(text: String, r: PluginRow) {
        val send = PluginSend(r.json, r.name, text, text, "", System.currentTimeMillis(), r.ai)
        if (asking?.isShowing == true) return
        // D211: a contact field is looked up only on the bubble's run; here it would send no number.
        if (dev.murmur.data.Contacts.fields(r.ai).isNotEmpty()) return show(Sheet.ByVoice(r.name))
        if (r.sink == "webhook" && r.host.isNotEmpty() && !app.settings.pluginHostAccepted(r.host)) {
            asking = PluginEditorActivity.privacySheet(this, ui, r.host) { app.settings.acceptPluginHost(r.host); go(send, id = r.id, output = Plugins.does(r)) }
        } else go(send, id = r.id, output = Plugins.does(r))
    }

    /** D265: with the bubble turned off, only a send needs the engine: the last one lets go of it. On the main thread, as [go]. */
    private fun ended() { if (sends.decrementAndGet() == 0) app.engine.letGo() }

    /** Runs [send] off the main thread; the first run counts as a use and goes into History, Send again marks it sent. */
    private fun go(send: PluginSend, id: String = "", again: Boolean = false, output: String? = null) {
        show(Sheet.Running(send.name, if (send.ai.isNotEmpty() && send.fields == null) "Reading fields…" else "Sending…"))
        sends.incrementAndGet()
        io {
            // A cold start: the AI step needs the engine, which may still be loading.
            if (send.ai.isNotEmpty() && send.fields == null) {
                var waited = false
                awaitEngine(app) { waited = true; runOnUiThread { if (!isFinishing) show(Sheet.Running(send.name, "Getting ready…", waits = true)) } }
                // Closed while it waited: cancelled. Once it is being sent, closing changes nothing.
                if (isFinishing) return@io runOnUiThread(::ended)
                if (waited) runOnUiThread { if (!isFinishing) show(Sheet.Running(send.name, "Reading fields…")) }
            }
            val (sent, out, steps) = runCatching { Plugins.traced({ app.engine.current() }, send, output, System::currentTimeMillis, PluginTrace.engineName(app.dev.load()), ask = false, run = Plugins::run) }
                .getOrElse { Triple(send, PluginOutcome.Failed("Plugin failed"), emptyList()) }
            // D187: only an answer to the whole selection replaces it, never one to its first 10,000 characters.
            val replaces = editable && out is PluginOutcome.Paste && sent.text == shared(intent)
            val outcome = if (replaces) InsertOutcome.INSERTED else when (out) {
                is PluginOutcome.Sent -> InsertOutcome.PLUGIN_SENT
                is PluginOutcome.Failed -> InsertOutcome.PLUGIN_FAILED
                else -> InsertOutcome.PLUGIN_SHOWN
            }
            // D21: the outcome only; never the text, the URL or the plugin's JSON.
            app.debugLog.event("plugin_run", "source=share outcome=$outcome")
            val trace = PluginTrace(send.name, engine = if (send.ai.isNotEmpty()) PluginTrace.engineName(app.dev.load()) else null, steps = steps)
            runCatching { if (again) record(outcome) else record(id, send, outcome, trace) }
            runOnUiThread {
                ended()
                if (isFinishing || isDestroyed) return@runOnUiThread
                if (replaces) {
                    val selected = runCatching { intent.getCharSequenceExtra(Intent.EXTRA_PROCESS_TEXT) }.getOrNull()?.toString().orEmpty()
                    setResult(RESULT_OK, Intent().putExtra(Intent.EXTRA_PROCESS_TEXT, Plugins.inPlaceOf(selected, (out as PluginOutcome.Paste).text)))
                    finish()
                }
                else show(after(sent, out))
            }
        }
    }

    private fun record(id: String, send: PluginSend, outcome: String, trace: PluginTrace) {
        app.dev.countPluginRun(id)
        PluginShortcuts.used(this, id)
        PluginShortcuts.sync(this)
        val row = HistoryRow(0, send.nowMs, null, CommitStatus.RAW_TRANSCRIPT.name, send.raw, send.text, false, 0, insertOutcome = outcome, pluginTrace = trace.toJson())
        historyId = app.history.add(row, app.settings.load().retention)
        app.historyRevision.update { it + 1 }
    }

    private fun record(outcome: String) {
        if (outcome == InsertOutcome.PLUGIN_SENT) historyId?.let { app.history.setOutcome(it, outcome) }
    }

    private fun copy(text: String) {
        getSystemService(ClipboardManager::class.java)?.setPrimaryClip(ClipData.newPlainText("Murmur", text))
    }

    sealed interface Sheet {
        /** Read aloud and the list (maybe empty), or with [picked] (a direct share) that plugin alone, waiting for a tap. */
        data class Pick(val text: String, val plugins: List<PluginRow>, val picked: PluginRow?) : Sheet
        data object Empty : Sheet
        data class TooLong(val text: String, val chars: Int) : Sheet
        /** [waits]: for the engine; nothing is sent yet, so it can be cancelled. */
        data class Running(val name: String, val note: String, val waits: Boolean = false) : Sheet
        data class Sent(val message: String) : Sheet
        data class Shown(val name: String, val text: String) : Sheet
        data class Failed(val send: PluginSend, val message: String) : Sheet
        /** D211: a plugin with a contact field runs only by voice; nothing was sent. */
        data class ByVoice(val name: String) : Sheet
    }

    companion object {
        const val MAX = 10_000
        const val TOO_LONG = "Too long to send (10,000 characters max)"
        const val BY_VOICE = "It finds a contact: use it by voice. Nothing was sent."
        const val SEND_FIRST = "Send the first 10,000"
        const val NOTHING = "Nothing to send"
        const val SHARED = "Shared text"
        const val SELECTION = "Selected text"
        const val READ_ALOUD = "Read aloud"
        const val CLOSE_MS = 1_500L
        /** shortcuts.xml's share-target category: a shareable plugin's shortcut is also a direct-share target. */
        const val CATEGORY = "dev.murmur.category.PLUGIN_SHARE"
        private const val SCRIM = 0x99000000.toInt()

        /** The sends that run now, also those whose sheet is closed. */
        private val sends = java.util.concurrent.atomic.AtomicInteger()

        /** Blocks, as long as a dictation would, until the engine is loaded or failed; [onWait] when it must wait. Tests swap it. */
        internal var awaitEngine: (MurmurApp, onWait: () -> Unit) -> Unit = { a, onWait ->
            val e = a.engine
            if (e.state.value !is EngineHolder.State.Ready) {
                onWait()
                e.ensureLoaded()
                // Why it failed is said by [EngineHolder.current], which the send asks next.
                runCatching { runBlocking { withTimeoutOrNull(DictationController.LOAD_WAIT_MS) { e.loadWait()?.await?.invoke() } } }
            }
        }

        /** Off the main thread; tests run it inline. */
        internal var io: (() -> Unit) -> Unit = { thread(name = "plugin-share") { it() } }

        /**
         * The shared text, trimmed; "" unless it is a `SEND` of `text/plain` with `EXTRA_TEXT` (files, streams and the subject are
         * ignored) or a `PROCESS_TEXT` of `text/plain` with `EXTRA_PROCESS_TEXT`.
         */
        fun shared(i: Intent): String {
            val extra = when (i.action) {
                Intent.ACTION_SEND -> Intent.EXTRA_TEXT
                Intent.ACTION_PROCESS_TEXT -> Intent.EXTRA_PROCESS_TEXT
                else -> return ""
            }
            if (Intent.normalizeMimeType(i.type) != "text/plain") return ""
            return runCatching { i.getCharSequenceExtra(extra) }.getOrNull()?.toString()?.trim().orEmpty()
        }

        /**
         * The first sheet: refused before anything runs when blank or over [MAX] characters (never cut silently).
         * Read aloud is always offered, so it opens even with no plugin.
         */
        fun start(text: String, rows: List<PluginRow>, shortcutId: String?): Sheet {
            if (text.isEmpty()) return Sheet.Empty
            val n = text.codePointCount(0, text.length)
            if (n > MAX) return Sheet.TooLong(text, n)
            val plugins = choices(rows)
            return Sheet.Pick(text, plugins, direct(plugins, shortcutId))
        }

        /** What to send the service to read [text]: the read alone when it is up; otherwise the normal start first. */
        fun reads(c: android.content.Context, text: String, running: Boolean): List<Intent> {
            val read = Intent(c, MurmurService::class.java).setAction(MurmurService.ACTION_READ_ALOUD).putExtra(MurmurService.EXTRA_TEXT, text)
            return if (running) listOf(read) else listOf(Intent(c, MurmurService::class.java).setAction(MurmurService.ACTION_SHOW), read)
        }

        /** The first [MAX] characters (a surrogate pair is never split): "Send the first 10,000". */
        fun first(text: String): String = text.substring(0, text.offsetByCodePoints(0, minOf(MAX, text.codePointCount(0, text.length))))

        /**
         * Plugins that can take shared text: every one on and runnable here (D190; a paste replaces an editable
         * selection, D187, else shows in the card).
         */
        fun choices(rows: List<PluginRow>): List<PluginRow> = rows.filter { shareable(it) }

        fun shareable(r: PluginRow): Boolean = r.offered

        /** The plugin a direct-share shortcut id names, if it can still take the text; null = the list. */
        fun direct(choices: List<PluginRow>, shortcutId: String?): PluginRow? {
            val id = shortcutId?.takeIf { it.startsWith(PluginShortcuts.PREFIX) }?.removePrefix(PluginShortcuts.PREFIX) ?: return null
            return choices.firstOrNull { it.id == id }
        }

        fun after(send: PluginSend, out: PluginOutcome): Sheet = when (out) {
            is PluginOutcome.Sent -> Sheet.Sent(out.message)
            is PluginOutcome.Popup -> Sheet.Shown(send.name, out.text)
            is PluginOutcome.Paste -> Sheet.Shown(send.name, out.text)
            // Picking it here is the ask (D210): never asked again.
            is PluginOutcome.Confirm -> Sheet.Shown(send.name, out.text)
            is PluginOutcome.Failed -> Sheet.Failed(send, out.message)
        }
    }
}
