package dev.murmur.ui

import android.app.Activity
import android.app.AlertDialog
import android.text.InputType
import android.widget.LinearLayout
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
 * Settings → Functions (D178; Windows' Functions page, D177): a compact list, one row per function
 * with its engine on the right. Tapping a row opens that function's own page ([fn]) with its engine
 * choice and its own options (model, voice, the phone's voice per language, the target language).
 * An engine that isn't set up is listed disabled with why, and the page links to Engines. A pick
 * applies at once ([Functions.set]); what else it moves and OpenRouter's consent are asked first, in one dialog.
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
    /** null: the list; else this function's page. */
    private val fn: Fn? = null,
) {
    private val app get() = MurmurApp.of(activity)
    private lateinit var box: LinearLayout
    /** What the page shows now; [refresh] rebuilds it only when it changes (keeps TalkBack focus and typed text). */
    private var shown: String? = null

    private class Row(val f: Fn, val engine: Engine?, val opts: List<Pair<Engine, String?>>)

    fun render(col: LinearLayout) = with(ui) {
        if (fn == null) col.note(INTRO)
        box = LinearLayout(ctx).apply { orientation = LinearLayout.VERTICAL }.also(col::addView)
        if (fn == null) col.note(FOOT)
        refresh()
    }

    fun refresh() {
        val d = app.dev.load()
        val s = app.settings.load()
        val setup = app.functionsSetup(s)
        val rows = Fn.entries.map { f -> Row(f, Functions.engine(d, f), Functions.offered(f).map { it to Functions.missing(d, setup, f, it) }) }
        val key = rows.joinToString("|") { "${it.f}${it.engine}${it.opts}" } + d.functions + d.openRouterConsent + s.translateTo + s.readAloudMurmurVoice +
            d.cloud.stt.model + d.cloud.cleanup.model + d.cloud.customCleanup.model + s.llmEnabled + s.strength +
            app.settings.llmModelPath + app.settings.modelPath + app.settings.parakeetPath
        if (key == shown) return
        shown = key
        box.removeAllViews()
        if (fn != null) return box.detail(rows.first { it.f == fn }, s)
        with(ui) {
            box.card { for (r in rows) if (r.f != Fn.CALLS) fnRow(r.f, value(r), "") { activity.startActivity(intent(activity, r.f)) } }
            box.card { fnRow(Fn.CALLS, Engine.DEVICE.label, CALLS_NOTE, null) }
        }
    }

    /** The list's trailing value: the engine, "Set up" when it (or every engine, while Off) can't run, else "Off". */
    private fun value(r: Row): String {
        val e = r.engine ?: Engine.OFF
        return when {
            e != Engine.OFF -> if (r.opts.any { it.first == e && it.second != null }) SET_UP else e.label
            r.opts.none { it.second == null } -> SET_UP
            else -> Engine.OFF.label
        }
    }

    /** Icon, name, the engine on the right; [onClick] null = not tappable (Calls). */
    private fun LinearLayout.fnRow(f: Fn, value: String, sub: String, onClick: (() -> Unit)?) = with(ui) {
        val row = navRow(ICONS.getValue(f), f.title, sub, chevron = onClick != null) { onClick?.invoke() }.view as LinearLayout
        val v = tv(value, TypeScale.SUB, p.muted).apply { setPadding(0, 0, dp(4), 0) }
        row.addView(v, if (onClick != null) row.childCount - 1 else row.childCount)
        row.contentDescription = listOf(f.title, value, sub).filter { it.isNotEmpty() }.joinToString(", ")
        if (onClick == null) { row.isClickable = false; row.background = null }
    }

    /** [r]'s page: its engine choice (Off last), the Engines link and OpenRouter's OK, then its own options. */
    private fun LinearLayout.detail(r: Row, s: Settings) = with(ui) {
        val f = r.f
        val e = r.engine ?: Engine.OFF
        val choices = r.opts.map { (o, why) -> Triple(o, why, why == null || o == e) } +
            listOfNotNull(Triple(Engine.OFF, null, true).takeIf { f != Fn.CALLS })
        sectionLabel(ENGINE)
        card {
            choiceRows(choices.map { DevUi.Choice(it.first, it.first.label, it.second.orEmpty()) }, e) { picked ->
                if (choices.first { it.first == picked }.third) pick(f, picked)
            }
            choices.forEachIndexed { i, c -> if (!c.third) getChildAt(i).apply { isEnabled = false; alpha = 0.4f } }
            // D178: on OpenRouter without this function's own OK (a restore, an upgrade): ask it here.
            if (e == Engine.OPENROUTER && f !in app.dev.load().openRouterConsent) {
                navRow(R.drawable.ic_dev_cloud, GIVE_OK, Functions.needsConsent(f)) { pick(f, Engine.OPENROUTER) }
            }
            val missing = r.opts.filter { it.second != null }
            if (missing.isNotEmpty()) {
                navRow(R.drawable.ic_dev_server, EnginesActivity.SET_UP_IN_ENGINES, missing.joinToString(" · ") { "${it.first.label}: ${it.second}" }) {
                    EnginesActivity.open(activity)
                }
            }
        }
        val label = sectionLabel("${f.title} options")
        val opts = card { options(f, r.engine, s) }
        if (opts.childCount == 0) { removeView(label); removeView(opts) }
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
            Fn.CALLS, Fn.COMMANDS -> Unit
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
        /** The function ([Fn.wire]) a Functions page opens on. */
        const val EXTRA_FN = "fn"
        fun intent(c: android.content.Context, f: Fn) = SettingsActivity.intent(c, Page.FUNCTIONS).putExtra(EXTRA_FN, f.wire)
        fun fnOf(i: android.content.Intent): Fn? = i.getStringExtra(EXTRA_FN)?.let { w -> Fn.entries.firstOrNull { it.wire == w } }
        /** The row that asks a function's OpenRouter OK again. */
        const val GIVE_OK = "Give OpenRouter your OK"
        const val INTRO = "Each function runs on one engine. Set the engines up in Engines; tap a function to choose its engine and options."
        const val FOOT = "If a function's engine can't run, it stops with a message naming that engine. Nothing else is tried."
        const val ENGINE = "Engine"
        const val SET_UP = "Set up"
        const val CALLS_NOTE = "Call recordings are transcribed on this phone only, so they never leave it."
        private val ICONS = mapOf(
            Fn.SPEECH to R.drawable.ic_set_mic, Fn.HEBREW_SPEECH to R.drawable.ic_set_language, Fn.CLEANUP to R.drawable.ic_set_sparkle,
            Fn.COMMANDS to R.drawable.ic_set_code, Fn.TRANSLATE to R.drawable.ic_set_language, Fn.READ_ALOUD to R.drawable.ic_scr_play,
            Fn.CALLS to R.drawable.ic_scr_phone,
        )
    }
}
