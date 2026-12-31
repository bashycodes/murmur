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
import dev.murmur.data.PluginField
import dev.murmur.data.PluginRow
import dev.murmur.data.Plugins
import dev.murmur.data.SystemOutput
import dev.murmur.service.MurmurService

/**
 * The plugin editor (docs/proposals/android-plugins.md, Screens 3–4): the PC's plugin as a linear form. On the page: the
 * icon and name, a webhook's address (with "Sends to", an http:// hint and what is sent), its key and "Ask before
 * sending", and Test run. The rest is under More ([Plugins.expert] says when that starts open), and what is not shown is
 * saved as it was: "Use when…", the output with its phone app (D169) or Tasker setup, a webhook's body, the AI step with
 * its Preview. Save is in the top bar, Add to home screen ([PluginShortcuts]) and Delete in its ⋮.
 * A plugin the phone can't change (a script, a graph, a newer version's) opens read-only with a banner saying why. The
 * first save or test for a new webhook host shows the privacy sheet (what leaves the phone; once per address).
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
    /** D191: the plugin's icon id, "" = none (the output's icon). */
    private var icon = ""
    /** The icon it opened with: an id another build wrote that this rule refuses is never sent back unchanged. */
    private var openedIcon = ""
    /** [form] as it is saved: leaving asks only when something differs. */
    private var kept: List<Any?> = emptyList()
    internal lateinit var iconButton: android.widget.ImageButton
    private var menuButton: View? = null
    internal lateinit var more: DevUi.Expander
    internal lateinit var name: DevUi.FieldRow
    internal lateinit var useWhen: DevUi.FieldRow
    internal var url: DevUi.FieldRow? = null
    /** D210: the webhook's JSON body template ("" = the usual body). */
    internal var body: DevUi.FieldRow? = null
    /** D256: the header the webhook's key goes in, and the key (typed only; what is saved shows as its placeholder). */
    internal var keyHeader: DevUi.FieldRow? = null
    internal var key: DevUi.FieldRow? = null
    /** The key's two fields, and the button that opens them. */
    private var keyBox: View? = null
    private var addKey: View? = null
    /** The address the saved key is for; null = none saved. */
    private var savedKeyFor: String? = null
    /** D210: ask before sending; not for a paste. */
    internal var ask: DevUi.ToggleRow? = null
    /** [ask]'s card: under the web address for a webhook, else in [askMore]. */
    private lateinit var askBox: View
    private lateinit var askHere: LinearLayout
    private lateinit var askMore: LinearLayout
    private var bodyBox: View? = null
    private var urlBox: View? = null
    private var whatIsSent: View? = null
    private var sendsTo: android.widget.TextView? = null
    private var taskerBox: View? = null
    private var system = "calendar"
    private var outputs: DevUi.ChoiceGroup<String>? = null
    private lateinit var apps: DevUi.ChoiceGroup<String>
    private var systemBox: View? = null
    private var systemFields: android.widget.TextView? = null
    private var quiet: DevUi.ToggleRow? = null
    /** What Save did, or why it can't. */
    private var status: DevUi.Result? = null
    /** Under Test run: "Speak now…", why it can't run or be pinned. */
    private lateinit var runStatus: DevUi.Result
    internal lateinit var aiOn: DevUi.ToggleRow
    private lateinit var aiBox: View
    internal lateinit var aiPrompt: DevUi.FieldRow
    internal lateinit var aiFields: DevUi.FieldRow
    /** D211: the fields looked up in the phone's contacts, by name ("to"). */
    internal lateinit var aiContact: DevUi.FieldRow
    private lateinit var aiSample: DevUi.FieldRow
    private lateinit var aiTry: android.widget.Button
    internal lateinit var aiOut: DevUi.Result

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        ui = DevUi(this)
        // The id of a new plugin's first save outlives the page: a second one would make a second plugin.
        val id = savedInstanceState?.getString(EXTRA_ID) ?: intent.getStringExtra(EXTRA_ID)
        row = id?.let { i -> Plugins.rows(app.settings.voiceActions).getOrNull()?.firstOrNull { it.id == i } }
        if (row == null) template = Plugins.TEMPLATES.firstOrNull { it.id == intent.getStringExtra(EXTRA_TEMPLATE) }
        sink = row?.sink ?: template?.sink ?: "paste"
        system = (row?.system ?: template?.system)?.takeIf { it.isNotEmpty() } ?: system
        icon = row?.icon ?: template?.icon.orEmpty()
        openedIcon = icon
        render()
        // A trigger (bubble, Test run, later the wheel or a shortcut) found this host not yet accepted.
        val r = row
        if (savedInstanceState == null && intent.getBooleanExtra(EXTRA_CONSENT, false) && r != null && r.host.isNotEmpty()) {
            privacySheet(this, ui, r.host, r.hasAi) { app.settings.acceptPluginHost(r.host); run(r) }
        }
        // D211: a run of a plugin with a contact field asks for Contacts once, then runs (allowed or not).
        if (savedInstanceState == null && intent.getBooleanExtra(EXTRA_CONTACTS, false) && r != null) askContactsThen(r)
    }

    private val readOnly get() = row?.editable == false

    /** A9: what the ⋮ holds now: Add to home screen and Delete, once the plugin is saved. */
    private fun menuItems(): List<Pair<String, () -> Unit>> {
        val r = row ?: return emptyList()
        return listOfNotNull(
            (ADD_TO_HOME to { if (!PluginShortcuts.pin(this, r)) runStatus.show("Your home screen can't add it.", Tone.WARN) })
                .takeIf { r.offered && PluginShortcuts.canPin(this) },
            "Delete" to { ui.confirm("Delete ${r.name}?", "It goes from this phone. A copy on your PC stays.", "Delete", onYes = { delete(r) }) },
        )
    }

    private fun showMenu(anchor: View) {
        val items = menuItems()
        android.widget.PopupMenu(this, anchor).apply {
            items.forEachIndexed { i, (label, _) -> menu.add(0, i, i, label) }
            setOnMenuItemClickListener { items[it.itemId].second(); true }
        }.show()
    }

    private fun render(): Unit = with(ui) {
        val r = row
        val title = template?.takeIf { it.id != "blank" }?.title ?: if (r == null) "New plugin" else "Edit plugin"
        screen(t.bgSettings, header = {
            val bar = topBar(title, DevUi.TopNav.BACK, { leave() }, actions = listOf(DevUi.TopAction(dev.murmur.R.drawable.ic_lw_more, MORE) { showMenu(menuButton!!) }))
            menuButton = bar.actions.single().also { it.visibility = if (r == null) View.GONE else View.VISIBLE }
            if (!readOnly) saveBar(bar) { save { status?.run { show("Saved", Tone.OK); view.postDelayed({ if (text == "Saved") show("") }, 3_000) } } }
            // Under the bar, so it is seen however far the form is scrolled.
            status = result()
        }) {
            if (readOnly) banner().show(readOnlyWhy(r!!), Tone.WARN)
            else if (!r?.problem.isNullOrEmpty()) banner().show("${r!!.problem}: it can't run until you fix it.", Tone.WARN)
            card {
                addView(LinearLayout(context).apply {
                    gravity = Gravity.BOTTOM
                    iconButton = iconButton(dev.murmur.R.drawable.ic_lw_plus, "Icon") {
                        PluginIconPicker.show(this@PluginEditorActivity, ui, icon) { icon = it; showIcon() }
                    }.apply { background = ripple(outlined(p.field, 10), 10); isEnabled = !readOnly }
                    addView(iconButton, LinearLayout.LayoutParams(dp(52), dp(52)).apply { marginStart = dp(20); bottomMargin = dp(12) })
                    addView(LinearLayout(context).apply {
                        orientation = LinearLayout.VERTICAL
                        name = fieldRow("Name", r?.name ?: template?.title?.takeIf { template?.id != "blank" }.orEmpty(),
                            InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_CAP_SENTENCES, hint = "Send to my notes") { name.setError(null); showUseWhen() }
                    }, LinearLayout.LayoutParams(0, -2, 1f).apply { marginStart = -dp(8) })
                })
                name.edit.filters = arrayOf(android.text.InputFilter.LengthFilter(Plugins.MAX_NAME))
            }
            urlBox = card {
                item {
                    url = fieldRow("Web address", r?.url.orEmpty(), InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_URI,
                        hint = "https://hooks.example.com/…", help = HINT) { url?.setError(null); showSendsTo() }
                    url!!.edit.apply {
                        transformationMethod = QueryMask
                        setOnFocusChangeListener { v, has -> (v as android.widget.EditText).transformationMethod = if (has) null else QueryMask }
                    }
                    sendsTo = tv("", TypeScale.META, p.muted).apply { setPadding(dp(20), 0, dp(20), dp(4)) }.also(::addView)
                    whatIsSent = tv("", TypeScale.META, p.muted).apply { setPadding(dp(20), 0, dp(20), dp(14)) }.also(::addView)
                }
                addKey = chipRow(chip(ADD_KEY) { openKey(); key!!.edit.requestFocus() }.apply { isEnabled = !readOnly }).apply { setPadding(paddingLeft, dp(14), paddingRight, paddingBottom) }
                keyBox = item {
                    key = secretRow("Key", "", KEY_HELP, "key", onEdit = { key?.setError(null) }, onClear = ::clearKey)
                    keyHeader = fieldRow("Header name", r?.keyHeader.orEmpty(), InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS,
                        hint = "X-Api-Key") { keyHeader?.setError(null) }
                    visibility = View.GONE
                }
            }
            askHere = LinearLayout(context).apply {
                askBox = card { ask = toggleRow(ASK, "Shows it with Send and Cancel first", r?.confirm ?: false).also { it.isEnabled = !readOnly } }
            }.also(::addView)
            if (!readOnly) action("Test run") { test() }
            runStatus = result()
            more = expandRow(null, "More", "", r != null && Plugins.expert(r)) { more() }
            more.header.apply {
                background = ripple(rounded(p.surface, 24), 24)
                (layoutParams as LinearLayout.LayoutParams).apply { topMargin = dp(12); bottomMargin = dp(8) }
            }
            if (readOnly) for (e in listOf(name, useWhen, url!!, body!!, keyHeader!!, key!!, aiPrompt, aiFields, aiContact)) e.edit.isEnabled = false
            if (readOnly) aiOn.isEnabled = false
        }
        loadKey(r)
        if (!r?.keyHeader.isNullOrEmpty()) openKey()
        showIcon()
        showUrl()
        showUseWhen()
        kept = form()
    }

    /** What Save saves. */
    private fun form(): List<Any?> = (typed() - aiSample).map { it.text } + listOf(key!!.text, sink, system, icon, ask!!.isChecked, quiet!!.isChecked, aiOn.isChecked)

    private fun leave() = if (form() == kept) finish() else ui.confirmDiscard()

    @Deprecated("Deprecated in Java")
    override fun onBackPressed() = leave()

    /** What few plugins need: all of it is saved, shown or not. */
    private fun LinearLayout.more(): Unit = with(ui) {
        val r = row
        card {
            // D170: what Auto reads to pick this plugin.
            useWhen = fieldRow("Use when…", r?.useWhen ?: template?.useWhen.orEmpty(), InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_CAP_SENTENCES,
                help = USE_WHEN_HELP) { showUseWhen() }
            useWhen.edit.filters = arrayOf(android.text.InputFilter.LengthFilter(Plugins.MAX_USE_WHEN))
        }
        sectionLabel("Output")
        card {
            if (sink in OUTPUTS.map { it.value }) {
                outputs = choiceRows(OUTPUTS, sink) { sink = it; showUrl(); showIcon() }.also { it.isEnabled = !readOnly }
            } else infoRow("Output", Plugins.does(r!!))
        }
        bodyBox = card {
            body = fieldRow("Body (optional)", r?.body.orEmpty(),
                InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_MULTI_LINE or InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS,
                hint = BODY_HINT, help = BODY_HELP, minLines = 3) { body?.setError(null); showSent() }
            body!!.edit.typeface = android.graphics.Typeface.MONOSPACE
        }
        // D165: what to set up in Tasker; the Do not disturb template (D185) has its own task.
        taskerBox = card {
            addView(tv("Tasker setup", TypeScale.META, p.muted).apply { setPadding(dp(20), dp(12), dp(20), 0) })
            // D185's and D209's templates have their own action, so they replace the shared setup.
            val setup = when (templateId) {
                dev.murmur.data.DoNotDisturb.TEMPLATE -> dev.murmur.data.DoNotDisturb.SETUP
                dev.murmur.data.PlaySong.TEMPLATE -> dev.murmur.data.PlaySong.SETUP
                else -> dev.murmur.data.TaskerOutput.SETUP
            }
            selectableText(setup, TypeScale.SUB).apply { typeface = android.graphics.Typeface.MONOSPACE }
            chipRow(chip("Copy setup") { copy(setup) })
        }
        // D169: which phone app opens, and the AI fields it reads.
        systemBox = card {
            apps = choiceRows(SystemOutput.APPS.map { DevUi.Choice(it.id, it.title) }, system) { system = it; showSystem() }
            apps.isEnabled = !readOnly
            // D182: an alarm set without its screen, where the clock app allows it.
            quiet = toggleRow(QUIET, "Where the phone allows it; else the clock app opens filled in", r?.skipUi ?: template?.skipUi ?: false)
                .also { it.onChange { showSystem() }; it.isEnabled = !readOnly }
            systemFields = tv("", TypeScale.META, p.muted).apply { setPadding(dp(20), dp(4), dp(20), dp(14)) }.also(::addView)
        }
        askMore = LinearLayout(context).also(::addView)
        val (prompt, fields) = r?.ai?.let(Plugins::aiOf) ?: template?.ai ?: ("" to emptyList())
        sectionLabel("AI step")
        card {
            aiOn = toggleRow("AI reads fields", "Before the output, the AI fills in fields from what you say", r?.hasAi ?: (template?.ai != null))
            aiOn.onChange { showAi() }
            aiBox = LinearLayout(context).apply {
                orientation = LinearLayout.VERTICAL
                aiPrompt = fieldRow("What it is", prompt, InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_CAP_SENTENCES or InputType.TYPE_TEXT_FLAG_MULTI_LINE,
                    hint = "A task for my to-do list.", minLines = 2) { aiPrompt.setError(null) }
                aiFields = fieldRow("Fields, one per line (name: what it looks like)", Plugins.fieldsText(fields),
                    InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_MULTI_LINE or InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS,
                    hint = "title\ndue: YYYY-MM-DD or null", help = AI_HINT, minLines = 3) { aiFields.setError(null) }
                aiContact = fieldRow(CONTACT_FIELD, contactText(fields),
                    InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS, hint = "to", help = CONTACT_HELP) { aiContact.setError(null) }
                aiSample = fieldRow("Preview with", Plugins.sampleFor(templateId), InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_CAP_SENTENCES) {}
            }.also(::addView)
        }
        aiTry = action("Preview") { preview() }
        aiOut = result()
    }

    // ---- the typed form over a rotation or a stopped process ----

    private fun typed() = listOf(name, useWhen, url!!, body!!, keyHeader!!, aiPrompt, aiFields, aiContact, aiSample)

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        outState.putString(EXTRA_ID, row?.id)
        outState.putStringArray(STATE_TEXTS, typed().map { it.text }.toTypedArray())
        outState.putStringArray(STATE_PICKS, arrayOf(sink, system, icon))
        outState.putBooleanArray(STATE_SWITCHES, booleanArrayOf(ask!!.isChecked, quiet!!.isChecked, aiOn.isChecked, more.expanded, keyBox!!.visibility == View.VISIBLE))
    }

    /** After the platform's own restore, which goes by view ids that are new each time. */
    override fun onRestoreInstanceState(savedInstanceState: Bundle) {
        super.onRestoreInstanceState(savedInstanceState)
        // Always, also with nothing: in a new process the ids can match other fields', and the platform puts their text here.
        @Suppress("DEPRECATION") val typedKey = lastNonConfigurationInstance as? String
        key?.text = typedKey.orEmpty()
        val texts = savedInstanceState.getStringArray(STATE_TEXTS) ?: return
        val picks = savedInstanceState.getStringArray(STATE_PICKS) ?: return
        val on = savedInstanceState.getBooleanArray(STATE_SWITCHES) ?: return
        typed().forEachIndexed { i, f -> if (f.text != texts[i]) f.text = texts[i] }
        sink = picks[0]; system = picks[1]; icon = picks[2]
        outputs?.select(sink); apps.select(system)
        ask!!.isChecked = on[0]; quiet!!.isChecked = on[1]; aiOn.isChecked = on[2]; more.expanded = on[3]
        if (on[4]) openKey()
        showIcon(); showUrl(); showUseWhen()
    }

    /** A typed key outlives a rotation in memory only: saved state can reach the disk. */
    @Deprecated("platform Activity API")
    override fun onRetainNonConfigurationInstance(): Any? = key?.text?.takeIf { it.isNotEmpty() }

    private val templateId get() = template?.id ?: row?.template

    /** A10: "Use when…"'s placeholder, and a warning under it while it is empty. */
    private fun showUseWhen() {
        if (!::useWhen.isInitialized || !::name.isInitialized) return
        ui.hint(useWhen.edit, Plugins.useWhenHint(templateId, name.text))
        val empty = useWhen.text.isBlank() && !readOnly
        useWhen.help.text = if (empty) NO_USE_WHEN else USE_WHEN_HELP
        useWhen.help.setTextColor(if (empty) ui.t.badgeWarnFg else ui.p.muted)
    }

    /** The AI card; its box only while on. */
    private fun showAi() {
        aiBox.visibility = if (aiOn.isChecked) View.VISIBLE else View.GONE
        aiTry.visibility = aiBox.visibility
        if (!aiOn.isChecked) aiOut.show("")
        aiFields.help.text = if (sink != "paste") AI_HINT else AI_PASTE_NOTE
        showSent()
    }

    private fun showSent() {
        (whatIsSent as? android.widget.TextView)?.text = when {
            !body?.text.isNullOrBlank() -> "What is sent: the Body, filled in."
            aiOn.isChecked -> "$WHAT_IS_SENT_START, the time and the AI's fields."
            else -> "$WHAT_IS_SENT_START and the time."
        }
    }

    private fun contactText(fields: List<PluginField>) = fields.filter { it.contact }.joinToString(", ") { it.name }

    /** The saved AI step while its fields say what it says: sent back as it is, so nothing the boxes can't hold is lost. */
    private fun savedAi(): org.json.JSONObject? {
        val r = row?.takeIf { it.ai.isNotEmpty() } ?: return null
        val (prompt, fields) = Plugins.aiOf(r.ai)
        return org.json.JSONObject(r.ai).takeIf { aiPrompt.text == prompt && aiFields.text == Plugins.fieldsText(fields) && aiContact.text == contactText(fields) }
    }

    /** D211: the names typed in the Contact field box. */
    private fun contactNames() = aiContact.text.split(',').map { it.trim() }.filter { it.isNotEmpty() }

    /** The AI step to save (null = off). */
    private fun aiEdit() = if (aiOn.isChecked) savedAi() ?: Plugins.ai(aiPrompt.text.trim(), Plugins.parseFields(aiFields.text).map { it.copy(contact = it.name in contactNames()) }) else null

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

    /** D265: [preview] may have loaded the engine with the bubble turned off. */
    override fun onStop() { super.onStop(); if (!isChangingConfigurations) app.engine.letGo() }

    private fun readOnlyWhy(r: PluginRow) = when {
        r.problem.isNotEmpty() -> "${r.problem}: change it on your PC."
        else -> "Made on your PC: change it there."
    }

    private fun showUrl() {
        urlBox?.visibility = if (sink == "webhook") View.VISIBLE else View.GONE
        taskerBox?.visibility = if (sink == "tasker") View.VISIBLE else View.GONE
        systemBox?.visibility = if (sink == "system") View.VISIBLE else View.GONE
        bodyBox?.visibility = urlBox?.visibility ?: View.GONE
        val askIn = if (sink == "webhook") askHere else askMore
        if (askBox.parent !== askIn) { (askBox.parent as android.view.ViewGroup).removeView(askBox); askIn.addView(askBox) }
        askBox.visibility = if (sink == "paste") View.GONE else View.VISIBLE
        ask?.setTitle(if (sink == "webhook") ASK else ASK_RUN)
        showSystem()
        showSendsTo()
        showAi()
    }

    private fun showSystem() {
        val a = SystemOutput.app(system) ?: return
        quiet?.row?.visibility = if (a.id == "alarm") View.VISIBLE else View.GONE
        val does = if (skipUi()) "Sets the alarm right away, without opening the clock app." else a.does
        systemFields?.text = "$does Fields: ${a.fields.joinToString(", ") { it.name }}."
    }

    private fun skipUi() = system == "alarm" && quiet?.isChecked == true

    private fun loadKey(r: PluginRow?) {
        savedKeyFor = r?.takeIf { it.keyHeader.isNotEmpty() }?.let { app.cloudKeys.saved(Plugins.keyId(it.id)) }?.address
        showKey()
    }

    /** The key's two fields in place of the button. */
    private fun openKey() { addKey?.visibility = View.GONE; keyBox?.visibility = View.VISIBLE }

    /** Clear: what was typed, else the saved key. */
    private fun clearKey(f: DevUi.FieldRow) {
        if (f.text.isNotEmpty()) return f.edit.setText("")
        val r = row?.takeIf { f.edit.isEnabled } ?: return
        forgetKey(r.id); loadKey(r)
    }

    /** The Key field's placeholder: whether one is saved for this address, and nothing of the key itself. */
    private fun showKey() {
        val k = key ?: return
        ui.hint(k.edit, if (savedKeyFor != null && savedKeyFor == url?.text?.trim()) KEY_SAVED else "Paste key")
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
        showKey()
    }

    /** Where [u] sends, for the hint only (Rust checks the address on save). */
    private fun hostOf(u: String): String? = android.net.Uri.parse(u).takeIf { it.scheme?.lowercase() in setOf("http", "https") }?.host?.ifEmpty { null }

    /** The icon's button: its glyph (the output's while none) and name. */
    private fun showIcon() {
        iconButton.setImageResource(PluginIcons.res(icon) ?: PluginsActivity.iconFor(sink))
        iconButton.contentDescription = "Icon, ${PluginIconPicker.label(icon)}"
    }

    /** Why [f] can't be saved, with [f] in view and focused, also when it is under More. */
    private fun refuse(f: DevUi.FieldRow?, why: String) {
        f ?: return
        if (generateSequence<Any>(f.edit) { (it as View).parent as? View }.any { it === more.body }) more.expanded = true
        f.edit.requestFocus()
        // After the focus: the address unmasks then, which counts as typing and would clear it.
        f.setError(why)
        f.edit.post { ui.currentScroll()?.let { ScrollReveal.focused(it, ui.dp(48)) } }
    }

    /** Saves the form (after the privacy sheet for a new host); [then] gets the saved row. */
    private fun save(then: (PluginRow) -> Unit) {
        val n = name.text.trim()
        if (n.isEmpty()) { refuse(name, "Give it a name"); return }
        if (aiOn.isChecked && savedAi() == null) contactNames().firstOrNull { c -> Plugins.parseFields(aiFields.text).none { it.name == c } }?.let { refuse(aiContact, "No field named $it"); return }
        val s = app.settings
        val typed = key?.text?.trim().orEmpty().takeIf { sink == "webhook" }.orEmpty()
        if (typed.isNotEmpty() && keyHeader?.text.isNullOrBlank()) { refuse(keyHeader, "Name the header the key goes in"); return }
        val edit = Plugins.put(row?.id, n, row?.enabled ?: true, sink, url?.text.orEmpty(), template?.id.orEmpty(), aiEdit(), system, useWhen.text.trim(),
            // A paste asks nothing and only an alarm sets itself, but what was stored for another reason stays.
            skipUi = if (system == row?.system) quiet?.isChecked == true else skipUi(),
            body = body?.text.orEmpty(), confirm = ask?.isChecked == true && (sink != "paste" || row?.sink == "paste"), keyHeader = keyHeader?.text?.trim().orEmpty(), key = typed)
        if (icon != openedIcon || PluginIconPicker.valid(icon)) edit.put("icon", icon)
        val (json, id) = Plugins.save(s.voiceActions, edit).getOrElse { e ->
            val m = e.message.orEmpty().replaceFirstChar { it.uppercase() }
            when {
                typed.isNotEmpty() && m.startsWith("The key must") -> refuse(key, m)
                aiOn.isChecked && m.startsWith("The AI step's text") -> refuse(aiPrompt, m)
                sink == "webhook" && (hostOf(url?.text?.trim().orEmpty()) == null || "https://" in m) -> refuse(url, m)
                sink == "webhook" && "header" in m -> refuse(keyHeader, m)
                sink == "webhook" && m.contains("body template", ignoreCase = true) -> refuse(body, m)
                aiOn.isChecked && "field" in m -> refuse(aiFields, m)
                else -> status?.show(m, Tone.BAD)
            }
            return
        }
        val saved = Plugins.rows(json).getOrNull()?.firstOrNull { it.id == id } ?: return
        // Sealed before anything is saved: sealing can fail.
        val keep = runCatching { typed.takeIf { it.isNotEmpty() }?.let { app.cloudKeys.sealed(Plugins.keyId(id), it, saved.url) } }
            .getOrElse { refuse(key, "The key couldn't be saved on this phone"); return }
        fun commit() {
            if (saved.keyHeader.isEmpty()) forgetKey(id)
            keep?.invoke()
            s.voiceActions = json; row = saved; template = null; menuButton?.visibility = View.VISIBLE
            key?.text = ""; loadKey(saved)
            kept = form()
            then(saved)
        }
        if (saved.sink == "webhook" && saved.host.isNotEmpty() && !s.pluginHostAccepted(saved.host)) {
            privacySheet(this, ui, saved.host, saved.hasAi) { s.acceptPluginHost(saved.host); commit() }
        } else commit()
    }

    private fun test() = save { r ->
        if (!r.enabled) { runStatus.show("Turn it on in Plugins to test it.", Tone.WARN); return@save }
        askContactsThen(r)
    }

    /** The plugin [askContactsThen] runs once the Contacts prompt is answered. */
    private var afterContacts: PluginRow? = null

    /** D211: [r] with a contact field asks for Contacts the first time (never again, whatever the answer), then runs. */
    private fun askContactsThen(r: PluginRow) {
        if (dev.murmur.data.Contacts.fields(r.ai).isEmpty() || app.settings.contactsAsked || dev.murmur.data.Contacts.allowed(this)) return run(r)
        afterContacts = r
        requestPermissions(arrayOf(android.Manifest.permission.READ_CONTACTS), REQ_CONTACTS)
    }

    override fun onRequestPermissionsResult(requestCode: Int, permissions: Array<out String>, grantResults: IntArray) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults)
        if (requestCode != REQ_CONTACTS) return
        app.settings.contactsAsked = true
        afterContacts?.let { afterContacts = null; run(it) }
    }

    private fun run(r: PluginRow) {
        startService(Intent(this, MurmurService::class.java).setAction(MurmurService.ACTION_RUN_PLUGIN).putExtra(MurmurService.EXTRA_PLUGIN_ID, r.id))
        runStatus.show("Speak now. It stops when you pause; the bubble shows how it went.")
    }

    private fun copy(text: String) {
        getSystemService(android.content.ClipboardManager::class.java)?.setPrimaryClip(android.content.ClipData.newPlainText("Copy setup", text))
        ui.announce("Copied")
    }

    private fun forgetKey(id: String) { if (app.cloudKeys.has(Plugins.keyId(id))) app.cloudKeys.remove(Plugins.keyId(id)) }

    private fun delete(r: PluginRow) {
        Plugins.save(app.settings.voiceActions, Plugins.delete(r.id))
            .onSuccess { app.settings.voiceActions = it.first; forgetKey(r.id); finish() }
            .onFailure { runStatus.show(it.message.orEmpty(), Tone.BAD) }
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
        const val EXTRA_CONTACTS = "contacts"
        private const val REQ_CONTACTS = 7
        const val CONTACT_FIELD = "Contact field (optional)"
        const val CONTACT_HELP = "Found in your contacts. Adds {{fields.to.phone}} and {{fields.to.name}}."
        const val ADD_TO_HOME = "Add to home screen"
        const val MORE = "More options"
        const val QUIET = "Set without opening Clock"
        const val HINT = "From n8n, Make, Zapier or Home Assistant"
        const val WHAT_IS_SENT_START = "What is sent: the cleaned text, the raw transcript, the app's name"
        const val ASK = "Ask before sending"
        const val ASK_RUN = "Ask before running"
        const val ADD_KEY = "Add a key"
        const val KEY_SAVED = "Saved"
        private const val STATE_TEXTS = "texts"
        private const val STATE_PICKS = "picks"
        private const val STATE_SWITCHES = "switches"
        const val BODY_HINT = "{\"text\":\"{{text}}\"}"
        const val BODY_HELP = "Values: text, raw, app, time, timezone, id, source, fields.name"
        const val KEY_HELP = "Kept on this phone, for this address only"
        const val AI_HINT = "Read from what you say. If they can't be, nothing is sent."
        const val AI_PASTE_NOTE = "Pastes the field named text, or the first field."
        const val USE_WHEN_HELP = "One line for Auto, which picks the plugin that fits what you say."
        const val NO_USE_WHEN = "Fill this in so Auto knows when to pick it."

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
            DevUi.Choice("system", "Open a phone app", "Event, contact, email, text, timer or alarm"),
        )

        fun edit(c: Context, id: String): Intent = Intent(c, PluginEditorActivity::class.java).putExtra(EXTRA_ID, id)
        /** Opens plugin [id] with its privacy sheet; Send accepts the host and runs it. */
        fun consent(c: Context, id: String): Intent = edit(c, id).putExtra(EXTRA_CONSENT, true)
        /** D211: opens plugin [id], asks for Contacts, then runs it. */
        fun contacts(c: Context, id: String): Intent = edit(c, id).putExtra(EXTRA_CONTACTS, true)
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
