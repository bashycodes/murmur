package dev.murmur.ui

import android.app.Activity
import android.app.AlertDialog
import android.text.InputType
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.widget.AdapterView
import android.widget.ArrayAdapter
import android.widget.LinearLayout
import android.widget.Spinner
import android.widget.TextView
import android.widget.Toast
import dev.murmur.MurmurApp
import dev.murmur.R
import dev.murmur.core.NativeMurmurCore
import dev.murmur.data.CloudCatalog
import dev.murmur.data.CloudText
import dev.murmur.data.Functions
import dev.murmur.data.Functions.Engine
import dev.murmur.data.Functions.Fn
import dev.murmur.data.Settings
import dev.murmur.data.SettingsPages.Page
import dev.murmur.data.SettingsSummary
import dev.murmur.service.ReadAloud
import dev.murmur.service.SpeechPlayer
import java.io.File

/**
 * Settings → Functions (D178; Windows' Functions page, D177): one tile per function, each with one
 * engine dropdown and that function's own options (model, voice, the phone's voice per language,
 * the target language). An engine that isn't set up is listed disabled with why, and the tile
 * links to Engines. A pick applies at once ([Functions.set]); what else it moves and OpenRouter's consent are asked first, in one dialog.
 * Calls run on this phone only and are listed for clarity.
 */
internal class FunctionsPage(
    private val activity: Activity,
    private val ui: DevUi,
    /** SettingsActivity.applyNow: writes [Settings] and runs its effects (the AI model loads or unloads). */
    private val update: (Settings.() -> Settings) -> Unit,
    private val open: (Page) -> Unit,
    /** "Translate into" (shared with the Carousel's Translate row); calls back once picked. */
    private val pickTranslateTo: (() -> Unit) -> Unit,
    private val translateName: (String) -> String,
) {
    private val app get() = MurmurApp.of(activity)
    private lateinit var box: LinearLayout
    /** What the tiles show now; [refresh] rebuilds them only when it changes (keeps TalkBack focus and typed text). */
    private var shown: String? = null

    /** One dropdown entry: an engine ([missing] = why it can't be picked), "Off", or the "Choose an engine" prompt. */
    private data class Item(val engine: Engine, val label: String, val enabled: Boolean)

    fun render(col: LinearLayout) = with(ui) {
        col.note(INTRO)
        box = LinearLayout(ctx).apply { orientation = LinearLayout.VERTICAL }.also(col::addView)
        col.note(FOOT)
        refresh()
    }

    fun refresh() {
        val d = app.dev.load()
        val s = app.settings.load()
        val setup = app.functionsSetup(s)
        val rows = Fn.entries.map { f ->
            Triple(f, Functions.engine(d, f), Functions.offered(f).map { it to Functions.missing(d, setup, f, it) })
        }
        val key = rows.joinToString("|") + d.functions + s.translateTo + s.readAloudMurmurVoice + d.cloud.stt.model + d.cloud.cleanup.model +
            d.cloud.customCleanup.model + s.llmEnabled + app.settings.llmModelPath + app.settings.modelPath + app.settings.parakeetPath
        if (key == shown) return
        shown = key
        box.removeAllViews()
        for ((f, e, opts) in rows) box.tile(f, e, opts, s)
    }

    private fun LinearLayout.tile(f: Fn, e: Engine?, opts: List<Pair<Engine, String?>>, s: Settings) = with(ui) {
        sectionLabel(f.title.uppercase())
        card {
            engineRow(f, e, opts)
            // D178: on OpenRouter without this function's own OK (a restore, an upgrade): ask it here.
            if (e == Engine.OPENROUTER && f !in app.dev.load().openRouterConsent) {
                navRow(R.drawable.ic_dev_cloud, GIVE_OK, Functions.needsConsent(f)) { pick(f, Engine.OPENROUTER) }
            }
            val missing = opts.filter { it.second != null }
            if (missing.isNotEmpty() && f != Fn.CALLS) {
                navRow(R.drawable.ic_dev_server, EnginesActivity.SET_UP_IN_ENGINES, missing.joinToString(" · ") { "${it.first.label}: ${it.second}" }) {
                    EnginesActivity.open(activity)
                }
            }
            options(f, e, s)
        }
    }

    /** "Engine" and its dropdown, labelled "<function> engine" (labelFor), so TalkBack reads the choice too. */
    private fun LinearLayout.engineRow(f: Fn, e0: Engine?, opts: List<Pair<Engine, String?>>) = with(ui) {
        val e = e0 ?: Engine.OFF
        val items = buildList {
            if (f != Fn.CALLS) add(Item(Engine.OFF, Engine.OFF.label, true))
            for ((o, why) in opts) add(Item(o, if (why == null) o.label else "${o.label} · $why", why == null || o == e))
        }
        val selected = items.indexOfFirst { it.engine == e }.coerceAtLeast(0)
        val spinner = Spinner(ctx, Spinner.MODE_DROPDOWN).apply {
            adapter = object : ArrayAdapter<String>(ctx, android.R.layout.simple_spinner_item, items.map { it.label }) {
                override fun isEnabled(position: Int) = items[position].enabled
                override fun areAllItemsEnabled() = false
                override fun getView(position: Int, convertView: View?, parent: ViewGroup): View =
                    (super.getView(position, convertView, parent) as TextView).apply { setTextColor(ui.p.accent); textSize = 15f }
                override fun getDropDownView(position: Int, convertView: View?, parent: ViewGroup): View =
                    super.getDropDownView(position, convertView, parent).apply { alpha = if (items[position].enabled) 1f else 0.4f }
            }.apply { setDropDownViewResource(android.R.layout.simple_spinner_dropdown_item) }
            setSelection(selected, false)
            isEnabled = items.count { it.enabled } > 1
            id = View.generateViewId()
            minimumHeight = dp(DevUi.ROW_MIN_DP)
            onItemSelectedListener = object : AdapterView.OnItemSelectedListener {
                override fun onItemSelected(parent: AdapterView<*>?, view: View?, position: Int, id: Long) {
                    // The initial selection lands here too.
                    if (position == selected || !items[position].enabled) return
                    pick(f, items[position].engine)
                }
                override fun onNothingSelected(parent: AdapterView<*>?) = Unit
            }
        }
        addView(LinearLayout(ctx).apply {
            orientation = LinearLayout.HORIZONTAL; gravity = Gravity.CENTER_VERTICAL
            minimumHeight = dp(DevUi.ROW_MIN_DP)
            setPadding(dp(20), dp(4), dp(8), dp(4))
            addView(tv("Engine", TypeScale.ROW, p.text, TypeScale.W_MEDIUM).apply {
                contentDescription = "${f.title} engine"
                labelFor = spinner.id
            }, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
            addView(spinner)
        })
    }

    /** The function's own options for its engine. */
    private fun LinearLayout.options(f: Fn, e: Engine?, s: Settings) = with(ui) {
        val d = app.dev.load()
        fun file(p: String?) = p?.let { File(it).name }
        when (f) {
            Fn.SPEECH -> when (e) {
                Engine.DEVICE -> navRow(R.drawable.ic_set_mic, "Speech model", SettingsSummary.engine(s, file(app.settings.modelPath), file(app.settings.parakeetPath))) { open(Page.ENGINE) }
                Engine.OPENROUTER -> navRow(R.drawable.ic_set_mic, "Model", CloudCatalog.modelSummary(d.cloud.stt.model, d.cloud.stt.sttPath)) { ModelPickerActivity.open(activity, CloudCatalog.Use.STT) }
                else -> Unit
            }
            Fn.HEBREW_SPEECH -> if (e == Engine.DEVICE) {
                navRow(R.drawable.ic_set_language, "Hebrew model", SettingsSummary.hebrewModel(app.engine.hebrewModel()?.second?.label)) { activity.startActivity(ModelImportActivity.hebrewIntent(activity)) }
            }
            Fn.CLEANUP -> {
                when (e) {
                    Engine.DEVICE -> navRow(R.drawable.ic_set_sparkle, "AI model", SettingsSummary.shortModel(file(app.settings.llmModelPath)) ?: "None imported") { activity.startActivity(ModelImportActivity.llmIntent(activity)) }
                    Engine.OPENROUTER -> navRow(R.drawable.ic_set_sparkle, "Model", CloudCatalog.modelSummary(d.cloud.cleanup.model)) { ModelPickerActivity.open(activity, CloudCatalog.Use.CLEANUP) }
                    Engine.OWN_AI -> navRow(R.drawable.ic_set_sparkle, "Model", d.cloud.customCleanup.model.ifEmpty { "Not set" }) { EnginesActivity.open(activity) }
                    else -> Unit
                }
                navRow(null, "Strength and time limit", SettingsSummary.levelName(s.strength)) { open(Page.CLEANUP) }
            }
            Fn.TRANSLATE -> navRow(R.drawable.ic_set_language, "Translate into", translateName(s.translateTo)) { pickTranslateTo { shown = null; refresh() } }
            Fn.READ_ALOUD -> when (e) {
                Engine.DEVICE -> navRow(R.drawable.ic_set_language, "Voice per language", SettingsSummary.readAloud(s, SpeechPlayer.rate(s.readAloudSpeed))) { open(Page.READ_ALOUD) }
                Engine.SERVER -> {
                    val voices = NativeMurmurCore.serverVoices()
                    val id = ReadAloud.serverVoiceId(s.readAloudMurmurVoice, voices.map { it.first })
                    navRow(R.drawable.ic_scr_play, "Voice", voices.firstOrNull { it.first == id }?.second ?: "Your server's default") { pickServerVoice(voices, id) }
                    navRow(R.drawable.ic_set_language, "Phone voice for other languages", "Your server reads English") { open(Page.READ_ALOUD) }
                }
                Engine.OWN_AI -> {
                    lateinit var model: DevUi.FieldRow
                    lateinit var voice: DevUi.FieldRow
                    model = fieldRow(
                        "Speech model", s.readAloudServerModel, InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS,
                        help = "The speech model your own AI server reads with (set up in Engines). Empty = it can't read.", hint = "tts-1",
                    ) { update { copy(readAloudServerModel = model.text.trim()) } }
                    voice = fieldRow(
                        "Voice", s.readAloudServerVoice, InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS,
                        help = "A voice that model offers; most servers need one. Empty = the server's default, if it has one.", hint = "alloy",
                    ) { update { copy(readAloudServerVoice = voice.text.trim()) } }
                    imeChain(model, voice)
                }
                else -> Unit
            }
            Fn.CALLS -> note(CALLS_NOTE)
            Fn.COMMANDS -> Unit
        }
    }

    private fun pickServerVoice(voices: List<Pair<String, String>>, id: String) {
        if (voices.isEmpty()) return
        AlertDialog.Builder(activity).setTitle("Your server's voice")
            .setSingleChoiceItems(voices.map { it.second }.toTypedArray(), voices.indexOfFirst { it.first == id }) { dlg, i ->
                update { copy(readAloudMurmurVoice = voices[i].first) }
                dlg.dismiss(); shown = null; refresh()
            }
            .setNegativeButton("Cancel", null).show()
    }

    /** [f] runs on [e] from now on (null: AI cleanup off); [confirmed] once its dialog (moves, consents) was accepted. */
    private fun pick(f: Fn, e: Engine, confirmed: Boolean = false) {
        val d = app.dev.load()
        val s = app.settings.load()
        val redraw = { shown = null; refresh() }
        when (val o = Functions.set(d, s, app.functionsSetup(s), f, e, confirmed, System.currentTimeMillis())) {
            is Functions.Outcome.Refused -> { Toast.makeText(activity, o.message, Toast.LENGTH_LONG).show(); redraw() }
            is Functions.Outcome.Confirm -> {
                val (title, body, button) = Functions.confirmText(o.plan, d.cloud.stt)
                ui.confirm(title, body, button, onYes = { pick(f, e, true) }, onNo = redraw)
            }
            is Functions.Outcome.Done -> {
                app.dev.save(o.change.dev)
                if (o.change.settings != s) update { o.change.settings }
                app.engine.applyDevSettings(app.dev.load())
                ui.announce("${f.title}: ${e.label}")
                redraw()
            }
        }
    }

    companion object {
        /** The row that asks a function's OpenRouter OK again. */
        const val GIVE_OK = "Give OpenRouter your OK"
        const val INTRO = "Each function runs on one engine. Set the engines up in Engines; choose here which one each function uses."
        const val FOOT = "If a function's engine can't run, it stops with a message naming that engine. Nothing else is tried."
        const val CALLS_NOTE = "Call recordings are transcribed on this phone only, so they never leave it."
    }
}
