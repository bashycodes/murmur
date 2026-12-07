package dev.murmur.ui

import android.app.Activity
import android.app.Dialog
import android.content.Context
import android.content.Intent
import android.graphics.Rect
import android.os.Bundle
import android.text.InputType
import android.text.SpannableStringBuilder
import android.text.Spanned
import android.text.method.TransformationMethod
import android.text.style.StyleSpan
import android.view.Gravity
import android.view.View
import android.widget.LinearLayout
import dev.murmur.MurmurApp
import dev.murmur.bubble.DictationScreen
import dev.murmur.data.PluginRow
import dev.murmur.data.Plugins
import dev.murmur.service.MurmurService

/**
 * The plugin editor (docs/proposals/android-plugins.md, Screens 3–4): the PC's plugin as a linear
 * form (name, On, output: paste / webhook / card, and the web address with "Sends to" and an
 * http:// hint), Save, Test run, Add to home screen ([PluginShortcuts]) and Delete. A plugin the
 * phone can't change (a script, an AI step, a graph, a newer version's) opens read-only with a
 * banner saying why. The first save or test
 * for a new webhook host shows the privacy sheet (what leaves the phone; once per address).
 *
 * Test run saves and starts the plugin on the bubble ([MurmurService.ACTION_RUN_PLUGIN]): speak,
 * and the outcome shows there. A [DictationScreen], so the bubble shows over this page.
 */
class PluginEditorActivity : Activity(), DictationScreen {
    private val app get() = MurmurApp.of(this)
    private lateinit var ui: DevUi
    private var row: PluginRow? = null
    private var template: Plugins.Template? = null
    private var sink = "paste"
    private lateinit var name: DevUi.FieldRow
    private lateinit var on: DevUi.ToggleRow
    private var url: DevUi.FieldRow? = null
    private var urlBox: View? = null
    private var whatIsSent: View? = null
    private var sendsTo: android.widget.TextView? = null
    private lateinit var status: DevUi.Result

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        ui = DevUi(this)
        val id = intent.getStringExtra(EXTRA_ID)
        row = id?.let { i -> Plugins.rows(app.settings.voiceActions).getOrNull()?.firstOrNull { it.id == i } }
        template = Plugins.TEMPLATES.firstOrNull { it.id == intent.getStringExtra(EXTRA_TEMPLATE) }
        sink = row?.sink ?: template?.sink ?: "paste"
        render()
        // A trigger (bubble, Test run, later the wheel or a shortcut) found this host not yet accepted.
        val r = row
        if (savedInstanceState == null && intent.getBooleanExtra(EXTRA_CONSENT, false) && r != null && r.host.isNotEmpty()) {
            privacySheet(this, ui, r.host) { app.settings.acceptPluginHost(r.host); run(r) }
        }
    }

    private val readOnly get() = row?.editable == false

    private fun render(): Unit = with(ui) {
        val r = row
        screen(t.bgSettings, header = { topBar(if (r == null) "New plugin" else "Edit plugin", DevUi.TopNav.BACK, { finish() }) }) {
            if (readOnly) banner().show(readOnlyWhy(r!!), Tone.WARN)
            card {
                name = fieldRow("Name", r?.name ?: template?.title?.takeIf { template?.id != "blank" }.orEmpty(),
                    InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_CAP_SENTENCES, hint = "Send to my notes") { name.setError(null) }
                name.edit.filters = arrayOf(android.text.InputFilter.LengthFilter(Plugins.MAX_NAME))
                on = toggleRow("On", "Offered on the phone; off keeps it here unused", r?.enabled ?: true)
            }
            sectionLabel("Output")
            card {
                if (sink in OUTPUTS.map { it.value }) {
                    val g = choiceRows(OUTPUTS, sink) { sink = it; showUrl() }
                    g.isEnabled = !readOnly
                } else infoRow("Output", Plugins.does(r!!))
            }
            urlBox = card {
                url = fieldRow("Web address", r?.url.orEmpty(), InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_URI,
                    hint = "https://hooks.example.com/…", help = HINT) { url?.setError(null); showSendsTo() }
                url!!.edit.apply {
                    transformationMethod = QueryMask
                    setOnFocusChangeListener { v, has -> (v as android.widget.EditText).transformationMethod = if (has) null else QueryMask }
                }
                sendsTo = tv("", TypeScale.META, p.muted).apply { setPadding(dp(20), 0, dp(20), dp(14)) }.also(::addView)
            }
            whatIsSent = note(WHAT_IS_SENT)
            status = result()
            if (!readOnly) {
                action("Save", DevUi.Style.PRIMARY) { save { status.show("Saved", Tone.OK); status.view.postDelayed({ if (status.text == "Saved") status.show("") }, 3_000) } }
                action("Test run") { test() }
            }
            if (r != null && r.offered && PluginShortcuts.canPin(this@PluginEditorActivity)) action(ADD_TO_HOME) {
                if (!PluginShortcuts.pin(this@PluginEditorActivity, r)) status.show("Your home screen can't add it.", Tone.WARN)
            }
            if (r != null) action("Delete", DevUi.Style.DANGER) {
                confirm("Delete ${r.name}?", "It goes from this phone. A copy on your PC stays.", "Delete", onYes = { delete(r) })
            }
            if (readOnly) {
                name.edit.isEnabled = false; on.isEnabled = false; url?.edit?.isEnabled = false
            }
        }
        showUrl()
    }

    private fun readOnlyWhy(r: PluginRow) = when {
        r.problem.isNotEmpty() -> "${r.problem}: change it on your PC. You can still delete it here."
        else -> "Made on your PC with more steps than this page shows: change it there. You can still delete it here."
    }

    private fun showUrl() {
        urlBox?.visibility = if (sink == "webhook") View.VISIBLE else View.GONE
        whatIsSent?.visibility = urlBox?.visibility ?: View.GONE
        showSendsTo()
    }

    /** "Sends to: host" from the shared URL check, and the cleartext hint for http://. */
    private fun showSendsTo() {
        val u = url?.text?.trim().orEmpty()
        val host = hostOf(u)
        sendsTo?.text = when {
            host == null -> ""
            u.startsWith("http://", ignoreCase = true) -> "Sends to: $host · Sent unencrypted."
            else -> "Sends to: $host"
        }
        sendsTo?.visibility = if (sendsTo?.text.isNullOrEmpty()) View.GONE else View.VISIBLE
    }

    /** Where [u] sends, for the hint only (Rust checks the address on save). */
    private fun hostOf(u: String): String? = android.net.Uri.parse(u).takeIf { it.scheme?.lowercase() in setOf("http", "https") }?.host?.ifEmpty { null }

    /** Saves the form (after the privacy sheet for a new host); [then] gets the saved row. */
    private fun save(then: (PluginRow) -> Unit) {
        val n = name.text.trim()
        if (n.isEmpty()) { name.setError("Give it a name"); return }
        val s = app.settings
        val edit = Plugins.put(row?.id, n, on.isChecked, sink, url?.text.orEmpty(), template?.id.orEmpty())
        val (json, id) = Plugins.save(s.voiceActions, edit).getOrElse { e ->
            val m = e.message.orEmpty().replaceFirstChar { it.uppercase() }
            if (sink == "webhook" && hostOf(url?.text?.trim().orEmpty()) == null) url?.setError(m) else status.show(m, Tone.BAD)
            return
        }
        val saved = Plugins.rows(json).getOrNull()?.firstOrNull { it.id == id } ?: return
        fun commit() { s.voiceActions = json; row = saved; template = null; then(saved) }
        if (saved.sink == "webhook" && saved.host.isNotEmpty() && !s.pluginHostAccepted(saved.host)) {
            privacySheet(this, ui, saved.host) { s.acceptPluginHost(saved.host); commit() }
        } else commit()
    }

    private fun test() = save { r ->
        if (!r.enabled) { status.show("Turn it on to test it.", Tone.WARN); return@save }
        run(r)
    }

    private fun run(r: PluginRow) {
        startService(Intent(this, MurmurService::class.java).setAction(MurmurService.ACTION_RUN_PLUGIN).putExtra(MurmurService.EXTRA_PLUGIN_ID, r.id))
        status.show("Speak now. It stops when you pause; the bubble shows how it went.")
    }

    private fun delete(r: PluginRow) {
        Plugins.save(app.settings.voiceActions, Plugins.delete(r.id))
            .onSuccess { app.settings.voiceActions = it.first; finish() }
            .onFailure { status.show(it.message.orEmpty(), Tone.BAD) }
    }

    /** The URL field's look while not focused: everything after `?` masked (it may hold a token). */
    private object QueryMask : TransformationMethod {
        override fun getTransformation(source: CharSequence, view: View): CharSequence {
            val q = source.indexOf('?')
            return if (q < 0) source else source.substring(0, q + 1) + "•".repeat(minOf(8, source.length - q - 1))
        }
        override fun onFocusChanged(view: View?, sourceText: CharSequence?, focused: Boolean, direction: Int, previouslyFocusedRect: Rect?) = Unit
    }

    companion object {
        const val EXTRA_ID = "plugin_id"
        const val EXTRA_TEMPLATE = "template"
        const val EXTRA_CONSENT = "consent"
        const val ADD_TO_HOME = "Add to home screen"
        const val HINT = "n8n, Make, Zapier or Home Assistant give you one. A token goes in the address."
        const val WHAT_IS_SENT = "What is sent: the cleaned text, the raw transcript, the app's name and the time."

        internal val OUTPUTS = listOf(
            DevUi.Choice("paste", "Paste here", "Types it into the field you are in"),
            DevUi.Choice("webhook", "Send to a webhook", "Posts it as JSON to a web address"),
            DevUi.Choice("popup", "Show in a card", "Shows it above the bubble, with Copy"),
        )

        fun edit(c: Context, id: String): Intent = Intent(c, PluginEditorActivity::class.java).putExtra(EXTRA_ID, id)
        /** Opens plugin [id] with its privacy sheet; Send accepts the host and runs it. */
        fun consent(c: Context, id: String): Intent = edit(c, id).putExtra(EXTRA_CONSENT, true)
        fun create(c: Context, template: String): Intent = Intent(c, PluginEditorActivity::class.java).putExtra(EXTRA_TEMPLATE, template)

        /**
         * Screen 4, the privacy sheet: the host in bold, what is sent, Send / Cancel, "Shown once per
         * address". [onSend] runs on Send only.
         */
        internal fun privacySheet(a: Activity, ui: DevUi, host: String, onSend: () -> Unit): Dialog = with(ui) {
            val d = Dialog(a)
            val lead = SpannableStringBuilder("Text leaves this phone for ").apply {
                val s = length; append(host); setSpan(StyleSpan(android.graphics.Typeface.BOLD), s, length, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE); append(".")
            }
            val col = LinearLayout(a).apply {
                orientation = LinearLayout.VERTICAL
                setPadding(dp(20), dp(24), dp(20), dp(16))
                background = rounded(t.bgSettings, 28)
                addView(tv("Before it sends", TypeScale.HEADING, p.text, TypeScale.W_BOLD).apply { isAccessibilityHeading = true })
                addView(tv(lead, TypeScale.SUB, p.text).apply { setPadding(0, dp(10), 0, dp(6)) })
                card {
                    for (w in listOf("Your cleaned text", "The raw transcript", "The app's name", "The time")) addView(tv("•  $w", TypeScale.SUB, p.text).apply { setPadding(dp(20), dp(10), dp(20), dp(10)) })
                }
                note("Shown once per address.")
                addView(LinearLayout(a).apply {
                    orientation = LinearLayout.HORIZONTAL; gravity = Gravity.END
                    addView(outlinedButton("Cancel") { d.dismiss() })
                    addView(filledButton("Send") { d.dismiss(); onSend() }, LinearLayout.LayoutParams(-2, -2).apply { marginStart = dp(12) })
                }, LinearLayout.LayoutParams(-1, -2).apply { topMargin = dp(8) })
            }
            d.setContentView(col)
            d.window?.apply {
                setBackgroundDrawableResource(android.R.color.transparent)
                setGravity(Gravity.BOTTOM)
                setLayout(android.view.ViewGroup.LayoutParams.MATCH_PARENT, android.view.ViewGroup.LayoutParams.WRAP_CONTENT)
            }
            d.show()
            d
        }
    }
}
