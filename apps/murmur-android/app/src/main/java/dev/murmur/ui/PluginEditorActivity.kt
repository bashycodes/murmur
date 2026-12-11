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
import dev.murmur.data.SystemOutput
import dev.murmur.service.MurmurService

/**
 * The plugin editor (docs/proposals/android-plugins.md, Screens 3–4): the PC's plugin as a linear
 * form (name, On, what it runs on (D187: what I say, or the selected text with one tap), output: paste / webhook / card / Tasker with its setup text / a phone app (D169), and the web address with "Sends to" and an
 * http:// hint), the optional AI step (what it is, its fields, Preview on a sample sentence), Save,
 * Test run, Add to home screen ([PluginShortcuts]) and Delete. A plugin the phone can't change (a
 * script, a graph, a newer version's) opens read-only with a banner saying why. The first save or test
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
    /** D187: "" = what I say, [Plugins.SELECTION] = the selected text. */
    private var runsOn = ""
    /** D191: the plugin's icon id, "" = none (the output's icon). */
    private var icon = ""
    /** The icon it opened with: an id another build wrote that this rule refuses is never sent back unchanged. */
    private var openedIcon = ""
    private lateinit var iconRow: DevUi.NavRow
    private lateinit var name: DevUi.FieldRow
    private lateinit var useWhen: DevUi.FieldRow
    private lateinit var on: DevUi.ToggleRow
    private var url: DevUi.FieldRow? = null
    private var urlBox: View? = null
    private var whatIsSent: View? = null
    private var sendsTo: android.widget.TextView? = null
    private var taskerBox: View? = null
    private var system = "calendar"
    private var systemBox: View? = null
    private var systemFields: android.widget.TextView? = null
    private var quiet: DevUi.ToggleRow? = null
    private lateinit var status: DevUi.Result
    internal lateinit var aiOn: DevUi.ToggleRow
    private lateinit var aiBox: View
    private lateinit var aiPrompt: DevUi.FieldRow
    private lateinit var aiFields: DevUi.FieldRow
    private lateinit var aiSample: DevUi.FieldRow
    private lateinit var aiTry: android.widget.Button
    internal lateinit var aiOut: DevUi.Result

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        ui = DevUi(this)
        val id = intent.getStringExtra(EXTRA_ID)
        row = id?.let { i -> Plugins.rows(app.settings.voiceActions).getOrNull()?.firstOrNull { it.id == i } }
        template = Plugins.TEMPLATES.firstOrNull { it.id == intent.getStringExtra(EXTRA_TEMPLATE) }
        sink = row?.sink ?: template?.sink ?: "paste"
        system = (row?.system ?: template?.system)?.takeIf { it.isNotEmpty() } ?: system
        runsOn = row?.runsOn ?: template?.runsOn.orEmpty()
        icon = row?.icon ?: template?.icon.orEmpty()
        openedIcon = icon
        render()
        // A trigger (bubble, Test run, later the wheel or a shortcut) found this host not yet accepted.
        val r = row
        if (savedInstanceState == null && intent.getBooleanExtra(EXTRA_CONSENT, false) && r != null && r.host.isNotEmpty()) {
            privacySheet(this, ui, r.host, r.hasAi) { app.settings.acceptPluginHost(r.host); run(r) }
        }
    }

    private val readOnly get() = row?.editable == false

    private fun render(): Unit = with(ui) {
        val r = row
        screen(t.bgSettings, header = { topBar(if (r == null) "New plugin" else "Edit plugin", DevUi.TopNav.BACK, { finish() }) }) {
            if (readOnly) banner().show(readOnlyWhy(r!!), Tone.WARN)
            else if (!r?.problem.isNullOrEmpty()) banner().show("${r!!.problem}: it can't run until you fix it.", Tone.WARN)
            card {
                name = fieldRow("Name", r?.name ?: template?.title?.takeIf { template?.id != "blank" }.orEmpty(),
                    InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_CAP_SENTENCES, hint = "Send to my notes") { name.setError(null) }
                name.edit.filters = arrayOf(android.text.InputFilter.LengthFilter(Plugins.MAX_NAME))
                // D170: what Auto reads to pick this plugin.
                useWhen = fieldRow("Use when…", r?.useWhen ?: template?.useWhen.orEmpty(), InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_CAP_SENTENCES,
                    hint = "I ask to add a task or a reminder", help = "One line for Auto, which picks the plugin that fits what you say.") {}
                useWhen.edit.filters = arrayOf(android.text.InputFilter.LengthFilter(Plugins.MAX_USE_WHEN))
                on = toggleRow("On", "Offered on the phone; off keeps it here unused", r?.enabled ?: true)
                iconRow = navRow(PluginIcons.res(icon) ?: PluginsActivity.iconFor(sink), "Icon", PluginIconPicker.label(icon)) {
                    if (!readOnly) PluginIconPicker.show(this@PluginEditorActivity, ui, icon) { icon = it; showIcon() }
                }
            }
            sectionLabel("Runs on")
            card { choiceRows(RUNS_ON, runsOn) { runsOn = it; showAi(); showRunsOn() }.isEnabled = !readOnly }
            sectionLabel("Output")
            card {
                if (sink in OUTPUTS.map { it.value }) {
                    val g = choiceRows(OUTPUTS, sink) { sink = it; showUrl(); showIcon() }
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
            // D165: what to set up in Tasker; the Do not disturb template (D185) has its own task.
            taskerBox = card {
                addView(tv("Tasker setup", TypeScale.META, p.muted).apply { setPadding(dp(20), dp(12), dp(20), 0) })
                val t = template?.id ?: r?.template
                // D185's template has its own action, so it replaces the shared setup.
                val setup = if (t == dev.murmur.data.DoNotDisturb.TEMPLATE) dev.murmur.data.DoNotDisturb.SETUP
                else dev.murmur.data.TaskerOutput.SETUP
                selectableText(setup, TypeScale.SUB).apply { typeface = android.graphics.Typeface.MONOSPACE }
                chipRow(chip("Copy Tasker setup") { copy(setup) })
            }
            // D169: which phone app opens, and the AI fields it reads.
            systemBox = card {
                val g = choiceRows(SystemOutput.APPS.map { DevUi.Choice(it.id, it.title) }, system) { system = it; showSystem() }
                g.isEnabled = !readOnly
                // D182: an alarm set without its screen, where the clock app allows it.
                quiet = toggleRow(QUIET, "Where the phone allows it; else the clock app opens filled in", r?.skipUi ?: template?.skipUi ?: false)
                    .also { it.onChange { showSystem() }; it.isEnabled = !readOnly }
                systemFields = tv("", TypeScale.META, p.muted).apply { setPadding(dp(20), dp(4), dp(20), dp(14)) }.also(::addView)
            }
            val (prompt, fields) = r?.ai?.let(Plugins::aiOf) ?: template?.ai ?: ("" to emptyList())
            LinearLayout(this@PluginEditorActivity).apply {
                orientation = LinearLayout.VERTICAL
                sectionLabel("AI step")
                card {
                    aiOn = toggleRow("AI reads fields", "Before the output, the AI fills in fields from what you say", r?.hasAi ?: (template?.ai != null))
                    aiOn.onChange { showAi() }
                    aiBox = LinearLayout(context).apply {
                        orientation = LinearLayout.VERTICAL
                        aiPrompt = fieldRow("What it is", prompt, InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_CAP_SENTENCES or InputType.TYPE_TEXT_FLAG_MULTI_LINE,
                            hint = "A task for my to-do list.", minLines = 2) {}
                        aiFields = fieldRow("Fields, one per line (name: what it looks like)", Plugins.fieldsText(fields),
                            InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_MULTI_LINE or InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS,
                            hint = "title\ndue: YYYY-MM-DD or null", help = AI_HINT, minLines = 3) { aiFields.setError(null) }
                        aiSample = fieldRow("Preview with", SAMPLE, InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_CAP_SENTENCES) {}
                    }.also(::addView)
                }
                aiTry = action("Preview") { preview() }
                aiOut = result()
            }.also(::addView)
            whatIsSent = note("")
            status = result()
            if (!readOnly) {
                action("Save", DevUi.Style.PRIMARY) { save { status.show("Saved", Tone.OK); status.view.postDelayed({ if (status.text == "Saved") status.show("") }, 3_000) } }
                action("Test run") { test() }
            }
            if (r != null && r.offered && !r.onSelection && PluginShortcuts.canPin(this@PluginEditorActivity)) action(ADD_TO_HOME) {
                if (!PluginShortcuts.pin(this@PluginEditorActivity, r)) status.show("Your home screen can't add it.", Tone.WARN)
            }
            if (r != null) action("Delete", DevUi.Style.DANGER) {
                confirm("Delete ${r.name}?", "It goes from this phone. A copy on your PC stays.", "Delete", onYes = { delete(r) })
            }
            if (readOnly) {
                name.edit.isEnabled = false; useWhen.edit.isEnabled = false; on.isEnabled = false; url?.edit?.isEnabled = false
                aiOn.isEnabled = false; aiPrompt.edit.isEnabled = false; aiFields.edit.isEnabled = false
            }
        }
        showUrl()
        showRunsOn()
    }

    /** D187: "Use when…" is for Auto, which never picks a selected-text plugin. */
    private fun showRunsOn() {
        (useWhen.edit.parent as View).visibility = if (runsOn == Plugins.SELECTION) View.GONE else View.VISIBLE
    }

    /** The AI card; its box only while on. */
    private fun showAi() {
        aiBox.visibility = if (aiOn.isChecked) View.VISIBLE else View.GONE
        aiTry.visibility = aiBox.visibility
        if (!aiOn.isChecked) aiOut.show("")
        aiFields.help.text = if (sink != "paste") AI_HINT else if (runsOn == Plugins.SELECTION) AI_REPLACE_NOTE else AI_PASTE_NOTE
        (whatIsSent as? android.widget.TextView)?.text = if (aiOn.isChecked) "$WHAT_IS_SENT_START and the AI's fields." else "$WHAT_IS_SENT_START and the time."
    }

    /** The AI step to save (null = off). */
    private fun aiEdit() = if (aiOn.isChecked) Plugins.ai(aiPrompt.text.trim(), Plugins.parseFields(aiFields.text)) else null

    /** Preview: the fields the AI reads out of the sample, on the engine Command Mode uses (D128). */
    private fun preview() {
        val ai = aiEdit() ?: return
        val text = aiSample.text
        Plugins.checkPreview(Plugins.parseFields(aiFields.text), text)?.let { aiOut.show(it, Tone.BAD); return }
        val names = Plugins.parseFields(aiFields.text).map { it.name }
        aiOut.show("Reading…"); aiTry.isEnabled = false
        Thread {
            val r = Plugins.interpret({ app.engine.current() }, ai.toString(), text, System.currentTimeMillis())
            runOnUiThread {
                if (isDestroyed) return@runOnUiThread
                aiTry.isEnabled = true
                r.fold({ aiOut.show(previewText(it, names), Tone.OK) }, { aiOut.show(it.message ?: Plugins.NO_FIELDS, Tone.BAD) })
            }
        }.start()
    }

    private fun readOnlyWhy(r: PluginRow) = when {
        r.problem.isNotEmpty() -> "${r.problem}: change it on your PC. You can still delete it here."
        else -> "Made on your PC with more steps than this page shows: change it there. You can still delete it here."
    }

    private fun showUrl() {
        urlBox?.visibility = if (sink == "webhook") View.VISIBLE else View.GONE
        taskerBox?.visibility = if (sink == "tasker") View.VISIBLE else View.GONE
        systemBox?.visibility = if (sink == "system") View.VISIBLE else View.GONE
        showSystem()
        whatIsSent?.visibility = urlBox?.visibility ?: View.GONE
        showSendsTo()
        showAi()
    }

    private fun showSystem() {
        val a = SystemOutput.app(system) ?: return
        quiet?.row?.visibility = if (a.id == "alarm") View.VISIBLE else View.GONE
        val does = if (skipUi()) "Sets the alarm right away, without opening the clock app." else a.does
        systemFields?.text = "$does AI fields it reads: ${a.fields.joinToString(", ") { it.name }}${if (a.id == "alarm") " (or hour and minute)" else ""}. " +
            "Without an AI step, what you say goes in ${a.fields.first().name}."
    }

    private fun skipUi() = system == "alarm" && quiet?.isChecked == true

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

    /** The Icon row after a pick: its glyph (the output's while none) and name. */
    private fun showIcon() {
        ((iconRow.view as android.view.ViewGroup).getChildAt(0) as android.widget.ImageView).setImageResource(PluginIcons.res(icon) ?: PluginsActivity.iconFor(sink))
        iconRow.setSubtitle(PluginIconPicker.label(icon))
    }

    /** Saves the form (after the privacy sheet for a new host); [then] gets the saved row. */
    private fun save(then: (PluginRow) -> Unit) {
        val n = name.text.trim()
        if (n.isEmpty()) { name.setError("Give it a name"); return }
        val s = app.settings
        val edit = Plugins.put(row?.id, n, on.isChecked, sink, url?.text.orEmpty(), template?.id.orEmpty(), aiEdit(), system, useWhen.text.trim(), skipUi(), runsOn)
        if (icon != openedIcon || PluginIconPicker.valid(icon)) edit.put("icon", icon)
        val (json, id) = Plugins.save(s.voiceActions, edit).getOrElse { e ->
            val m = e.message.orEmpty().replaceFirstChar { it.uppercase() }
            when {
                sink == "webhook" && hostOf(url?.text?.trim().orEmpty()) == null -> url?.setError(m)
                aiOn.isChecked && "field" in m -> aiFields.setError(m)
                else -> status.show(m, Tone.BAD)
            }
            return
        }
        val saved = Plugins.rows(json).getOrNull()?.firstOrNull { it.id == id } ?: return
        fun commit() { s.voiceActions = json; row = saved; template = null; then(saved) }
        if (saved.sink == "webhook" && saved.host.isNotEmpty() && !s.pluginHostAccepted(saved.host)) {
            privacySheet(this, ui, saved.host, saved.hasAi) { s.acceptPluginHost(saved.host); commit() }
        } else commit()
    }

    private fun test() = save { r ->
        if (!r.enabled) { status.show("Turn it on to test it.", Tone.WARN); return@save }
        // D187: nothing to say; it runs on a selection, from the bubble or the selection menu.
        if (r.onSelection) { status.show(TRY_SELECTION, Tone.OK); return@save }
        run(r)
    }

    private fun run(r: PluginRow) {
        startService(Intent(this, MurmurService::class.java).setAction(MurmurService.ACTION_RUN_PLUGIN).putExtra(MurmurService.EXTRA_PLUGIN_ID, r.id))
        status.show("Speak now. It stops when you pause; the bubble shows how it went.")
    }

    private fun copy(text: String) {
        getSystemService(android.content.ClipboardManager::class.java)?.setPrimaryClip(android.content.ClipData.newPlainText("Tasker setup", text))
        ui.announce("Copied")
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
        const val QUIET = "Set without opening Clock"
        const val HINT = "n8n, Make, Zapier or Home Assistant give you one. A token goes in the address."
        const val WHAT_IS_SENT_START = "What is sent: the cleaned text, the raw transcript, the app's name, the time"
        const val AI_HINT = "The AI engine you chose for commands reads these out of the cleaned text. If it can't, nothing is sent and the text stays in History."
        const val AI_PASTE_NOTE = "With Paste here, it types the field named text (else the first field) instead of what you said; if that is empty, what you said."
        const val AI_REPLACE_NOTE = "With Paste here, the field named text (else the first field) replaces the selected text; if that is empty, the selection stays."
        const val TRY_SELECTION = "Saved. Select text in any app, hold the bubble and pick it, or choose Murmur in the selection menu."
        const val SAMPLE = "Remind me to water the plants tomorrow morning"

        /** D187: what the plugin runs on. */
        internal val RUNS_ON = listOf(
            DevUi.Choice("", "What I say", "You speak; the output gets what you said"),
            DevUi.Choice(Plugins.SELECTION, "Selected text", "One tap on selected text, no speaking; Paste here replaces it"),
        )

        /** A Preview's fields in the step's order, `name: value` like the pop-up ("—" = not said). */
        internal fun previewText(fieldsJson: String, names: List<String>): String {
            val o = org.json.JSONObject(fieldsJson)
            return names.joinToString("\n") { k -> "$k: " + (if (o.isNull(k)) "—" else o.optString(k)) }
        }

        internal val OUTPUTS = listOf(
            DevUi.Choice("paste", "Paste here", "Types it into the field you are in"),
            DevUi.Choice("webhook", "Send to a webhook", "Posts it as JSON to a web address"),
            DevUi.Choice("popup", "Show in a card", "Shows it above the bubble, with Copy"),
            DevUi.Choice("tasker", "Send to Tasker", "Hands it to a Tasker task on this phone"),
            DevUi.Choice("system", "Open a phone app", "Fills in an event, contact, email or text for you to confirm, or sets a timer or alarm"),
        )

        fun edit(c: Context, id: String): Intent = Intent(c, PluginEditorActivity::class.java).putExtra(EXTRA_ID, id)
        /** Opens plugin [id] with its privacy sheet; Send accepts the host and runs it. */
        fun consent(c: Context, id: String): Intent = edit(c, id).putExtra(EXTRA_CONSENT, true)
        fun create(c: Context, template: String): Intent = Intent(c, PluginEditorActivity::class.java).putExtra(EXTRA_TEMPLATE, template)

        /**
         * Screen 4, the privacy sheet: the host in bold, what is sent, Send / Cancel, "Shown once per
         * address". [onSend] runs on Send only.
         */
        internal fun privacySheet(a: Activity, ui: DevUi, host: String, ai: Boolean = false, onSend: () -> Unit): Dialog = with(ui) {
            val d = Dialog(a)
            val lead = SpannableStringBuilder("Text leaves this phone for ").apply {
                val s = length; append(host); setSpan(StyleSpan(android.graphics.Typeface.BOLD), s, length, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE); append(".")
            }
            val col = LinearLayout(a).apply {
                orientation = LinearLayout.VERTICAL
                setPadding(dp(20), dp(24), dp(20), dp(16))
                background = rounded(t.bgSettings, 28)
                filterTouchesWhenObscured = true // Send lets text leave the phone: no taps through an overlay
                addView(tv("Before it sends", TypeScale.HEADING, p.text, TypeScale.W_BOLD).apply { isAccessibilityHeading = true })
                addView(tv(lead, TypeScale.SUB, p.text).apply { setPadding(0, dp(10), 0, dp(6)) })
                card {
                    for (w in listOf("Your cleaned text", "The raw transcript", "The app's name", "The time") + listOfNotNull("The AI's fields".takeIf { ai })) addView(tv("•  $w", TypeScale.SUB, p.text).apply { setPadding(dp(20), dp(10), dp(20), dp(10)) })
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
